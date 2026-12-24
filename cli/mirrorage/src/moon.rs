//! Existing Rust backend process: stage the request, own its lifetime and stop on GUI EOF.
use anyhow::{Context, Result, bail};
use mirrorage_win::moon::MoonTransport;
use std::{
    io::{self, BufRead, Read},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub fn run() -> Result<()> {
    const WIRE_LIMIT: u64 = 65536;
    let mut input = io::stdin().lock();
    let mut request = Vec::new();
    (&mut input)
        .take(WIRE_LIMIT + 2)
        .read_until(b'\n', &mut request)?;
    if request.pop() != Some(b'\n') || request.len() as u64 > WIRE_LIMIT {
        mirrorage_core::loc!(
            bail,
            "无效的 Sunshine 会话配置长度",
            "Invalid Sunshine session configuration length"
        );
    }
    drop(input);
    let path = std::env::current_exe()?.with_file_name("mirrorage-moon.dll");
    let transport = Arc::new(
        MoonTransport::load(&path).context(mirrorage_core::locale::tr(
            "加载 Mirrorage 串流模块失败",
            "Failed to load Mirrorage streaming module",
        ))?,
    );
    let cancel = Arc::clone(&transport);
    thread::spawn(move || {
        // The parent closes its write end on disconnect or exit. A single explicit
        // stop is equivalent. Neither operation ends the application on the server.
        let mut line = String::new();
        if io::stdin().lock().take(64).read_line(&mut line).is_err()
            || line.trim().is_empty()
            || line.trim() == "stop"
        {
            cancel.stop();
        }
    });
    let _ = mirrorage_win::window::enable_per_monitor_dpi();
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut last = None;
            while !done.load(Ordering::Acquire) {
                let v = transport.stats();
                if Some(v) != last {
                    println!(
                        "MRG_SUNSHINE_STATS {} {} {} {} {}",
                        v[0], v[1], v[2], v[3], v[4]
                    );
                    last = Some(v);
                }
                thread::sleep(Duration::from_millis(250));
            }
        });
        let result = transport.run(&request);
        done.store(true, Ordering::Release);
        result.map_err(Into::into)
    })
}
