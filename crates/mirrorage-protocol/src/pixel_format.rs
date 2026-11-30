//! RFB 像素格式。

use std::fmt;

use mirrorage_core::Error;
use mirrorage_core::wire::Reader;

/// 像素格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormat {
    /// 每像素位数。
    pub bits_per_pixel: u8,
    /// 色彩深度。
    pub depth: u8,
    /// 大端字节序。
    pub big_endian: bool,
    /// 真彩色。
    pub true_colour: bool,
    /// 红色最大值。
    pub red_max: u16,
    /// 绿色最大值。
    pub green_max: u16,
    /// 蓝色最大值。
    pub blue_max: u16,
    /// 红色位移。
    pub red_shift: u8,
    /// 绿色位移。
    pub green_shift: u8,
    /// 蓝色位移。
    pub blue_shift: u8,
}

impl PixelFormat {
    /// 32 位 BGRA，红色在 16、绿色在 8、蓝色在 0。
    pub const STANDARD_BGRA: Self = Self {
        bits_per_pixel: 32,
        depth: 24,
        big_endian: false,
        true_colour: true,
        red_max: 255,
        green_max: 255,
        blue_max: 255,
        red_shift: 16,
        green_shift: 8,
        blue_shift: 0,
    };

    /// 解析 16 字节像素格式。
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = Reader::new(bytes);
        let format = Self {
            bits_per_pixel: reader.u8()?,
            depth: reader.u8()?,
            big_endian: reader.u8()? != 0,
            true_colour: reader.u8()? != 0,
            red_max: reader.u16_be()?,
            green_max: reader.u16_be()?,
            blue_max: reader.u16_be()?,
            red_shift: reader.u8()?,
            green_shift: reader.u8()?,
            blue_shift: reader.u8()?,
        };
        reader.skip(3)?;
        Ok(format)
    }

    /// 编码为 16 字节。
    pub fn encode(self) -> [u8; 16] {
        let mut data = [0_u8; 16];
        data[0] = self.bits_per_pixel;
        data[1] = self.depth;
        data[2] = u8::from(self.big_endian);
        data[3] = u8::from(self.true_colour);
        data[4..6].copy_from_slice(&self.red_max.to_be_bytes());
        data[6..8].copy_from_slice(&self.green_max.to_be_bytes());
        data[8..10].copy_from_slice(&self.blue_max.to_be_bytes());
        data[10] = self.red_shift;
        data[11] = self.green_shift;
        data[12] = self.blue_shift;
        data
    }
}

impl fmt::Display for PixelFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}bpp depth {} big-endian={} true-color={} max {}/{}/{} shift {}/{}/{}",
            self.bits_per_pixel,
            self.depth,
            self.big_endian,
            self.true_colour,
            self.red_max,
            self.green_max,
            self.blue_max,
            self.red_shift,
            self.green_shift,
            self.blue_shift
        )
    }
}

#[cfg(test)]
mod tests {
    use super::PixelFormat;

    #[test]
    fn standard_bgra_has_expected_wire_bytes() {
        assert_eq!(
            PixelFormat::STANDARD_BGRA.encode(),
            [32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]
        );
    }

    #[test]
    fn parses_round_trip() {
        let encoded = PixelFormat::STANDARD_BGRA.encode();
        assert_eq!(
            PixelFormat::parse(&encoded).expect("像素格式"),
            PixelFormat::STANDARD_BGRA
        );
    }
}
