//! 已知服务器指纹存储。

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

/// 提示用户确认服务器指纹。
pub fn confirm(fingerprint: &str) -> bool {
    ask(&format!("未知服务器指纹: {fingerprint}"))
}

/// 输出确认提示并读取用户选择。
pub fn ask(message: &str) -> bool {
    println!("{message}");
    mirrorage_core::loc!(
        print,
        "信任并保存该指纹? [y/N] ",
        "Trust and save this fingerprint? [y/N] "
    );
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("y")
}

/// 解析十六进制指纹，沿用 Apple 路径对分隔符的容忍规则。
pub fn prsfpr(value: &str) -> Result<[u8; 32]> {
    let cleaned: String = value.chars().filter(char::is_ascii_hexdigit).collect();
    let mut fingerprint = [0; 32];
    mirrorage_core::loc!(
        ensure,
        cleaned.len() == fingerprint.len() * 2,
        "指纹必须是 64 个十六进制字符",
        "Fingerprint must contain 64 hexadecimal characters"
    );
    for (index, byte) in fingerprint.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&cleaned[index * 2..index * 2 + 2], 16)?;
    }
    Ok(fingerprint)
}

/// 读取已知主机（`host:port` → 十六进制指纹）。
pub fn load() -> BTreeMap<String, String> {
    store_path()
        .map(|path| load_from(&path))
        .unwrap_or_default()
}

/// 保存主机指纹。
pub fn save(host: &str, port: u16, fingerprint: &[u8; 32]) -> std::io::Result<()> {
    let path = store_path().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            mirrorage_core::locale::tr(
                "找不到指纹存储目录",
                "Fingerprint storage directory not found",
            ),
        )
    })?;
    save_to(&path, host, port, fingerprint)
}

/// 指纹文件路径：`%APPDATA%\Mirrorage\known_hosts` 或 `~/.config/mirrorage/known_hosts`。
fn store_path() -> Option<PathBuf> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("Mirrorage").join("known_hosts"));
    }
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("mirrorage")
            .join("known_hosts")
    })
}

/// 从文件读取条目。
fn load_from(path: &Path) -> BTreeMap<String, String> {
    let Ok(text) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        if let (Some(key), Some(value)) = (parts.next(), parts.next()) {
            entries.insert(key.to_string(), value.to_string());
        }
    }
    entries
}

/// 写入一条主机指纹。
fn save_to(path: &Path, host: &str, port: u16, fingerprint: &[u8; 32]) -> std::io::Result<()> {
    let mut entries = load_from(path);
    entries.insert(
        format!("{host}:{port}"),
        mirrorage_protocol::fingerprint_hex(fingerprint),
    );
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = String::from("# Mirrorage known hosts\n");
    for (key, value) in entries {
        text.push_str(&key);
        text.push(' ');
        text.push_str(&value);
        text.push('\n');
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{load_from, save_to};

    /// 已知主机文件往返。
    #[test]
    fn round_trips_known_hosts() {
        let path = std::env::temp_dir().join(format!("mirrorage-known-{}.txt", std::process::id()));
        let fingerprint = [0xAB_u8; 32];
        save_to(&path, "mac", 5900, &fingerprint).expect("save");
        let entries = load_from(&path);
        assert_eq!(
            entries.get("mac:5900"),
            Some(&mirrorage_protocol::fingerprint_hex(&fingerprint))
        );
        let _ = std::fs::remove_file(&path);
    }
}
