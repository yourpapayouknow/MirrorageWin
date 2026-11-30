//! 有界字节读取与大端/小端写入。

use std::io::Read;

use crate::error::{Error, Result};

/// 借用输入缓冲的游标读取器。
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    /// 创建读取器。
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    /// 已消费字节数。
    pub const fn position(&self) -> usize {
        self.position
    }

    /// 剩余字节数。
    pub const fn remaining(&self) -> usize {
        self.data.len() - self.position
    }

    /// 是否已读完。
    pub const fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// 读取指定长度的字节切片。
    pub fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let remaining = self.remaining();
        if length > remaining {
            return Err(Error::Truncated {
                offset: self.position,
                needed: length,
                remaining,
            });
        }
        let start = self.position;
        self.position += length;
        Ok(&self.data[start..self.position])
    }

    /// 跳过指定字节数。
    pub fn skip(&mut self, length: usize) -> Result<()> {
        self.take(length).map(|_| ())
    }

    /// 读取 1 字节。
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// 读取有符号 1 字节。
    pub fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    /// 读取大端 `u16`。
    pub fn u16_be(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    /// 读取大端 `i16`。
    pub fn i16_be(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    /// 读取大端 `u32`。
    pub fn u32_be(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    /// 读取大端 `i32`。
    pub fn i32_be(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    /// 读取大端 `u64`。
    pub fn u64_be(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    /// 读取大端 `i64`。
    pub fn i64_be(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    /// 读取小端 `u16`。
    pub fn u16_le(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    /// 读取小端 `u32`。
    pub fn u32_le(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// 读取小端 `u64`。
    pub fn u64_le(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// 读取剩余全部字节。
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = &self.data[self.position..];
        self.position = self.data.len();
        rest
    }

    /// 以子读取器读取指定长度。
    pub fn sub(&mut self, length: usize) -> Result<Reader<'a>> {
        Ok(Reader::new(self.take(length)?))
    }

    /// 读取固定长度的数组。
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self.take(N)?;
        let mut array = [0_u8; N];
        array.copy_from_slice(bytes);
        Ok(array)
    }
}

/// 追加写入的字节缓冲。
#[derive(Debug, Default, Clone)]
pub struct Writer {
    buffer: Vec<u8>,
}

impl Writer {
    /// 创建空写入器。
    pub const fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    /// 预分配容量的写入器。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buffer: Vec::with_capacity(capacity),
        }
    }

    /// 当前内容。
    pub fn as_slice(&self) -> &[u8] {
        &self.buffer
    }

    /// 取出内部缓冲。
    pub fn into_inner(self) -> Vec<u8> {
        self.buffer
    }

    /// 已写入字节数。
    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    /// 是否没有内容。
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// 清空内容。
    pub fn clear(&mut self) {
        self.buffer.clear();
    }

    /// 预留额外容量。
    pub fn reserve(&mut self, additional: usize) {
        self.buffer.reserve(additional);
    }

    /// 写入 1 字节。
    pub fn push_u8(&mut self, value: u8) {
        self.buffer.push(value);
    }

    /// 写入有符号 1 字节。
    pub fn push_i8(&mut self, value: i8) {
        self.buffer.push(value as u8);
    }

    /// 写入字节切片。
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// 写入大端 `u16`。
    pub fn push_u16_be(&mut self, value: u16) {
        self.buffer.extend_from_slice(&value.to_be_bytes());
    }

    /// 写入大端 `i16`。
    pub fn push_i16_be(&mut self, value: i16) {
        self.buffer.extend_from_slice(&value.to_be_bytes());
    }

    /// 写入大端 `u32`。
    pub fn push_u32_be(&mut self, value: u32) {
        self.buffer.extend_from_slice(&value.to_be_bytes());
    }

    /// 写入大端 `i32`。
    pub fn push_i32_be(&mut self, value: i32) {
        self.buffer.extend_from_slice(&value.to_be_bytes());
    }

    /// 写入大端 `u64`。
    pub fn push_u64_be(&mut self, value: u64) {
        self.buffer.extend_from_slice(&value.to_be_bytes());
    }

    /// 写入大端 `i64`。
    pub fn push_i64_be(&mut self, value: i64) {
        self.buffer.extend_from_slice(&value.to_be_bytes());
    }

    /// 写入小端 `u16`。
    pub fn push_u16_le(&mut self, value: u16) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    /// 写入小端 `u32`。
    pub fn push_u32_le(&mut self, value: u32) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    /// 写入小端 `u64`。
    pub fn push_u64_le(&mut self, value: u64) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }
}

/// 从流读取 1 字节。
pub fn read_u8(reader: &mut impl Read) -> Result<u8> {
    let mut bytes = [0_u8; 1];
    reader.read_exact(&mut bytes)?;
    Ok(bytes[0])
}

/// 从流读取大端 `u16`。
pub fn read_u16_be(reader: &mut impl Read) -> Result<u16> {
    let mut bytes = [0_u8; 2];
    reader.read_exact(&mut bytes)?;
    Ok(u16::from_be_bytes(bytes))
}

/// 从流读取大端 `u32`。
pub fn read_u32_be(reader: &mut impl Read) -> Result<u32> {
    let mut bytes = [0_u8; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

/// 从流读取大端 `u64`。
pub fn read_u64_be(reader: &mut impl Read) -> Result<u64> {
    let mut bytes = [0_u8; 8];
    reader.read_exact(&mut bytes)?;
    Ok(u64::from_be_bytes(bytes))
}

/// 从流读取指定长度的字节。
pub fn read_exact_vec(reader: &mut impl Read, length: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0_u8; length];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// 从流丢弃指定字节数。
pub fn discard(reader: &mut impl Read, mut length: usize) -> Result<()> {
    let mut buffer = [0_u8; 4096];
    while length > 0 {
        let chunk = length.min(buffer.len());
        reader.read_exact(&mut buffer[..chunk])?;
        length -= chunk;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Reader, Writer};
    use crate::error::Error;

    #[test]
    fn reader_reports_truncation_offset() {
        let mut reader = Reader::new(&[1, 2]);
        assert_eq!(reader.u16_be().expect("大端 u16"), 0x0102);
        let error = reader.u8().expect_err("已到末尾");
        assert!(matches!(
            error,
            Error::Truncated {
                offset: 2,
                needed: 1,
                remaining: 0
            }
        ));
    }

    #[test]
    fn reader_handles_both_endiannesses() {
        let data = [0x12, 0x34, 0x78, 0x56, 0x01, 0x02, 0x03, 0x04];
        let mut reader = Reader::new(&data);
        assert_eq!(reader.u16_be().expect("大端"), 0x1234);
        assert_eq!(reader.u16_le().expect("小端"), 0x5678);
        assert_eq!(reader.u32_be().expect("大端 u32"), 0x0102_0304);
        assert!(reader.is_empty());
    }

    #[test]
    fn reader_sub_and_rest_are_bounded() {
        let data = [1, 2, 3, 4, 5];
        let mut reader = Reader::new(&data);
        let mut sub = reader.sub(3).expect("子读取器");
        assert_eq!(sub.u8().expect("首字节"), 1);
        assert_eq!(sub.rest(), [2, 3]);
        assert_eq!(reader.rest(), [4, 5]);
        assert!(reader.is_empty());
    }

    #[test]
    fn writer_encodes_both_endiannesses() {
        let mut writer = Writer::new();
        writer.push_u8(0xaa);
        writer.push_u16_be(0x1234);
        writer.push_u32_le(0x0102_0304);
        writer.push_i64_be(-2);
        assert_eq!(
            writer.as_slice(),
            [
                0xaa, 0x12, 0x34, 0x04, 0x03, 0x02, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
                0xfe
            ]
        );
        assert_eq!(writer.len(), 15);
        assert!(!writer.is_empty());
    }
}
