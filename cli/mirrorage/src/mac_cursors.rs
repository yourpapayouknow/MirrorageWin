//! Mac 默认高清光标下载与 `CursorAsset` 解析（移植自 `MacCursorAssets`）。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, bounded};
use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};
use mirrorage_session::Outbox;
use plist::Value;
use serde::{Deserialize, Serialize};

use crate::cursor_theme::CursorBitmap;
use crate::download::Downloads;

const SYSTEM_VERSION: &str = "/System/Library/CoreServices/SystemVersion.plist";
const CURSOR_ASSET: &str =
    "/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/CursorAsset";
const ASSET_SCALE: f64 = 5.0;

#[derive(Serialize, Deserialize)]
struct CachedArrowMeta {
    hotspot_x: f64,
    hotspot_y: f64,
}

/// 在后台准备 Mac 默认高清 `Arrow` 光标，完成后通过 `wake` 唤醒主循环。
pub fn start_prepare(
    downloads: Downloads,
    outbox: Outbox,
    wake: Arc<dyn Fn() + Send + Sync>,
    dpi_scale: u32,
) -> Receiver<CursorBitmap> {
    let (tx, rx) = bounded(1);
    thread::Builder::new()
        .name("mirrorage-mac-cursors".into())
        .spawn(
            move || match prepare(&downloads, &outbox, f64::from(dpi_scale.max(1))) {
                Ok(bitmap) => {
                    let _ = tx.send(bitmap);
                    wake();
                }
                Err(error) => {
                    mirrorage_core::loc!(
                        eprintln,
                        "准备 Mac 默认高清光标失败: {error:#}",
                        "Failed to prepare Mac default high-resolution cursor: {error:#}"
                    );
                }
            },
        )
        .ok();
    rx
}

fn cache_root() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Mirrorage").join("RemoteCursors")
}

fn prepare(downloads: &Downloads, outbox: &Outbox, target_scale: f64) -> Result<CursorBitmap> {
    let root = cache_root();
    let stage = root.join(format!("dl-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).context(mirrorage_core::locale::tr(
        "创建临时下载目录",
        "Create temporary download directory",
    ))?;

    let result =
        (|| -> Result<CursorBitmap> {
            let ver_path = downloads.ftch(SYSTEM_VERSION, &stage, outbox).context(
                mirrorage_core::locale::tr(
                    "下载 SystemVersion.plist",
                    "Download SystemVersion.plist",
                ),
            )?;
            let ver_val: Value = plist::from_file(&ver_path).context(
                mirrorage_core::locale::tr("解析 SystemVersion.plist", "Parse SystemVersion.plist"),
            )?;
            let build = ver_val
                .as_dictionary()
                .and_then(|d| d.get("ProductBuildVersion"))
                .and_then(Value::as_string)
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                .ok_or_else(|| {
                    mirrorage_core::loc!(
                        anyhow::anyhow,
                        "SystemVersion.plist 缺少 ProductBuildVersion",
                        "SystemVersion.plist is missing ProductBuildVersion"
                    )
                })?
                .to_owned();

            let dir = root.join(format!("{build}@5x"));
            let png_path = dir.join("arrow.png");
            let meta_path = dir.join("arrow.json");

            if !png_path.is_file() || !meta_path.is_file() {
                let asset_path = downloads.ftch(CURSOR_ASSET, &stage, outbox).context(
                    mirrorage_core::locale::tr("下载 CursorAsset", "Download CursorAsset"),
                )?;
                let data = fs::read(&asset_path).context(mirrorage_core::locale::tr(
                    "读取 CursorAsset",
                    "Read CursorAsset",
                ))?;
                let (rgba, hx, hy) =
                    parse_arrow_from_cursor_asset(&data).context(mirrorage_core::locale::tr(
                        "解析 CursorAsset Arrow 失败",
                        "Failed to parse CursorAsset Arrow",
                    ))?;
                fs::create_dir_all(&dir).context(mirrorage_core::locale::tr(
                    "创建缓存目录",
                    "Create cache directory",
                ))?;
                rgba.save_with_format(&png_path, ImageFormat::Png).context(
                    mirrorage_core::locale::tr("写入 arrow.png", "Write arrow.png"),
                )?;
                let meta = CachedArrowMeta {
                    hotspot_x: hx,
                    hotspot_y: hy,
                };
                fs::write(&meta_path, serde_json::to_vec(&meta)?).context(
                    mirrorage_core::locale::tr("写入 arrow.json", "Write arrow.json"),
                )?;
            }

            let meta: CachedArrowMeta = serde_json::from_slice(&fs::read(&meta_path)?).context(
                mirrorage_core::locale::tr("读取 arrow.json", "Read arrow.json"),
            )?;
            let img = image::load_from_memory_with_format(&fs::read(&png_path)?, ImageFormat::Png)
                .context(mirrorage_core::locale::tr(
                    "解码 arrow.png",
                    "Decode arrow.png",
                ))?
                .to_rgba8();
            Ok(scale_rgba_to_bgra(
                &img,
                meta.hotspot_x,
                meta.hotspot_y,
                target_scale,
            ))
        })();

    let _ = fs::remove_dir_all(&stage);
    result
}

fn scale_rgba_to_bgra(rgba: &RgbaImage, hx_5x: f64, hy_5x: f64, target_scale: f64) -> CursorBitmap {
    let ratio = (target_scale / ASSET_SCALE).clamp(0.1, 1.0);
    let out_w = ((f64::from(rgba.width()) * ratio).round() as u32).clamp(1, 256);
    let out_h = ((f64::from(rgba.height()) * ratio).round() as u32).clamp(1, 256);
    let resized = if out_w == rgba.width() && out_h == rgba.height() {
        rgba.clone()
    } else {
        image::imageops::resize(rgba, out_w, out_h, FilterType::Lanczos3)
    };
    let mut bgra = Vec::with_capacity((out_w * out_h * 4) as usize);
    for px in resized.as_raw().as_chunks::<4>().0 {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    let hx = ((hx_5x * ratio).round() as i32).clamp(0, out_w as i32 - 1) as u32;
    let hy = ((hy_5x * ratio).round() as i32).clamp(0, out_h as i32 - 1) as u32;
    CursorBitmap {
        width: out_w,
        height: out_h,
        hotspot: (hx, hy),
        bgra,
    }
}

/// 从 SkyLight `CursorAsset` Mach-O 提取 `id == 100` 的 `5x` Arrow 光标图像。
pub fn parse_arrow_from_cursor_asset(data: &[u8]) -> Result<(RgbaImage, f64, f64)> {
    let rd_u32 = |off: usize| -> Option<u32> {
        let s = data.get(off..off + 4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let rd_u64 = |off: usize| -> Option<u64> {
        let s = data.get(off..off + 8)?;
        Some(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    };
    let rd_f64 = |off: usize| -> Option<f64> { Some(f64::from_bits(rd_u64(off)?)) };

    let mut slice = 0_usize;
    if let Some(magic) = rd_u32(0)
        && magic.swap_bytes() == 0xcafe_babe
    {
        let count = rd_u32(4).map(u32::swap_bytes).unwrap_or(0) as usize;
        let mut found = None;
        for i in 0..count {
            let cpu = rd_u32(8 + i * 20).map(u32::swap_bytes);
            if cpu == Some(0x0100_000c) {
                found = rd_u32(8 + i * 20 + 8).map(u32::swap_bytes);
                break;
            }
        }
        slice = found.ok_or_else(|| {
            mirrorage_core::loc!(
                anyhow::anyhow,
                "未找到 arm64 Mach-O slice",
                "arm64 Mach-O slice not found"
            )
        })? as usize;
    }

    if rd_u32(slice) != Some(0xfeed_facf) {
        mirrorage_core::loc!(bail, "无效的 Mach-O 魔数", "Invalid Mach-O magic number");
    }
    let command_count = rd_u32(slice + 16).unwrap_or(0) as usize;
    let mut segments: Vec<(u64, u64, u64)> = Vec::new();
    let mut table_addr: Option<u64> = None;
    let mut cmd = slice + 32;
    for _ in 0..command_count {
        let Some(kind) = rd_u32(cmd) else { break };
        let Some(size) = rd_u32(cmd + 4) else { break };
        if kind == 0x19 {
            let Some(vmaddr) = rd_u64(cmd + 24) else {
                break;
            };
            let Some(fileoff) = rd_u64(cmd + 40) else {
                break;
            };
            let Some(filesize) = rd_u64(cmd + 48) else {
                break;
            };
            let nsects = rd_u32(cmd + 64).unwrap_or(0) as usize;
            segments.push((vmaddr, filesize, fileoff));
            for i in 0..nsects {
                let sec = cmd + 72 + i * 80;
                if sec + 40 > data.len() {
                    break;
                }
                let sect_name = data[sec..sec + 16].split(|&b| b == 0).next().unwrap_or(&[]);
                let seg_name = data[sec + 16..sec + 32]
                    .split(|&b| b == 0)
                    .next()
                    .unwrap_or(&[]);
                if seg_name == b"__DATA_CONST" && sect_name == b"__const" {
                    table_addr = rd_u64(sec + 32);
                }
            }
        }
        cmd = cmd.saturating_add(size as usize);
    }

    let file_offset = |addr: u64| -> Option<usize> {
        segments.iter().find_map(|&(vm, sz, off)| {
            (addr >= vm && addr < vm.saturating_add(sz)).then(|| slice + (off + addr - vm) as usize)
        })
    };
    let pointer = |addr: u64| -> Option<u64> {
        let off = file_offset(addr)?;
        let val = rd_u64(off)?;
        Some(val & 0xffff_ffff)
    };

    let mut entry = table_addr.ok_or_else(|| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "未找到 __DATA_CONST,__const",
            "__DATA_CONST,__const not found"
        )
    })?;
    while let Some(id_off) = file_offset(entry)
        && let Some(id) = rd_u32(id_off)
        && let Some(desc_addr) = pointer(entry + 8)
        && desc_addr != 0
    {
        entry += 16;
        if id != 100 {
            continue;
        }
        let base = file_offset(desc_addr).ok_or_else(|| {
            mirrorage_core::loc!(anyhow::anyhow, "描述符越界", "Descriptor out of bounds")
        })?;
        let width_pt = rd_f64(base).unwrap_or(0.0);
        let frames = rd_u64(base + 0x20).unwrap_or(0);
        let image_count = rd_u64(base + 0x30).unwrap_or(0);
        if frames > 1 || image_count >= 16 {
            mirrorage_core::loc!(
                bail,
                "不支持的 Arrow 描述符",
                "Unsupported Arrow descriptor"
            );
        }
        let target_w = (width_pt * ASSET_SCALE).round() as u64;
        for i in 0..image_count as usize {
            let Some(img_addr) = pointer(desc_addr + 0x38 + (i as u64) * 8) else {
                continue;
            };
            let Some(img_off) = file_offset(img_addr) else {
                continue;
            };
            let pw = rd_u64(img_off).unwrap_or(0);
            let ph = rd_u64(img_off + 8).unwrap_or(0);
            let hx = rd_f64(img_off + 0x10).unwrap_or(0.0);
            let hy = rd_f64(img_off + 0x18).unwrap_or(0.0);
            if pw != target_w || ph == 0 || ph >= 4096 {
                continue;
            }
            let pixel_bytes = (pw * ph * 4) as usize;
            let start = img_off + 0x20;
            let Some(raw) = data.get(start..start + pixel_bytes) else {
                continue;
            };
            // 预乘 BGRA 转直通 RGBA
            let mut rgba = Vec::with_capacity(pixel_bytes);
            for bgra in raw.as_chunks::<4>().0 {
                let a = bgra[3];
                if a == 0 {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                } else if a == 255 {
                    rgba.extend_from_slice(&[bgra[2], bgra[1], bgra[0], 255]);
                } else {
                    let a16 = u16::from(a);
                    let r = ((u16::from(bgra[2]) * 255 + a16 / 2) / a16).min(255) as u8;
                    let g = ((u16::from(bgra[1]) * 255 + a16 / 2) / a16).min(255) as u8;
                    let b = ((u16::from(bgra[0]) * 255 + a16 / 2) / a16).min(255) as u8;
                    rgba.extend_from_slice(&[r, g, b, a]);
                }
            }
            let image = RgbaImage::from_raw(pw as u32, ph as u32, rgba).ok_or_else(|| {
                mirrorage_core::loc!(
                    anyhow::anyhow,
                    "构建 Arrow RgbaImage 失败",
                    "Failed to construct Arrow RgbaImage"
                )
            })?;
            return Ok((image, hx, hy));
        }
        mirrorage_core::loc!(
            bail,
            "CursorAsset 未包含 5x Arrow 图像",
            "CursorAsset has no 5x Arrow image"
        );
    }
    mirrorage_core::loc!(
        bail,
        "CursorAsset 未找到 id=100 Arrow",
        "CursorAsset Arrow id=100 not found"
    )
}
