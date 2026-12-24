//! NSKeyedArchiver 字符串字典编解码。

use std::io::Cursor;

use plist::{Dictionary, Uid, Value};

/// 键值归档错误。
#[derive(Debug, thiserror::Error)]
pub enum KeyedError {
    /// plist 编解码失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("键值归档格式错误: ", "Keyed archive format error: "))]
    Format(String),
    /// 根对象不是字典。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("键值归档根对象不是字典", "Keyed archive root is not a dictionary"))]
    Root,
    /// 引用越界。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("键值归档引用越界", "Keyed archive reference out of bounds"))]
    Reference,
    /// 键不是字符串。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("键值归档键不是字符串", "Keyed archive key is not a string"))]
    Key,
    /// 键与值数量不一致。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("键值归档键值数量不一致", "Keyed archive key and value counts differ"))]
    Mismatch,
}

/// 编码字符串字典。
pub fn encode_dict(fields: &[(&str, &str)]) -> Result<Vec<u8>, KeyedError> {
    let mut objects = vec![Value::String("$null".into()), Value::String(String::new())];
    let mut keys = Vec::with_capacity(fields.len());
    let mut values = Vec::with_capacity(fields.len());
    for (key, value) in fields {
        keys.push(Value::Uid(Uid::new(objects.len() as u64)));
        objects.push(Value::String((*key).into()));
        values.push(Value::Uid(Uid::new(objects.len() as u64)));
        objects.push(Value::String((*value).into()));
    }
    let class = Uid::new(objects.len() as u64);
    let mut classes = Dictionary::new();
    classes.insert("$classname".into(), Value::String("NSDictionary".into()));
    classes.insert(
        "$classes".into(),
        Value::Array(vec![
            Value::String("NSDictionary".into()),
            Value::String("NSObject".into()),
        ]),
    );
    objects.push(Value::Dictionary(classes));
    let mut dictionary = Dictionary::new();
    dictionary.insert("NS.keys".into(), Value::Array(keys));
    dictionary.insert("NS.objects".into(), Value::Array(values));
    dictionary.insert("$class".into(), Value::Uid(class));
    objects[1] = Value::Dictionary(dictionary);

    let mut top = Dictionary::new();
    top.insert("root".into(), Value::Uid(Uid::new(1)));
    let mut document = Dictionary::new();
    document.insert("$archiver".into(), Value::String("NSKeyedArchiver".into()));
    document.insert("$version".into(), Value::Integer(100_000.into()));
    document.insert("$top".into(), Value::Dictionary(top));
    document.insert("$objects".into(), Value::Array(objects));
    let mut output = Vec::new();
    Value::Dictionary(document)
        .to_writer_binary(&mut output)
        .map_err(|error| KeyedError::Format(error.to_string()))?;
    Ok(output)
}

/// 解码字符串字典。
pub fn decode_dict(data: &[u8]) -> Result<Vec<(String, String)>, KeyedError> {
    let document = Value::from_reader(Cursor::new(data))
        .map_err(|error| KeyedError::Format(error.to_string()))?;
    let document = document.as_dictionary().ok_or(KeyedError::Root)?;
    let objects = document
        .get("$objects")
        .and_then(Value::as_array)
        .ok_or(KeyedError::Format(
            mirrorage_core::locale::tr("缺少 $objects", "Missing $objects").into(),
        ))?;
    let top = document
        .get("$top")
        .and_then(Value::as_dictionary)
        .ok_or(KeyedError::Format(
            mirrorage_core::locale::tr("缺少 $top", "Missing $top").into(),
        ))?;
    let resolve = |value: Option<&Value>| -> Result<&Value, KeyedError> {
        let index = value
            .and_then(Value::as_uid)
            .map(|uid| uid.get() as usize)
            .ok_or(KeyedError::Reference)?;
        objects.get(index).ok_or(KeyedError::Reference)
    };
    let root = resolve(top.get("root"))?;
    let root = root.as_dictionary().ok_or(KeyedError::Root)?;
    let keys = root
        .get("NS.keys")
        .and_then(Value::as_array)
        .ok_or(KeyedError::Mismatch)?;
    let values = root
        .get("NS.objects")
        .and_then(Value::as_array)
        .ok_or(KeyedError::Mismatch)?;
    if keys.len() != values.len() {
        return Err(KeyedError::Mismatch);
    }
    let mut fields = Vec::with_capacity(keys.len());
    for (key, value) in keys.iter().zip(values) {
        let name = resolve(Some(key))?.as_string().ok_or(KeyedError::Key)?;
        if let Some(text) = resolve(Some(value))?.as_string() {
            fields.push((name.to_string(), text.to_string()));
        }
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::{decode_dict, encode_dict};

    /// 字典编解码往返。
    #[test]
    fn dictionary_round_trips() {
        let encoded = encode_dict(&[
            ("action", "occupied"),
            ("namespace", "io.nekohasekai.screensharing"),
            ("to", "17"),
        ])
        .expect("编码");
        let decoded = decode_dict(&encoded).expect("解码");
        assert_eq!(
            decoded,
            [
                ("action".to_string(), "occupied".to_string()),
                (
                    "namespace".to_string(),
                    "io.nekohasekai.screensharing".to_string()
                ),
                ("to".to_string(), "17".to_string()),
            ]
        );
    }

    /// 非字典输入被拒绝。
    #[test]
    fn rejects_invalid_document() {
        assert!(decode_dict(b"not a plist").is_err());
        assert!(decode_dict(&[]).is_err());
    }

    /// 验证非字符串值的过滤。
    #[test]
    fn skp_nstr() {
        let archive = encode_dict(&[("action", "occupied"), ("extra", "unused")]).unwrap();
        let mut document = plist::Value::from_reader(std::io::Cursor::new(archive)).unwrap();
        let objects = document.as_dictionary_mut().unwrap()["$objects"]
            .as_array_mut()
            .unwrap();
        objects[5] = plist::Value::Boolean(true);
        let mut bytes = Vec::new();
        document.to_writer_binary(&mut bytes).unwrap();
        assert_eq!(
            decode_dict(&bytes).unwrap(),
            [("action".into(), "occupied".into())]
        );
    }
}
