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
    let data = fs::read(input)
        .with_context(|| mirrorage_core::loc!(format, "读取 {}", "Read {}", input.display()))?;
    let parsed = parse_annex_b_file(&data).context(mirrorage_core::locale::tr(
        "解析 Annex B 文件",
        "Parse Annex B file",
    ))?;
    let dll = options.dll.as_ref().context(mirrorage_core::locale::tr(
        "离线解码需要 --dll",
        "Offline decoding requires --dll",
    ))?;

    if options.decode_only {
        let decoder = Decoder::load(dll)
            .with_context(|| mirrorage_core::loc!(format, "加载 {}", "Load {}", dll.display()))?;
        let session = decoder
            .open(
                options.adapter,
                CLOCK_RATE,
                Codec::Hevc,
                &parsed.parameter_sets,
            )
            .context(mirrorage_core::locale::tr(
                "打开解码会话",
                "Open decode session",
            ))?;
        let shown =
            session
                .feed(&parsed.access_unit, 1, true)
                .context(mirrorage_core::locale::tr(
                    "提交首个访问单元",
                    "Submit first access unit",
                ))?;
        let drained = session
            .drain()
            .context(mirrorage_core::locale::tr("冲刷解码器", "Flush decoder"))?;
        let stats = session.stats();
        let total = shown + drained;
        mirrorage_core::loc!(
            println,
            "已解码 {total} 帧，尺寸={}x{}，像素格式={}",
            "Decoded {total} frames, dimensions={}x{}, pixel format={}",
            stats.width,
            stats.height,
            stats.format
        );
        if total == 0 {
            mirrorage_core::loc!(bail, "没有产出任何帧", "No frames produced");
        }
        return Ok(());
    }

    let (sender, receiver) = unbounded();
    let window = Window::create(
        mirrorage_core::locale::tr("Mirrorage - 离线", "Mirrorage - Offline"),
        options.width,
        options.height,
        move |event| {
            let _ = sender.send(event);
        },
    )
    .context(mirrorage_core::locale::tr("创建窗口", "Create window"))?;

    let renderer = Renderer::load(dll)
        .with_context(|| mirrorage_core::loc!(format, "加载 {}", "Load {}", dll.display()))?;
    let render = renderer
        .open(
            window.hwnd(),
            options.adapter,
            CLOCK_RATE,
            Codec::Hevc,
            &parsed.parameter_sets,
        )
        .context(mirrorage_core::locale::tr(
            "打开渲染会话",
            "Open render session",
        ))?;
    render.set_color(ColorSpace::Bt709, options.full_range);
    if options.render_scale != RenderScale::Full {
        let (width, height) = window.size().context(mirrorage_core::locale::tr(
            "读取渲染窗口尺寸",
            "Read render-window dimensions",
        ))?;
        let (width, height) = options.render_scale.dims(width, height);
        render
            .resize(width, height)
            .context(mirrorage_core::locale::tr(
                "设置渲染比例",
                "Set render scale",
            ))?;
    }

    let shown = render
        .push(&parsed.access_unit, 1, true)
        .context(mirrorage_core::locale::tr(
            "提交首个访问单元",
            "Submit first access unit",
        ))?;
    let drained = render
        .drain()
        .context(mirrorage_core::locale::tr("冲刷解码器", "Flush decoder"))?;
    let total = shown + drained;
    mirrorage_core::loc!(
        println,
        "已呈现 {total} 帧，纹理格式={}",
        "Presented {total} frames, texture format={}",
        render.format()
    );
    if total == 0 {
        mirrorage_core::loc!(bail, "没有产出任何帧", "No frames produced");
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
                render
                    .resize(width, height)
                    .context(mirrorage_core::locale::tr(
                        "调整交换链",
                        "Resize swap chain",
                    ))?;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
