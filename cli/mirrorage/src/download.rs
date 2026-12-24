//! Apple FileCopy 下载。

use std::collections::HashMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::fs::{FileTimesExt, symlink_dir, symlink_file};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use crossbeam_channel::{Receiver, Sender, bounded};
use mirrorage_protocol::filecopy::{
    COMMAND_COMPRESSED_DATA, COMMAND_DATA, COMMAND_END, COMMAND_NEW_ITEM, COMMAND_START_SEND,
    COMMAND_STOP, FileCopyMessage, FileInflater, ITEM_TYPE_FILE, ITEM_TYPE_FOLDER, ITEM_TYPE_LINK,
    MacDate, START_SEND_IMMEDIATELY, WireItem, parse_compressed_data, parse_data, parse_end,
    parse_new_item, session_state_message, start_message,
};
use mirrorage_session::Outbox;
use mirrorage_session::media::Wake;

/// 下载会话表。
#[derive(Clone, Default)]
pub struct Downloads(Arc<Mutex<Routes>>);

/// 下载消息路由状态。
#[derive(Default)]
struct Routes {
    next: u32,
    closed: bool,
    active: HashMap<u32, Sender<FileCopyMessage>>,
}

impl Downloads {
    /// 转发下载消息。
    pub fn fwd(&self, message: FileCopyMessage) -> Option<FileCopyMessage> {
        let route = self.0.lock().ok()?.active.get(&message.session).cloned();
        if let Some(route) = route {
            let _ = route.send(message);
            None
        } else {
            Some(message)
        }
    }

    /// 接收一个远端文件或目录。
    pub fn ftch(&self, source: &str, directory: &Path, outbox: &Outbox) -> Result<PathBuf> {
        let stage = Stage::new(directory)?;
        let (send, receive) = bounded(32);
        let session = {
            let mut routes = self.0.lock().map_err(|_| {
                mirrorage_core::loc!(anyhow::anyhow, "下载路由失效", "Download route unavailable")
            })?;
            mirrorage_core::loc!(
                ensure,
                !routes.closed,
                "下载会话已关闭",
                "Download session closed"
            );
            let mut session = routes.next | 1;
            while routes.active.contains_key(&session) {
                session = session.wrapping_add(2);
            }
            routes.next = session.wrapping_add(2);
            routes.active.insert(session, send);
            session
        };
        let result = (|| {
            let request =
                start_message(COMMAND_START_SEND, session, START_SEND_IMMEDIATELY, source)?;
            outbox.push_wait(request)?;
            let result = rcv(&receive, &stage);
            if result.is_err()
                && let Ok(stop) = session_state_message(COMMAND_STOP, session)
            {
                let _ = outbox.push(stop, false);
            }
            result
        })();
        if let Ok(mut routes) = self.0.lock() {
            routes.active.remove(&session);
        }
        result
    }

    /// 关闭下载会话。
    pub fn cls(&self) {
        if let Ok(mut routes) = self.0.lock() {
            routes.closed = true;
            routes.active.clear();
        }
    }
}

/// 启动文件下载。
pub fn strt(
    downloads: Downloads,
    source: &str,
    directory: &Path,
    outbox: Outbox,
    wake: Wake,
) -> Result<JoinHandle<Result<PathBuf>>> {
    let source = source.to_owned();
    let directory = directory.to_owned();
    let worker = thread::Builder::new()
        .name("mirrorage-download".into())
        .spawn(move || {
            let result = downloads.ftch(&source, &directory, &outbox);
            wake();
            result
        })?;
    Ok(worker)
}

/// 输出文件下载结果。
pub fn done(worker: JoinHandle<Result<PathBuf>>) -> Result<()> {
    let path = worker.join().map_err(|_| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "下载线程异常退出",
            "Download thread terminated unexpectedly"
        )
    })??;
    mirrorage_core::loc!(
        println,
        "下载完成: {}",
        "Download complete: {}",
        path.display()
    );
    Ok(())
}

/// 下载暂存目录。
pub struct Stage(PathBuf);

impl Stage {
    /// 创建独占暂存目录。
    pub fn new(directory: &Path) -> Result<Self> {
        let directory = directory
            .canonicalize()
            .context(mirrorage_core::locale::tr(
                "打开下载目录",
                "Open download directory",
            ))?;
        mirrorage_core::loc!(
            ensure,
            directory.is_dir(),
            "下载目标需要目录",
            "Download destination must be a directory"
        );
        for suffix in 1..=1024 {
            let temp = directory.join(format!(
                ".mirrorage-download-{}-{suffix}",
                std::process::id()
            ));
            match fs::create_dir(&temp) {
                Ok(()) => return Ok(Self(temp)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(error).context(mirrorage_core::locale::tr(
                        "创建下载暂存目录",
                        "Create temporary download directory",
                    ));
                }
            }
        }
        mirrorage_core::loc!(
            bail,
            "没有可用的下载暂存目录",
            "No available temporary download directory"
        );
    }

    /// 返回暂存目录。
    pub fn pth(&self) -> &Path {
        &self.0
    }

    /// 发布已完成的下载。
    fn pblsh(&self, name: &str, file: bool) -> Result<PathBuf> {
        let parent = self.0.parent().context(mirrorage_core::locale::tr(
            "下载目录缺少父路径",
            "Download directory has no parent",
        ))?;
        let path = Path::new(name);
        let stem = if file {
            path.file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or(name)
        } else {
            name
        };
        let extension = if file {
            path.extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
        } else {
            ""
        };
        let source = self.0.join(name);
        for suffix in 1..=1024 {
            let destination = match (suffix, extension) {
                (1, _) => parent.join(name),
                (_, "") => parent.join(format!("{stem} {suffix}")),
                _ => parent.join(format!("{stem} {suffix}.{extension}")),
            };
            match fs::symlink_metadata(&destination) {
                Ok(_) => continue,
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).context(mirrorage_core::locale::tr(
                        "检查下载目标",
                        "Check download destination",
                    ));
                }
            }
            mirrorage_win::mv_new(&source, &destination).context(mirrorage_core::locale::tr(
                "发布下载文件",
                "Publish downloaded file",
            ))?;
            return Ok(destination);
        }
        mirrorage_core::loc!(
            bail,
            "没有可用的下载文件名",
            "No available download filename"
        );
    }
}

impl Drop for Stage {
    /// 清除下载暂存目录。
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 正在写入的数据叉。
struct ItemFile {
    file: File,
    times: FileTimes,
}

/// 下载物品与目录状态。
struct Transfer {
    root: Option<(String, bool)>,
    dirs: Vec<PathBuf>,
    folders: Vec<(PathBuf, FileTimes)>,
    links: Vec<(PathBuf, PathBuf)>,
    data_left: u64,
    resource_left: u64,
    file: Option<ItemFile>,
}

impl Transfer {
    /// 接收物品记录。
    fn item(&mut self, item: WireItem) -> Result<()> {
        mirrorage_core::loc!(
            ensure,
            self.data_left == 0 && self.resource_left == 0,
            "上一个下载物品尚未收完",
            "The previous download item is incomplete"
        );
        let name = str::from_utf8(&item.name).context(mirrorage_core::locale::tr(
            "下载文件名无效",
            "Invalid download filename",
        ))?;
        name_chk(name)?;
        let level = usize::from(item.level);
        mirrorage_core::loc!(
            ensure,
            level > 0 || self.root.is_none(),
            "下载包含多个根物品",
            "Download contains multiple root items"
        );
        let parent = self.dirs.get(level).context(mirrorage_core::locale::tr(
            "下载物品目录层级无效",
            "Invalid download item directory hierarchy",
        ))?;
        let path = parent.join(name);
        self.dirs.truncate(level + 1);
        match item.item_type {
            ITEM_TYPE_FOLDER => {
                fs::create_dir(&path).context(mirrorage_core::locale::tr(
                    "创建下载子目录",
                    "Create download subdirectory",
                ))?;
                self.folders.push((path.clone(), itm_tms(&item)));
                self.dirs.push(path);
            }
            ITEM_TYPE_FILE => {
                mirrorage_core::loc!(
                    ensure,
                    item.data_size
                        .checked_add(item.resource_fork_size)
                        .is_some(),
                    "下载物品长度溢出",
                    "Download item length overflow"
                );
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .context(mirrorage_core::locale::tr(
                        "创建下载文件",
                        "Create download file",
                    ))?;
                self.file = Some(ItemFile {
                    file,
                    times: itm_tms(&item),
                });
                self.data_left = item.data_size;
                self.resource_left = item.resource_fork_size;
                if self.data_left == 0 {
                    self.cls()?;
                }
            }
            ITEM_TYPE_LINK => {
                let target = str::from_utf8(&item.link_target).context(
                    mirrorage_core::locale::tr("下载链接目标无效", "Invalid download link target"),
                )?;
                self.links.push((path, lnk_pth(target, level)?));
            }
            _ => mirrorage_core::loc!(
                bail,
                "未知下载物品类型 {}",
                "Unknown item type {}",
                item.item_type
            ),
        }
        if level == 0 {
            self.root = Some((name.to_owned(), item.item_type == ITEM_TYPE_FILE));
        }
        Ok(())
    }

    /// 写入下载数据。
    fn data(&mut self, data: &[u8]) -> Result<()> {
        let size = data.len() as u64;
        mirrorage_core::loc!(
            ensure,
            size <= self.data_left + self.resource_left,
            "下载数据超过物品大小",
            "Downloaded data exceeds item size"
        );
        let file_size = size.min(self.data_left) as usize;
        if file_size != 0 {
            self.file
                .as_mut()
                .context(mirrorage_core::locale::tr(
                    "缺少下载文件",
                    "Missing download file",
                ))?
                .file
                .write_all(&data[..file_size])?;
            self.data_left -= file_size as u64;
            if self.data_left == 0 {
                self.cls()?;
            }
        }
        self.resource_left -= size - file_size as u64;
        Ok(())
    }

    /// 保存文件时间并关闭数据叉。
    fn cls(&mut self) -> Result<()> {
        let item = self.file.take().context(mirrorage_core::locale::tr(
            "缺少下载文件",
            "Missing download file",
        ))?;
        item.file.set_times(item.times)?;
        Ok(())
    }

    /// 恢复链接与下载目录时间。
    fn fnsh(self, stage: &Stage) -> Result<PathBuf> {
        let (name, file) = self.root.context(mirrorage_core::locale::tr(
            "Mac 未发送下载物品",
            "Mac did not send the requested item",
        ))?;
        let root = stage.0.join(&name);
        let links =
            self.links
                .into_iter()
                .map(|(path, relative)| {
                    let parent = path.parent().context(mirrorage_core::locale::tr(
                        "下载链接缺少父目录",
                        "Download link has no parent directory",
                    ))?;
                    let resolved = parent.join(&relative).canonicalize().context(
                        mirrorage_core::locale::tr("打开下载链接目标", "Open download link target"),
                    )?;
                    mirrorage_core::loc!(
                        ensure,
                        resolved.starts_with(&root),
                        "下载链接目标在传输目录外",
                        "Download link target is outside the transfer directory"
                    );
                    Ok((path, relative, resolved.is_dir()))
                })
                .collect::<Result<Vec<_>>>()?;
        for (path, relative, directory) in links {
            let result = if directory {
                symlink_dir(relative, &path)
            } else {
                symlink_file(relative, &path)
            };
            result.with_context(|| {
                mirrorage_core::loc!(
                    format,
                    "创建下载链接: {}",
                    "Create download link: {}",
                    path.display()
                )
            })?;
        }
        for (path, times) in self.folders.into_iter().rev() {
            mirrorage_win::dir_tms(&path, times).context(mirrorage_core::locale::tr(
                "恢复下载目录时间",
                "Restore download directory time",
            ))?;
        }
        stage.pblsh(&name, file)
    }
}

/// 读取下载记录。
fn rcv(receive: &Receiver<FileCopyMessage>, stage: &Stage) -> Result<PathBuf> {
    let mut transfer = Transfer {
        root: None,
        dirs: vec![stage.0.clone()],
        folders: Vec::new(),
        links: Vec::new(),
        data_left: 0,
        resource_left: 0,
        file: None,
    };
    let mut inflater = FileInflater::default();
    while let Ok(packet) = receive.recv() {
        match packet.command {
            COMMAND_NEW_ITEM => transfer.item(parse_new_item(&packet.body)?)?,
            COMMAND_DATA => transfer.data(parse_data(&packet.body)?)?,
            COMMAND_COMPRESSED_DATA => {
                let compressed = parse_compressed_data(&packet.body)?;
                let remaining = transfer.data_left + transfer.resource_left;
                transfer.data(inflater.infl(compressed, remaining)?)?;
            }
            COMMAND_END => {
                let status = parse_end(&packet.body);
                mirrorage_core::loc!(
                    ensure,
                    status == 0,
                    "Mac 下载失败，状态码 {status}",
                    "Mac download failed, status {status}"
                );
                mirrorage_core::loc!(
                    ensure,
                    transfer.data_left == 0 && transfer.resource_left == 0,
                    "下载物品不完整",
                    "Downloaded item incomplete"
                );
                return transfer.fnsh(stage);
            }
            _ => {}
        }
    }
    mirrorage_core::loc!(
        bail,
        "下载完成前连接已关闭",
        "Connection closed before download finished"
    );
}

/// 校验 Windows 文件名。
fn name_chk(name: &str) -> Result<()> {
    let path = Path::new(name);
    let mut parts = path.components();
    mirrorage_core::loc!(
        ensure,
        matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none(),
        "下载物品路径无效",
        "Invalid download item path"
    );
    mirrorage_core::loc!(
        ensure,
        !name.ends_with(['.', ' '])
            && !name
                .chars()
                .any(|character| character.is_control() || "<>:\"/\\|?*".contains(character)),
        "Windows 文件名无效: {name}",
        "Invalid Windows filename: {name}"
    );
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                "123456789¹²³"
                    .chars()
                    .any(|digit| suffix.starts_with(digit) && suffix.len() == digit.len_utf8())
            });
    mirrorage_core::loc!(
        ensure,
        !device,
        "下载文件名使用了 Windows 保留名称: {name}",
        "Download uses a reserved Windows filename: {name}"
    );
    Ok(())
}

/// 校验下载链接的相对目标。
fn lnk_pth(target: &str, level: usize) -> Result<PathBuf> {
    mirrorage_core::loc!(
        ensure,
        level > 0 && !target.is_empty(),
        "下载链接需要传输目录内的目标",
        "Download link must target an item inside the transfer directory"
    );
    let mut path = PathBuf::new();
    let mut depth = level - 1;
    let mut named = false;
    for name in target.trim_end_matches('/').split('/') {
        match name {
            "." => {}
            ".." if depth > 0 && !named => {
                depth -= 1;
                path.push("..");
            }
            _ => {
                name_chk(name)?;
                named = true;
                path.push(name);
            }
        }
    }
    if path.as_os_str().is_empty() {
        path.push(".");
    }
    Ok(path)
}

/// 构建物品时间。
fn itm_tms(item: &WireItem) -> FileTimes {
    let mut times = FileTimes::new();
    if let Some(created) = systm(item.created) {
        times = times.set_created(created);
    }
    let modified = systm(item.modified);
    if let Some(modified) = modified {
        times = times.set_modified(modified);
    }
    if let Some(accessed) = systm(item.accessed).or(modified) {
        times = times.set_accessed(accessed);
    }
    times
}

/// 转换文件时间。
fn systm(date: MacDate) -> Option<SystemTime> {
    let (seconds, nanos) = date.to_unix()?;
    if seconds >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(seconds as u64, nanos))
    } else {
        UNIX_EPOCH
            .checked_sub(Duration::from_secs(seconds.unsigned_abs()))?
            .checked_add(Duration::from_nanos(u64::from(nanos)))
    }
}

#[cfg(test)]
mod tests {
    use super::{lnk_pth, name_chk};

    /// 验证下载文件名边界。
    #[test]
    fn dl_name_chk() {
        assert!(name_chk("你好.txt").is_ok());
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "C:x",
            "note.txt:stream",
            "name.",
            "Nul.txt",
            "COM²",
        ] {
            assert!(name_chk(name).is_err(), "{name}");
        }
    }

    /// 验证链接的目录范围。
    #[test]
    fn dl_link_chk() {
        assert!(lnk_pth("../sample.dat", 2).is_ok());
        assert!(lnk_pth("nested/", 1).is_ok());
        for (target, level) in [
            ("sample.dat", 0),
            ("../sample.dat", 1),
            ("/etc/passwd", 2),
            ("C:/Windows", 2),
            ("a/../../outside", 2),
            ("..\\outside", 2),
        ] {
            assert!(lnk_pth(target, level).is_err(), "{target}");
        }
    }
}
