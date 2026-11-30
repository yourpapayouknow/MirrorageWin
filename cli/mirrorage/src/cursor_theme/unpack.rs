//! 递归解包器：支持单文件、目录、tar、zip、7z 及 gzip/xz/bzip2/zstd 压缩流。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use anyhow::{Context, Result, bail};
use bzip2_rs::DecoderReader as Bz2Decoder;
use flate2::read::GzDecoder;
use ruzstd::decoding::StreamingDecoder as ZstdDecoder;
use sevenz_rust2::{ArchiveReader, Password};
use tar::Archive as TarArchive;
use zip::ZipArchive;

use super::{MAX_DEPTH, MAX_FILE_SIZE, MAX_TOTAL_SIZE, clean_path, path_base, path_dir, path_join};

struct Unpacker {
    files: BTreeMap<String, Vec<u8>>,
    links: HashMap<String, String>,
    total: usize,
    failure: Option<anyhow::Error>,
}

impl Unpacker {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            links: HashMap::new(),
            total: 0,
            failure: None,
        }
    }

    fn record_err(&mut self, err: anyhow::Error) {
        if self.failure.is_none() {
            self.failure = Some(err);
        }
    }

    fn read_limited(&mut self, mut reader: impl Read, limit: usize, name: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = [0_u8; 8192];
        loop {
            let n = reader
                .read(&mut buf)
                .with_context(|| format!("读取 {name}"))?;
            if n == 0 {
                break;
            }
            self.total = self.total.saturating_add(n);
            if self.total > MAX_TOTAL_SIZE {
                bail!("光标主题压缩包体积超过限制");
            }
            if out.len().saturating_add(n) > limit {
                bail!("文件 {name} 超过大小限制");
            }
            out.extend_from_slice(&buf[..n]);
        }
        Ok(out)
    }

    fn extract(&mut self, data: Vec<u8>, name: &str, root: &str, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            bail!("光标主题 {name} 嵌套层级过深");
        }
        if data.starts_with(&[0x1f, 0x8b, 0x08]) {
            let mut dec = GzDecoder::new(Cursor::new(&data));
            let next = self.read_limited(&mut dec, MAX_TOTAL_SIZE, name)?;
            return self.extract(next, &trim_archive_ext(name), root, depth + 1);
        }
        if data.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
            let mut buf = Vec::new();
            let mut reader = BufReader::new(Cursor::new(&data));
            lzma_rs::xz_decompress(&mut reader, &mut buf)
                .with_context(|| format!("解压 xz 失败: {name}"))?;
            self.total = self.total.saturating_add(buf.len());
            if self.total > MAX_TOTAL_SIZE {
                bail!("光标主题压缩包体积超过限制");
            }
            return self.extract(buf, &trim_archive_ext(name), root, depth + 1);
        }
        if data.len() >= 10 && data.starts_with(b"BZh") && &data[4..10] == b"1AY&SY" {
            let mut dec = Bz2Decoder::new(Cursor::new(&data));
            let next = self.read_limited(&mut dec, MAX_TOTAL_SIZE, name)?;
            return self.extract(next, &trim_archive_ext(name), root, depth + 1);
        }
        if data.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
            let mut dec = ZstdDecoder::new(Cursor::new(&data))
                .with_context(|| format!("初始化 zstd 解码失败: {name}"))?;
            let next = self.read_limited(&mut dec, MAX_TOTAL_SIZE, name)?;
            return self.extract(next, &trim_archive_ext(name), root, depth + 1);
        }
        if data.len() >= 262 && &data[257..262] == b"ustar" {
            return self.extract_tar(&data, root, depth);
        }
        if data.starts_with(b"PK\x03\x04") {
            return self.extract_zip(&data, root, depth);
        }
        if data.starts_with(&[b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c]) {
            return self.extract_7z(&data, root, depth);
        }
        if data.starts_with(b"Rar!\x1a\x07") {
            bail!("暂不支持 RAR 格式压缩包，请转换为 zip/7z/tar 后重试");
        }
        if data.len() > MAX_FILE_SIZE {
            bail!("文件 {name} 超过单文件大小限制");
        }
        self.files.insert(name.to_owned(), data);
        Ok(())
    }

    fn add_entry(&mut self, root: &str, raw_name: &str, data: Vec<u8>, depth: usize) -> Result<()> {
        if raw_name.ends_with('/') {
            return Ok(());
        }
        let cleaned = clean_path(raw_name);
        if cleaned.is_empty()
            || cleaned.starts_with("__MACOSX/")
            || path_base(&cleaned).starts_with("._")
        {
            return Ok(());
        }
        let full = path_join(root, &cleaned);
        let sub_root = trim_archive_ext(&full);
        if sub_root == full {
            if data.len() > MAX_FILE_SIZE {
                bail!("文件 {full} 超过单文件大小限制");
            }
            self.files.insert(full, data);
            Ok(())
        } else {
            self.extract(data, &full, &sub_root, depth + 1)
        }
    }

    fn extract_tar(&mut self, data: &[u8], root: &str, depth: usize) -> Result<()> {
        let mut archive = TarArchive::new(Cursor::new(data));
        let entries = archive.entries().context("读取 tar 归档")?;
        for entry in entries {
            let mut entry = entry.context("读取 tar 条目")?;
            let entry_type = entry.header().entry_type();
            let raw_name = entry
                .path()
                .context("读取 tar 路径")?
                .to_string_lossy()
                .into_owned();
            let cleaned = clean_path(&raw_name);
            let full = path_join(root, &cleaned);
            if entry_type.is_file() {
                match self.read_limited(&mut entry, MAX_FILE_SIZE, &raw_name) {
                    Ok(content) => {
                        if let Err(err) = self.add_entry(root, &raw_name, content, depth) {
                            self.record_err(err);
                        }
                    }
                    Err(err) => self.record_err(err),
                }
            } else if entry_type.is_symlink() {
                if let Ok(Some(target)) = entry.link_name() {
                    let t = target.to_string_lossy();
                    let dir = path_dir(&full);
                    self.links.insert(full, path_join(&dir, &t));
                }
            } else if entry_type.is_hard_link()
                && let Ok(Some(target)) = entry.link_name()
            {
                let t = clean_path(&target.to_string_lossy());
                self.links.insert(full, path_join(root, &t));
            }
        }
        Ok(())
    }

    fn extract_zip(&mut self, data: &[u8], root: &str, depth: usize) -> Result<()> {
        let mut archive = ZipArchive::new(Cursor::new(data)).context("读取 zip 归档")?;
        for idx in 0..archive.len() {
            let mut entry = archive.by_index(idx).context("读取 zip 条目")?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_owned();
            match self.read_limited(&mut entry, MAX_FILE_SIZE, &name) {
                Ok(content) => {
                    if let Err(err) = self.add_entry(root, &name, content, depth) {
                        self.record_err(err);
                    }
                }
                Err(err) => self.record_err(err),
            }
        }
        Ok(())
    }

    fn extract_7z(&mut self, data: &[u8], root: &str, depth: usize) -> Result<()> {
        let mut reader =
            ArchiveReader::new(Cursor::new(data), Password::empty()).context("读取 7z 归档")?;
        let mut items: Vec<(String, Vec<u8>)> = Vec::new();
        let mut total = self.total;
        let mut overflow = false;
        reader
            .for_each_entries(|entry, stream| {
                if entry.is_directory() {
                    return Ok(true);
                }
                let mut content = Vec::new();
                let mut buf = [0_u8; 8192];
                loop {
                    let n = stream.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    total = total.saturating_add(n);
                    if total > MAX_TOTAL_SIZE || content.len().saturating_add(n) > MAX_FILE_SIZE {
                        overflow = true;
                        return Ok(false);
                    }
                    content.extend_from_slice(&buf[..n]);
                }
                items.push((entry.name().to_owned(), content));
                Ok(true)
            })
            .context("解压 7z 条目")?;
        if overflow {
            bail!("7z 压缩包体积超过限制");
        }
        self.total = total;
        for (name, content) in items {
            if let Err(err) = self.add_entry(root, &name, content, depth) {
                self.record_err(err);
            }
        }
        Ok(())
    }

    fn resolve_links(&mut self) {
        let mut names: Vec<String> = self.files.keys().cloned().collect();
        for name in &names {
            let content = &self.files[name];
            if content.is_empty() || content.len() > 1024 {
                continue;
            }
            let Ok(text) = std::str::from_utf8(content) else {
                continue;
            };
            if text.chars().any(|c| c.is_control()) {
                continue;
            }
            let dir = path_dir(name);
            let target = path_join(&dir, text);
            let prefix = format!("{target}/");
            let self_prefix = format!("{name}/");
            let exists = self.files.contains_key(&target)
                || self.links.contains_key(&target)
                || self.files.keys().any(|k| k.starts_with(&prefix));
            if !self_prefix.starts_with(&prefix) && exists {
                self.links.insert(name.clone(), target);
            }
        }
        for link in self.links.keys() {
            self.files.remove(link);
        }
        for _ in 0..8 {
            names = self.files.keys().cloned().collect();
            let mut resolved = Vec::new();
            for (name, target) in &self.links {
                if let Some(content) = self.files.get(target) {
                    resolved.push((name.clone(), content.clone()));
                } else {
                    let prefix = format!("{target}/");
                    let self_prefix = format!("{name}/");
                    if !self_prefix.starts_with(&prefix) {
                        for file in &names {
                            if let Some(suffix) = file.strip_prefix(target)
                                && suffix.starts_with('/')
                            {
                                resolved
                                    .push((format!("{name}{suffix}"), self.files[file].clone()));
                            }
                        }
                    }
                }
            }
            let mut added = false;
            for (name, content) in resolved {
                if let std::collections::btree_map::Entry::Vacant(entry) = self.files.entry(name) {
                    entry.insert(content);
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
    }
}

/// 解包源路径（目录、单文件或压缩包）为逻辑文件映射。
pub fn unpack_path(source: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut unpacker = Unpacker::new();
    if source.is_dir() {
        collect_dir(source, source, &mut unpacker)?;
        unpacker.resolve_links();
        return Ok(unpacker.files);
    }
    let bytes = fs::read(source).with_context(|| format!("读取 {}", source.display()))?;
    unpacker.total = bytes.len();
    if unpacker.total > MAX_TOTAL_SIZE {
        bail!("光标主题文件体积超过限制");
    }
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("cursor-theme");
    unpacker.extract(bytes, name, "", 0)?;
    if unpacker.files.is_empty()
        && let Some(err) = unpacker.failure
    {
        return Err(err);
    }
    unpacker.resolve_links();
    Ok(unpacker.files)
}

fn collect_dir(root: &Path, dir: &Path, unpacker: &mut Unpacker) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("读取目录 {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_dir(root, &path, unpacker)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let data = fs::read(&path).with_context(|| format!("读取 {}", path.display()))?;
            unpacker.total = unpacker.total.saturating_add(data.len());
            if unpacker.total > MAX_TOTAL_SIZE {
                bail!("光标主题目录体积超过限制");
            }
            if data.len() <= MAX_FILE_SIZE {
                unpacker.files.insert(clean_path(&rel), data);
            }
        }
    }
    Ok(())
}

/// 去除已知压缩/归档扩展名。
pub fn trim_archive_ext(mut name: &str) -> String {
    const EXTS: &[&str] = &[
        ".gz", ".tgz", ".xz", ".txz", ".bz2", ".tbz", ".tbz2", ".zst", ".tzst", ".tar", ".zip",
        ".7z", ".rar",
    ];
    loop {
        let lower = name.to_ascii_lowercase();
        if let Some(ext) = EXTS.iter().find(|&&ext| lower.ends_with(ext)) {
            name = &name[..name.len() - ext.len()];
        } else {
            return name.to_owned();
        }
    }
}
