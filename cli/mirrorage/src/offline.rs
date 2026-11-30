//! 离线上屏：Annex B 文件 → 原生 DLL → Win32 窗口。

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crossbeam_channel::unbounded;

use mirrorage_core::annexb::parse_annex_b_file;
use mirrorage_win::nvdec::{Codec, ColorSpace, Decoder, Renderer};
use mirrorage_win::window::{Window, WindowEvent};

use crate::options::{Options, RenderScale};

/// 与 Go 命令行基线一致的媒体时钟频率。
const CLOCK_RATE: i32 = 90_000;

/// 打开窗口并把单个访问单元送入原生渲染会话。
pub fn run(options: &Options, input: &Path) -> Result<()> {
    let data = fs::read(input).with_context(|| format!("读取 {}", input.display()))?;
    let parsed = parse_annex_b_file(&data).context("解析 Annex B 文件")?;
    let dll = options.dll.as_ref().context("离线解码需要 --dll")?;

    if options.decode_only {
        let decoder = Decoder::load(dll).with_context(|| format!("加载 {}", dll.display()))?;
        let session = decoder
            .open(
                options.adapter,
                CLOCK_RATE,
                Codec::Hevc,
                &parsed.parameter_sets,
            )
            .context("打开解码会话")?;
        let shown = session
            .feed(&parsed.access_unit, 1, true)
            .context("提交首个访问单元")?;
        let drained = session.drain().context("冲刷解码器")?;
        let stats = session.stats();
        let total = shown + drained;
        println!(
            "已解码 {total} 帧，尺寸={}x{}，像素格式={}",
            stats.width, stats.height, stats.format
        );
        if total == 0 {
            bail!("没有产出任何帧");
        }
        return Ok(());
    }

    let (sender, receiver) = unbounded();
    let window = Window::create(
        "Mirrorage - 离线",
        options.width,
        options.height,
        move |event| {
            let _ = sender.send(event);
        },
    )
    .context("创建窗口")?;

    let renderer = Renderer::load(dll).with_context(|| format!("加载 {}", dll.display()))?;
    let render = renderer
        .open(
            window.hwnd(),
            options.adapter,
            CLOCK_RATE,
            Codec::Hevc,
            &parsed.parameter_sets,
        )
        .context("打开渲染会话")?;
    render.set_color(ColorSpace::Bt709, options.full_range);
    if options.render_scale != RenderScale::Full {
        let (width, height) = window.size().context("读取渲染窗口尺寸")?;
        let (width, height) = options.render_scale.dims(width, height);
        render.resize(width, height).context("设置渲染比例")?;
    }

    let shown = render
        .push(&parsed.access_unit, 1, true)
        .context("提交首个访问单元")?;
    let drained = render.drain().context("冲刷解码器")?;
    let total = shown + drained;
    println!("已呈现 {total} 帧，纹理格式={}", render.format());
    if total == 0 {
        bail!("没有产出任何帧");
    }

    let duration = if options.duration.is_zero() {
        Duration::from_secs(3)
    } else {
        options.duration
    };
    let started = Instant::now();
    // 阶段 A 与 Go 基线一致按 5ms 泵消息；后续改为事件驱动等待。
    while started.elapsed() < duration {
        if !window.pump() {
            break;
        }
        for event in receiver.try_iter() {
            if let WindowEvent::Resize { width, height } = event {
                let (width, height) = options.render_scale.dims(width, height);
                render.resize(width, height).context("调整交换链")?;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
