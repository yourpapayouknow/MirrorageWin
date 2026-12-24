//! 光标主题导入：将 KDE/Hyprcursor/Xcursor/Mousecape/Windows 光标包转换为标准 `theme.json` + PNG。

mod cape;
mod hyprcursor;
mod kde;
pub(crate) mod svg;
mod unpack;
mod windows;
mod xcursor;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use image::{ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};

pub const MAX_FILE_SIZE: usize = 32 << 20;
pub const MAX_TOTAL_SIZE: usize = 512 << 20;
pub const MAX_DEPTH: usize = 8;
pub const SCALABLE_MAX_SIZE: u32 = 256;
pub const SCALABLE_SCALES: &[f64] = &[1.0, 2.0, 3.0];

/// 单个光标帧。
pub struct Frame {
    pub image: RgbaImage,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
    pub scale: f64,
}

/// 解析后的主题。
pub struct Theme {
    pub root: String,
    pub name: String,
    pub cursors: BTreeMap<String, Vec<Frame>>,
}

/// 导出的 `theme.json` 清单。
#[derive(Deserialize, Serialize)]
pub struct Manifest {
    pub name: String,
    pub cursors: BTreeMap<String, Vec<ManifestImage>>,
}

/// 导出的单帧图像元信息。
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestImage {
    pub file: String,
    pub scale: f64,
    #[serde(rename = "hotspotX")]
    pub hotspot_x: i32,
    #[serde(rename = "hotspotY")]
    pub hotspot_y: i32,
}

/// 主题光标位图数据。
pub struct CursorBitmap {
    pub width: u32,
    pub height: u32,
    pub hotspot: (u32, u32),
    pub bgra: Vec<u8>,
}

/// 从已导出的光标主题目录读取最匹配目标 `scale` 的全部角色光标。
pub fn load_theme_cursors(
    theme_dir: &Path,
    target_scale: f64,
) -> Result<HashMap<String, CursorBitmap>> {
    let manifest_path = theme_dir.join("theme.json");
    let bytes = fs::read(&manifest_path).with_context(|| {
        mirrorage_core::loc!(format, "读取 {}", "Read {}", manifest_path.display())
    })?;
    let manifest: Manifest = serde_json::from_slice(&bytes).context(mirrorage_core::locale::tr(
        "解析 theme.json",
        "Parse theme.json",
    ))?;
    let mut loaded = HashMap::new();
    for (role, frames) in &manifest.cursors {
        let Some(chosen) = frames.iter().min_by(|a, b| {
            (a.scale - target_scale)
                .abs()
                .total_cmp(&(b.scale - target_scale).abs())
        }) else {
            continue;
        };
        let Ok(img_bytes) = fs::read(theme_dir.join(&chosen.file)) else {
            continue;
        };
        let Ok(img) = image::load_from_memory_with_format(&img_bytes, ImageFormat::Png) else {
            continue;
        };
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width(), rgba.height());
        if w == 0 || h == 0 {
            continue;
        }
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for px in rgba.as_raw().as_chunks::<4>().0 {
            bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        let hx = chosen.hotspot_x.clamp(0, w as i32 - 1) as u32;
        let hy = chosen.hotspot_y.clamp(0, h as i32 - 1) as u32;
        loaded.insert(
            role.clone(),
            CursorBitmap {
                width: w,
                height: h,
                hotspot: (hx, hy),
                bgra,
            },
        );
    }
    if !loaded.contains_key("default") {
        mirrorage_core::loc!(
            bail,
            "主题缺少 default 光标",
            "Theme is missing the default cursor"
        );
    }
    Ok(loaded)
}

/// 从源路径（压缩包、单光标文件或目录）导入光标主题到目标目录。
pub fn import_cursor_theme(source: &Path, destination: &Path) -> Result<usize> {
    let files = unpack::unpack_path(source)?;
    let mut themes: Vec<Theme> = Vec::new();
    for item in kde::parse_kde_themes(&files)
        .into_iter()
        .chain(hyprcursor::parse_hyprcursor_themes(&files))
        .chain(xcursor::parse_xcursor_themes(&files))
    {
        if let Some(existing) = themes.iter_mut().find(|t| t.root == item.root) {
            if existing.name.is_empty() {
                existing.name = item.name;
            }
            for (role, frames) in item.cursors {
                existing.cursors.entry(role).or_insert(frames);
            }
        } else {
            themes.push(item);
        }
    }

    themes.extend(cape::parse_cape_themes(&files));
    themes.extend(windows::parse_windows_themes(&files));
    themes.retain(|t| t.cursors.get("default").is_some_and(|f| !f.is_empty()));

    if themes.is_empty() {
        mirrorage_core::loc!(
            bail,
            "光标主题导入失败：未找到受支持的光标",
            "Cursor theme import failed: no supported cursors found"
        );
    }

    let base_name = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("theme");
    let mut fallback = unpack::trim_archive_ext(base_name);
    let lower = fallback.to_ascii_lowercase();
    if (lower.ends_with(".cur") || lower.ends_with(".ani") || lower.ends_with(".cape"))
        && let Some((stem, _)) = fallback.rsplit_once('.')
    {
        fallback = stem.to_owned();
    }

    for (index, mut item) in themes.into_iter().enumerate() {
        if item.name.is_empty() {
            item.name = fallback.clone();
        }
        write_theme(&item, &destination.join(index.to_string()))?;
    }
    Ok(fs::read_dir(destination)?.count())
}

fn write_theme(theme: &Theme, directory: &Path) -> Result<()> {
    fs::create_dir_all(directory).with_context(|| {
        mirrorage_core::loc!(
            format,
            "创建目录 {}",
            "Create directory {}",
            directory.display()
        )
    })?;
    let mut cursors: BTreeMap<String, Vec<ManifestImage>> = BTreeMap::new();
    for (role, frames) in &theme.cursors {
        let mut list = Vec::with_capacity(frames.len());
        for (idx, frame) in frames.iter().enumerate() {
            let file = format!("{role}-{idx}.png");
            let path = directory.join(&file);
            frame
                .image
                .save_with_format(&path, image::ImageFormat::Png)
                .with_context(|| {
                    mirrorage_core::loc!(format, "写出 {}", "Write {}", path.display())
                })?;
            list.push(ManifestImage {
                file,
                scale: frame.scale,
                hotspot_x: frame.hotspot_x,
                hotspot_y: frame.hotspot_y,
            });
        }
        cursors.insert(role.clone(), list);
    }
    let manifest = Manifest {
        name: theme.name.clone(),
        cursors,
    };
    let json = serde_json::to_vec(&manifest).context(mirrorage_core::locale::tr(
        "序列化 theme.json",
        "Serialize theme.json",
    ))?;
    fs::write(directory.join("theme.json"), json).context(mirrorage_core::locale::tr(
        "写入 theme.json",
        "Write theme.json",
    ))?;
    Ok(())
}

/// 按角色别名表解析主题全部角色帧。
pub fn resolve_cursors<F>(roles: &[(&str, &[&str])], mut decode: F) -> BTreeMap<String, Vec<Frame>>
where
    F: FnMut(&str) -> Vec<Frame>,
{
    let mut cursors = BTreeMap::new();
    for &(role, aliases) in roles {
        for &alias in aliases {
            let frames = decode(alias);
            if !frames.is_empty() {
                cursors.insert(role.to_owned(), frames);
                break;
            }
        }
    }
    cursors
}

/// 从 `index.theme` 的 `[Icon Theme]` 段读取主题名称。
pub fn index_theme_name(files: &BTreeMap<String, Vec<u8>>, root: &str) -> String {
    let fallback = if root == "." {
        String::new()
    } else {
        path_base(root).to_owned()
    };
    let Some(bytes) = files.get(&path_join(root, "index.theme")) else {
        return fallback;
    };
    let text = String::from_utf8_lossy(bytes);
    let mut section = "";
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            section = line;
        } else if section == "[Icon Theme]"
            && let Some(val) = line.strip_prefix("Name=")
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
    }
    fallback
}

/// 规范化内部 POSIX 逻辑路径。
pub fn clean_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

pub fn path_join(base: &str, elem: &str) -> String {
    if base.is_empty() || base == "." {
        clean_path(elem)
    } else if elem.is_empty() || elem == "." {
        base.to_owned()
    } else {
        clean_path(&format!("{base}/{elem}"))
    }
}

pub fn path_dir(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => dir.to_owned(),
        _ => ".".to_owned(),
    }
}

pub fn path_base(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, base)| base)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::import_cursor_theme;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mirrorage-cursortheme-{}-{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn build_minimal_cur() -> Vec<u8> {
        // 1x1 32bpp CUR 文件：ICONDIR (6) + ICONDIRENTRY (16) + BITMAPINFOHEADER (40) + pixel (4) + mask (4)
        let mut cur = Vec::new();
        cur.extend_from_slice(&0_u16.to_le_bytes()); // reserved
        cur.extend_from_slice(&2_u16.to_le_bytes()); // type = 2 (CUR)
        cur.extend_from_slice(&1_u16.to_le_bytes()); // count = 1
        // ICONDIRENTRY
        cur.push(1); // width
        cur.push(1); // height
        cur.push(0); // color count
        cur.push(0); // reserved
        cur.extend_from_slice(&0_u16.to_le_bytes()); // hotspot x
        cur.extend_from_slice(&0_u16.to_le_bytes()); // hotspot y
        cur.extend_from_slice(&48_u32.to_le_bytes()); // bytes in res (40 + 4 + 4)
        cur.extend_from_slice(&22_u32.to_le_bytes()); // offset (6 + 16)
        // BITMAPINFOHEADER
        cur.extend_from_slice(&40_u32.to_le_bytes());
        cur.extend_from_slice(&1_i32.to_le_bytes()); // width
        cur.extend_from_slice(&2_i32.to_le_bytes()); // height * 2
        cur.extend_from_slice(&1_u16.to_le_bytes()); // planes
        cur.extend_from_slice(&32_u16.to_le_bytes()); // bpp
        cur.extend_from_slice(&0_u32.to_le_bytes()); // compression BI_RGB
        cur.extend_from_slice(&[0_u8; 20]);
        // 1x1 BGRA pixel (opaque red)
        cur.extend_from_slice(&[0, 0, 255, 255]);
        // AND mask row (4-byte aligned)
        cur.extend_from_slice(&[0, 0, 0, 0]);
        cur
    }

    fn build_minimal_xcursor() -> Vec<u8> {
        // Xcur header (16) + 1 TOC entry (12) + image chunk (36 + 4)
        let mut out = Vec::new();
        out.extend_from_slice(b"Xcur");
        out.extend_from_slice(&16_u32.to_le_bytes()); // header size
        out.extend_from_slice(&0x10000_u32.to_le_bytes()); // version
        out.extend_from_slice(&1_u32.to_le_bytes()); // ntoc
        // TOC entry
        out.extend_from_slice(&0xfffd_0002_u32.to_le_bytes()); // type = IMAGE
        out.extend_from_slice(&24_u32.to_le_bytes()); // subtype / nominal size
        out.extend_from_slice(&28_u32.to_le_bytes()); // position (16 + 12)
        // Image chunk header (36 bytes)
        out.extend_from_slice(&36_u32.to_le_bytes()); // chunk header size
        out.extend_from_slice(&0xfffd_0002_u32.to_le_bytes());
        out.extend_from_slice(&24_u32.to_le_bytes());
        out.extend_from_slice(&1_u32.to_le_bytes()); // version
        out.extend_from_slice(&1_u32.to_le_bytes()); // width
        out.extend_from_slice(&1_u32.to_le_bytes()); // height
        out.extend_from_slice(&0_u32.to_le_bytes()); // hotspot x
        out.extend_from_slice(&0_u32.to_le_bytes()); // hotspot y
        out.extend_from_slice(&0_u32.to_le_bytes()); // delay
        // 1x1 BGRA pixel
        out.extend_from_slice(&[255, 0, 0, 255]);
        out
    }

    /// 单个 Windows `.cur` 文件导入并导出 `theme.json` + PNG。
    #[test]
    fn imports_single_cur_file() {
        let dir = temp_dir("cur");
        let src = dir.join("Sample.cur");
        let dst = dir.join("out");
        std::fs::write(&src, build_minimal_cur()).expect("write cur");
        import_cursor_theme(&src, &dst).expect("import cur");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dst.join("0/theme.json")).expect("read json"))
                .expect("parse json");
        assert_eq!(json["name"], "Sample");
        assert!(dst.join("0/default-0.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `.tar.gz` 内 Xcursor 主题导入并解析 `index.theme` 与角色。
    #[test]
    fn imports_tar_gz_xcursor_theme() {
        let dir = temp_dir("xcur");
        let src = dir.join("demo.tar.gz");
        let dst = dir.join("out");

        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let index_data = b"[Icon Theme]\nName=DemoCursor\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(index_data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "Demo/index.theme", &index_data[..])
                .expect("append index");

            let xcur = build_minimal_xcursor();
            let mut xh = tar::Header::new_gnu();
            xh.set_size(xcur.len() as u64);
            xh.set_mode(0o644);
            xh.set_cksum();
            builder
                .append_data(&mut xh, "Demo/cursors/left_ptr", &xcur[..])
                .expect("append xcur");
            builder.finish().expect("finish tar");
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&tar_bytes).expect("gz write");
        std::fs::write(&src, gz.finish().expect("gz finish")).expect("write tar.gz");

        import_cursor_theme(&src, &dst).expect("import xcursor");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dst.join("0/theme.json")).expect("read json"))
                .expect("parse json");
        assert_eq!(json["name"], "DemoCursor");
        assert_eq!(json["cursors"]["default"][0]["file"], "default-0.png");
        assert!(dst.join("0/default-0.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// KDE SVG `cursors_scalable` 光标光栅化导出测试。
    #[test]
    fn imports_kde_scalable_svg_theme() {
        let dir = temp_dir("kde");
        let theme_dir = dir.join("MyKDE");
        let svg_dir = theme_dir.join("cursors_scalable/default");
        std::fs::create_dir_all(&svg_dir).expect("mkdir");
        std::fs::write(theme_dir.join("index.theme"), "[Icon Theme]\nName=MyKDE\n").expect("index");
        std::fs::write(
            svg_dir.join("metadata.json"),
            r#"[{"filename":"arrow.svg","hotspot_x":1,"hotspot_y":2,"nominal_size":24}]"#,
        )
        .expect("meta");
        std::fs::write(
            svg_dir.join("arrow.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect width="24" height="24" fill="#ff0000"/></svg>"##,
        )
        .expect("svg");

        let dst = dir.join("out");
        import_cursor_theme(&theme_dir, &dst).expect("import kde");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dst.join("0/theme.json")).expect("read json"))
                .expect("parse json");
        assert_eq!(json["name"], "MyKDE");
        assert_eq!(json["cursors"]["default"].as_array().map(Vec::len), Some(3));
        assert!(dst.join("0/default-0.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
