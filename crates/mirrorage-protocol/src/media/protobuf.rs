//! 最小 protobuf 编解码：varint 与长度前缀字段。

use super::{MediaError, Result};

const MAX_FIELDS: usize = 4096;

/// protobuf 字段值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoValue {
    /// varint。
    Uint(u64),
    /// 长度前缀字节。
    Bytes(Vec<u8>),
}

/// protobuf 字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtoField {
    /// 字段号。
    pub number: u64,
    /// 字段值。
    pub value: ProtoValue,
}

/// protobuf 写入器。
#[derive(Debug, Default, Clone)]
pub struct ProtoBuilder {
    bytes: Vec<u8>,
}

impl ProtoBuilder {
    /// 创建空消息。
    pub const fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    /// 追加 varint 字段。
    pub fn uint(mut self, number: u64, value: u64) -> Self {
        write_varint(&mut self.bytes, number << 3);
        write_varint(&mut self.bytes, value);
        self
    }

    /// 追加字节字段。
    pub fn bytes(mut self, number: u64, value: &[u8]) -> Self {
        write_varint(&mut self.bytes, (number << 3) | 2);
        write_varint(&mut self.bytes, value.len() as u64);
        self.bytes.extend_from_slice(value);
        self
    }

    /// 追加嵌套消息字段。
    pub fn message(mut self, number: u64, value: &Self) -> Self {
        self = self.bytes(number, &value.bytes);
        self
    }

    /// 取字节。
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// 取出字节。
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// 写 varint。
fn write_varint(output: &mut Vec<u8>, mut value: u64) {
    while value > 0x7f {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

/// 解析整条 protobuf。
pub fn parse(data: &[u8]) -> Result<Vec<ProtoField>> {
    let mut fields = Vec::new();
    let mut offset = 0;
    while offset < data.len() {
        if fields.len() >= MAX_FIELDS {
            return Err(MediaError::Protocol(
                mirrorage_core::locale::tr("protobuf 字段过多", "Too many protobuf fields").into(),
            ));
        }
        let tag = read_varint(data, &mut offset)?;
        let number = tag >> 3;
        if number == 0 {
            return Err(MediaError::Protocol(
                mirrorage_core::locale::tr("protobuf 字段号为 0", "protobuf field number is 0")
                    .into(),
            ));
        }
        let value = match tag & 7 {
            0 => ProtoValue::Uint(read_varint(data, &mut offset)?),
            2 => {
                let length = usize::try_from(read_varint(data, &mut offset)?).map_err(|_| {
                    MediaError::Protocol(
                        mirrorage_core::locale::tr("protobuf 长度溢出", "protobuf length overflow")
                            .into(),
                    )
                })?;
                let end = offset
                    .checked_add(length)
                    .filter(|end| *end <= data.len())
                    .ok_or_else(|| {
                        MediaError::Protocol(
                            mirrorage_core::locale::tr(
                                "protobuf 字节被截断",
                                "protobuf bytes truncated",
                            )
                            .into(),
                        )
                    })?;
                let bytes = data[offset..end].to_vec();
                offset = end;
                ProtoValue::Bytes(bytes)
            }
            1 => {
                offset = offset
                    .checked_add(8)
                    .filter(|end| *end <= data.len())
                    .ok_or_else(|| {
                        MediaError::Protocol(
                            mirrorage_core::locale::tr(
                                "protobuf fixed64 被截断",
                                "protobuf fixed64 truncated",
                            )
                            .into(),
                        )
                    })?;
                continue;
            }
            5 => {
                offset = offset
                    .checked_add(4)
                    .filter(|end| *end <= data.len())
                    .ok_or_else(|| {
                        MediaError::Protocol(
                            mirrorage_core::locale::tr(
                                "protobuf fixed32 被截断",
                                "protobuf fixed32 truncated",
                            )
                            .into(),
                        )
                    })?;
                continue;
            }
            other => {
                return Err(MediaError::Protocol(mirrorage_core::loc!(
                    format,
                    "protobuf 线类型 {other} 不支持",
                    "Unsupported protobuf wire type {other}"
                )));
            }
        };
        fields.push(ProtoField { number, value });
    }
    Ok(fields)
}

/// 读 varint。
fn read_varint(data: &[u8], offset: &mut usize) -> Result<u64> {
    let mut value = 0_u64;
    for shift in (0..=63).step_by(7) {
        let byte = *data.get(*offset).ok_or_else(|| {
            MediaError::Protocol(
                mirrorage_core::locale::tr("protobuf varint 被截断", "protobuf varint truncated")
                    .into(),
            )
        })?;
        *offset += 1;
        if shift == 63 && byte > 1 {
            return Err(MediaError::Protocol(
                mirrorage_core::locale::tr("protobuf varint 溢出", "protobuf varint overflow")
                    .into(),
            ));
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(MediaError::Protocol(
        mirrorage_core::locale::tr("protobuf varint 过长", "protobuf varint too long").into(),
    ))
}

/// 取第一个 varint 字段。
pub fn uint(fields: &[ProtoField], number: u64) -> Option<u64> {
    fields.iter().find_map(|field| {
        if field.number == number
            && let ProtoValue::Uint(value) = &field.value
        {
            return Some(*value);
        }
        None
    })
}

/// 取第一个字节字段。
pub fn bytes(fields: &[ProtoField], number: u64) -> Option<&[u8]> {
    fields.iter().find_map(|field| {
        if field.number == number
            && let ProtoValue::Bytes(value) = &field.value
        {
            return Some(value.as_slice());
        }
        None
    })
}

/// 解析所有嵌套消息字段。
pub fn messages(fields: &[ProtoField], number: u64) -> Result<Vec<Vec<ProtoField>>> {
    let mut result = Vec::new();
    for field in fields {
        if field.number == number
            && let ProtoValue::Bytes(value) = &field.value
            && let Ok(nested) = parse(value)
        {
            result.push(nested);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{ProtoBuilder, ProtoValue, bytes, messages, parse, uint};

    #[test]
    fn encodes_and_parses_nested_messages() {
        let inner = ProtoBuilder::new().uint(1, 7).bytes(2, b"hi");
        let outer = ProtoBuilder::new()
            .uint(1, 5)
            .bytes(3, b"x")
            .message(5, &inner);
        let wire = outer.into_bytes();
        let fields = parse(&wire).expect("解析");
        assert_eq!(uint(&fields, 1), Some(5));
        assert_eq!(bytes(&fields, 3), Some(b"x".as_slice()));
        let nested = messages(&fields, 5).expect("嵌套");
        assert_eq!(nested.len(), 1);
        assert_eq!(uint(&nested[0], 1), Some(7));
        assert_eq!(bytes(&nested[0], 2), Some(b"hi".as_slice()));
    }

    #[test]
    fn skips_fixed_fields_and_rejects_truncation() {
        let wire = [0x09, 1, 2, 3, 4, 5, 6, 7, 8, 0x10, 9];
        let fields = parse(&wire).expect("fixed64");
        assert_eq!(uint(&fields, 2), Some(9));
        assert!(parse(&[0x2a, 0xff]).is_err());
        assert!(parse(&[0]).is_err());
        assert!(matches!(
            parse(&[0x08, 0xff, 0xff]),
            Err(super::MediaError::Protocol(_))
        ));
        let value = ProtoValue::Bytes(vec![1]);
        assert_eq!(value, ProtoValue::Bytes(vec![1]));
    }
}
