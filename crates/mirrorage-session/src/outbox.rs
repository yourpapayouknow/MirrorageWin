//! 控制通道出站队列：移动合并、有序写入与写确认。

use std::io;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};

use crate::error::{Result, SessionError};

/// 队列中的一条请求。
enum Entry {
    /// 无等待者的普通消息。
    Message(Vec<u8>),
    /// 需要确认写入结果的消息。
    Waiter(Vec<u8>, Sender<Result<()>>),
}

/// 队列关闭原因。
#[derive(Clone)]
struct Closed {
    kind: io::ErrorKind,
    message: String,
}

impl Closed {
    /// 构造对应的会话错误。
    fn error(&self) -> SessionError {
        SessionError::Io(io::Error::new(self.kind, self.message.clone()))
    }
}

/// 可跨线程克隆的出站队列。
#[derive(Clone, Default)]
pub struct Outbox {
    inner: Arc<Inner>,
}

/// 共享队列状态与唤醒条件。
#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    wake: Condvar,
}

/// 受锁保护的队列内容。
#[derive(Default)]
struct State {
    /// 待写请求，保持提交顺序。
    entries: Vec<Entry>,
    /// 队尾可合并的移动消息下标。
    pending_motion: Option<usize>,
    /// 关闭原因。
    closed: Option<Closed>,
}

impl Outbox {
    /// 创建空队列。
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加消息；`motion` 为真且移动消息在队尾时替换它。
    pub fn push(&self, message: Vec<u8>, motion: bool) -> Result<()> {
        let mut state = self.lock();
        if let Some(closed) = &state.closed {
            return Err(closed.error());
        }
        if motion
            && let Some(index) = state.pending_motion
            && let Entry::Message(previous) = &mut state.entries[index]
            && previous.first() == message.first()
        {
            *previous = message;
        } else {
            state.entries.push(Entry::Message(message));
            state.pending_motion = motion.then(|| state.entries.len() - 1);
        }
        drop(state);
        self.inner.wake.notify_one();
        Ok(())
    }

    /// 追加消息并等待写入完成。
    pub fn push_wait(&self, message: Vec<u8>) -> Result<()> {
        let (sender, receiver) = mpsc::channel();
        {
            let mut state = self.lock();
            if let Some(closed) = &state.closed {
                return Err(closed.error());
            }
            state.entries.push(Entry::Waiter(message, sender));
            state.pending_motion = None;
        }
        self.inner.wake.notify_one();
        receiver.recv().unwrap_or_else(|_| {
            Err(SessionError::Io(io::Error::new(
                io::ErrorKind::BrokenPipe,
                mirrorage_core::locale::tr("出站写线程已退出", "Outbound writer thread exited"),
            )))
        })
    }

    /// 关闭队列；写线程处理完剩余消息后退出。
    pub fn close(&self) {
        let mut state = self.lock();
        if state.closed.is_none() {
            state.closed = Some(Closed {
                kind: io::ErrorKind::BrokenPipe,
                message: mirrorage_core::locale::tr("出站队列已关闭", "Outbound queue closed")
                    .into(),
            });
        }
        drop(state);
        self.inner.wake.notify_all();
    }

    /// 中止队列：清空积压并让等待者收到错误。
    pub fn abort(&self, error: io::Error) {
        let mut state = self.lock();
        let closed = Closed {
            kind: error.kind(),
            message: error.to_string(),
        };
        state.closed = Some(closed.clone());
        let entries = std::mem::take(&mut state.entries);
        state.pending_motion = None;
        drop(state);
        for entry in entries {
            if let Entry::Waiter(_, sender) = entry {
                let _ = sender.send(Err(closed.error()));
            }
        }
        self.inner.wake.notify_all();
    }

    /// 阻塞消费队列，直到关闭或写入失败。
    pub fn run<F>(&self, mut write: F) -> Result<()>
    where
        F: FnMut(&[u8]) -> Result<()>,
    {
        loop {
            let Some(entries) = self.take() else {
                return Ok(());
            };
            for entry in entries {
                match entry {
                    Entry::Message(bytes) => {
                        if let Err(error) = write(&bytes) {
                            self.abort(io_error(&error));
                            return Err(error);
                        }
                    }
                    Entry::Waiter(bytes, sender) => {
                        let result = write(&bytes);
                        let failed = result.as_ref().err().map(io_error);
                        let _ = sender.send(result);
                        if let Some(error) = failed {
                            let returned =
                                SessionError::Io(io::Error::new(error.kind(), error.to_string()));
                            self.abort(error);
                            return Err(returned);
                        }
                    }
                }
            }
        }
    }

    /// 取出一批请求；队列关闭且为空时返回 `None`。
    fn take(&self) -> Option<Vec<Entry>> {
        let mut state = self.lock();
        loop {
            if !state.entries.is_empty() {
                let entries = std::mem::take(&mut state.entries);
                state.pending_motion = None;
                return Some(entries);
            }
            if state.closed.is_some() {
                return None;
            }
            state = self
                .inner
                .wake
                .wait(state)
                .expect(mirrorage_core::locale::tr(
                    "出站队列锁",
                    "Outbound queue lock",
                ));
        }
    }

    /// 获取队列锁。
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().expect(mirrorage_core::locale::tr(
            "出站队列锁",
            "Outbound queue lock",
        ))
    }
}

/// 把会话错误转换为 I/O 错误。
fn io_error(error: &SessionError) -> io::Error {
    match error {
        SessionError::Io(error) => io::Error::new(error.kind(), error.to_string()),
        other => io::Error::other(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{Entry, Outbox};

    /// 取出队列内容。
    fn drain(outbox: &Outbox) -> Vec<Vec<u8>> {
        outbox
            .take()
            .expect("entries")
            .into_iter()
            .map(|entry| match entry {
                Entry::Message(bytes) | Entry::Waiter(bytes, _) => bytes,
            })
            .collect()
    }

    /// 队尾移动消息被新移动消息替换。
    #[test]
    fn merges_trailing_motion() {
        let outbox = Outbox::new();
        outbox.push(vec![5, 1], true).expect("push");
        outbox.push(vec![5, 2], true).expect("push");
        outbox.push(vec![0x26, 1], true).expect("push");
        outbox.push(vec![0x26, 2], true).expect("push");
        assert_eq!(drain(&outbox), vec![vec![5, 2], vec![0x26, 2]]);
    }

    /// 非移动消息之后的移动消息不再合并。
    #[test]
    fn keeps_order_around_buttons() {
        let outbox = Outbox::new();
        outbox.push(vec![1], true).expect("push");
        outbox.push(vec![2], false).expect("push");
        outbox.push(vec![3], true).expect("push");
        assert_eq!(drain(&outbox), vec![vec![1], vec![2], vec![3]]);
    }

    /// 写入线程按提交顺序写出，确认消息等待完成。
    #[test]
    fn writes_in_order_and_confirms() {
        let outbox = Outbox::new();
        let written = Arc::new(Mutex::new(Vec::new()));
        let target = Arc::clone(&written);
        let worker = {
            let outbox = outbox.clone();
            std::thread::spawn(move || {
                outbox.run(|bytes| {
                    target.lock().expect("lock").extend_from_slice(bytes);
                    Ok(())
                })
            })
        };
        outbox.push(vec![1, 2], false).expect("push");
        outbox.push_wait(vec![3]).expect("wait");
        outbox.push(vec![4], false).expect("push");
        outbox.close();
        worker.join().expect("join").expect("run");
        assert_eq!(&*written.lock().expect("lock"), &[1, 2, 3, 4]);
    }

    /// 关闭后继续提交返回错误。
    #[test]
    fn rejects_after_close() {
        let outbox = Outbox::new();
        outbox.close();
        assert!(outbox.push(vec![0], false).is_err());
        assert!(outbox.push_wait(vec![0]).is_err());
    }

    /// 中止唤醒等待者并使其收到错误。
    #[test]
    fn aborts_waiters() {
        let outbox = Outbox::new();
        let waiting = {
            let outbox = outbox.clone();
            std::thread::spawn(move || outbox.push_wait(vec![1]))
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            assert!(std::time::Instant::now() < deadline, "等待入队超时");
            if !outbox.lock().entries.is_empty() {
                break;
            }
            std::thread::yield_now();
        }
        outbox.abort(std::io::Error::other("停止"));
        assert!(waiting.join().expect("join").is_err());
    }

    /// 写入失败中止队列并让确认消息返回错误。
    #[test]
    fn propagates_write_failure() {
        let outbox = Outbox::new();
        let worker = {
            let outbox = outbox.clone();
            std::thread::spawn(move || {
                outbox.run(|_| Err(crate::SessionError::Io(std::io::Error::other("断开"))))
            })
        };
        let result = outbox.push_wait(vec![1]);
        assert!(result.is_err());
        assert!(worker.join().expect("join").is_err());
        assert!(outbox.push(vec![2], false).is_err());
    }
}
