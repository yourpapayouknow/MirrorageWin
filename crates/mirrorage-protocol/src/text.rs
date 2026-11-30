//! 协议文本解码。

/// 解码服务器桌面名称：去掉尾部 NUL，UTF-8 失败时按 Latin-1。
pub fn decode_desktop_name(bytes: &[u8]) -> String {
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == 0 {
        end -= 1;
    }
    let name = &bytes[..end];
    match std::str::from_utf8(name) {
        Ok(text) => text.to_owned(),
        Err(_) => name.iter().map(|&byte| char::from(byte)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::decode_desktop_name;

    #[test]
    fn trims_nuls_and_decodes_utf8() {
        assert_eq!(decode_desktop_name(b"Mac\0\0"), "Mac");
        assert_eq!(decode_desktop_name("东京".as_bytes()), "东京");
        assert_eq!(decode_desktop_name(&[]), "");
    }

    #[test]
    fn falls_back_to_latin1() {
        assert_eq!(
            decode_desktop_name(&[0x4d, 0x61, 0x63, 0xff]),
            "Mac\u{00ff}"
        );
    }
}
