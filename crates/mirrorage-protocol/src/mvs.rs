//! Apple MVS（编码 1011）解码基础：位读取与 Huffman 表。

#![allow(dead_code)] // 解码器分步移植：后续轮次接入 DCT 与部分更新

use crate::framebuffer::{Framebuffer, Rect};

/// MVS 位读取器。
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    position: usize,
    value: u64,
    count: u32,
    invalid: bool,
}

impl<'a> BitReader<'a> {
    /// 创建读取器。
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            value: 0,
            count: 0,
            invalid: false,
        }
    }

    /// 补充高位字节。
    fn refill(&mut self) {
        if self.position + 8 <= self.data.len() {
            let mut chunk = [0_u8; 8];
            chunk.copy_from_slice(&self.data[self.position..self.position + 8]);
            self.value |= u64::from_be_bytes(chunk) >> self.count;
            self.position += ((63 - self.count) >> 3) as usize;
            self.count |= 56;
            return;
        }
        while self.count <= 56 {
            let next = u64::from(*self.data.get(self.position).unwrap_or(&0));
            self.value |= next << (56 - self.count);
            self.position += 1;
            self.count += 8;
        }
    }

    /// 读取 `n` 位（≤32）。
    pub(crate) fn read(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        let result = (self.value >> (64 - n)) as u32;
        self.value <<= n;
        self.count = self.count.saturating_sub(n);
        result
    }

    /// 读取 1 位。
    pub(crate) fn read_bit(&mut self) -> bool {
        if self.count == 0 {
            self.refill();
        }
        let result = self.value >> 63 != 0;
        self.value <<= 1;
        self.count = self.count.saturating_sub(1);
        result
    }

    /// 预览 `n` 位（≤32）但不前进。
    pub(crate) fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        (self.value >> (64 - n)) as u32
    }

    /// 跳过 `n` 位。
    pub(crate) fn skip(&mut self, n: u32) {
        self.value <<= n;
        self.count = self.count.saturating_sub(n);
    }

    /// 当前值前缀 1 的个数。
    pub(crate) fn leading_ones(&mut self) -> u32 {
        (!self.value).leading_zeros()
    }

    /// 是否越界或遇到非法码。
    pub(crate) fn failed(&self) -> bool {
        self.invalid
            || (self.position * 8) as i64 - i64::from(self.count) > (self.data.len() * 8) as i64
    }
}

/// 亮度 AC 计数表（Go `mvs.huffman`）。
const LUMINANCE_AC_COUNTS: [u8; 17] = [
    0x00, 0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00, 0x01,
    0x7d,
];

/// 亮度 AC 值表（Go `mvs.huffman`）。
const LUMINANCE_AC_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

/// 查找表位宽。
const HUFFMAN_LOOKUP_BITS: u32 = 10;

/// 查找表：低 8 位符号、高 8 位码长。
fn huffman_lookup() -> &'static [u16; 1 << HUFFMAN_LOOKUP_BITS] {
    static LOOKUP: std::sync::OnceLock<[u16; 1 << HUFFMAN_LOOKUP_BITS]> =
        std::sync::OnceLock::new();
    LOOKUP.get_or_init(|| {
        let mut table = [0_u16; 1 << HUFFMAN_LOOKUP_BITS];
        for (prefix, slot) in table.iter_mut().enumerate() {
            if let Some((symbol, length)) = decode_huffman_code(
                (prefix as u32) << (16 - HUFFMAN_LOOKUP_BITS),
                HUFFMAN_LOOKUP_BITS,
            ) {
                *slot = u16::from(symbol) | ((length as u16) << 8);
            }
        }
        table
    })
}

/// 按长度表解码一个符号。
fn decode_huffman_code(window: u32, max_length: u32) -> Option<(u8, u32)> {
    let mut first_code = 0_u32;
    let mut value_index = 0_usize;
    for length in 1..=max_length {
        let code = window >> (16 - length);
        let count = u32::from(LUMINANCE_AC_COUNTS[length as usize]);
        if code >= first_code && code < first_code + count {
            return Some((
                LUMINANCE_AC_VALUES[value_index + (code - first_code) as usize],
                length,
            ));
        }
        value_index += count as usize;
        first_code = (first_code + count) << 1;
    }
    None
}

/// 读取一个 Huffman 符号；非法码标记读取器失败。
pub(crate) fn read_huffman_symbol(reader: &mut BitReader<'_>) -> u8 {
    let window = reader.peek(16);
    let entry = huffman_lookup()[(window >> (16 - HUFFMAN_LOOKUP_BITS)) as usize];
    if entry != 0 {
        reader.skip(u32::from(entry >> 8));
        return (entry & 0xff) as u8;
    }
    match decode_huffman_code(window, 16) {
        Some((symbol, length)) => {
            reader.skip(length);
            symbol
        }
        None => {
            reader.invalid = true;
            0
        }
    }
}

/// 默认亮度量化表。
pub(crate) const LUMINANCE_QUANTIZATION: [i32; 64] = [
    0x10, 0x0b, 0x0b, 0x0e, 0x18, 0x16, 0x18, 0x21, 0x0b, 0x0c, 0x0b, 0x0b, 0x1a, 0x12, 0x13, 0x17,
    0x0d, 0x0d, 0x0e, 0x18, 0x14, 0x15, 0x16, 0x1c, 0x0d, 0x11, 0x0e, 0x15, 0x17, 0x19, 0x22, 0x22,
    0x11, 0x16, 0x12, 0x19, 0x1f, 0x20, 0x22, 0x2c, 0x18, 0x14, 0x11, 0x1b, 0x23, 0x28, 0x2c, 0x36,
    0x1e, 0x23, 0x1c, 0x1e, 0x22, 0x2c, 0x36, 0x40, 0x23, 0x1e, 0x21, 0x26, 0x2d, 0x37, 0x41, 0x4b,
];

/// 默认色度量化表。
pub(crate) const CHROMINANCE_QUANTIZATION: [i32; 64] = [
    0x13, 0x13, 0x18, 0x2f, 0x4c, 0x63, 0x63, 0x63, 0x13, 0x15, 0x1a, 0x42, 0x63, 0x63, 0x63, 0x63,
    0x18, 0x1a, 0x38, 0x63, 0x63, 0x63, 0x63, 0x63, 0x2f, 0x42, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63,
    0x4c, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63,
    0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63,
];

/// 锯齿扫描顺序。
pub(crate) const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const FIX_0_298631336: i32 = 2446;
const FIX_0_390180644: i32 = 3196;
const FIX_0_541196100: i32 = 4433;
const FIX_0_765366865: i32 = 6270;
const FIX_0_899976223: i32 = 7373;
const FIX_1_175875602: i32 = 9633;
const FIX_1_501321110: i32 = 12299;
const FIX_1_847759065: i32 = 15137;
const FIX_1_961570560: i32 = 16069;
const FIX_2_053119869: i32 = 16819;
const FIX_2_562915447: i32 = 20995;
const FIX_3_072711026: i32 = 25172;

/// 把样本裁剪到 0..=255。
pub(crate) fn clamp_sample(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// 8×8 整数反 DCT（JPEG `jpeg_idct_islow`）。
pub(crate) fn inverse_dct(
    coefficients: &[i16; 64],
    quantization: &[i32; 64],
    output: &mut [u8; 64],
) {
    let mut workspace = [0_i32; 64];
    let mut uniform = true;
    for column in 0..8 {
        let input0 = i32::from(coefficients[column]) * quantization[column];
        if coefficients[8 + column]
            | coefficients[16 + column]
            | coefficients[24 + column]
            | coefficients[32 + column]
            | coefficients[40 + column]
            | coefficients[48 + column]
            | coefficients[56 + column]
            == 0
        {
            let value = input0 << 2;
            for row in 0..8 {
                workspace[row * 8 + column] = value;
            }
            continue;
        }
        let inputs = [
            input0,
            i32::from(coefficients[8 + column]) * quantization[8 + column],
            i32::from(coefficients[16 + column]) * quantization[16 + column],
            i32::from(coefficients[24 + column]) * quantization[24 + column],
            i32::from(coefficients[32 + column]) * quantization[32 + column],
            i32::from(coefficients[40 + column]) * quantization[40 + column],
            i32::from(coefficients[48 + column]) * quantization[48 + column],
            i32::from(coefficients[56 + column]) * quantization[56 + column],
        ];
        if inputs[1] | inputs[2] | inputs[3] | inputs[4] | inputs[5] | inputs[6] | inputs[7] == 0 {
            let value = input0 << 2;
            for row in 0..8 {
                workspace[row * 8 + column] = value;
            }
            continue;
        }
        uniform = false;
        let outputs = idct_pass(inputs);
        for row in 0..8 {
            workspace[row * 8 + column] = (outputs[row] + 1024) >> 11;
        }
    }
    let rows = if uniform { 8 } else { 64 };
    for row in (0..rows).step_by(8) {
        let line: [i32; 8] = workspace[row..row + 8]
            .try_into()
            .expect(mirrorage_core::locale::tr("IDCT 行", "IDCT row"));
        if line[1] | line[2] | line[3] | line[4] | line[5] | line[6] | line[7] == 0 {
            let value = clamp_sample(((line[0] + 16) >> 5) + 128);
            for index in 0..8 {
                output[row + index] = value;
            }
            continue;
        }
        let outputs = idct_pass(line);
        for index in 0..8 {
            output[row + index] = clamp_sample(((outputs[index] + 131_072) >> 18) + 128);
        }
    }
    if uniform {
        let first: [u8; 8] = output[0..8]
            .try_into()
            .expect(mirrorage_core::locale::tr("IDCT 首行", "IDCT first row"));
        for row in (8..64).step_by(8) {
            output[row..row + 8].copy_from_slice(&first);
        }
    }
}

/// 一维 8 点反 DCT。
fn idct_pass(input: [i32; 8]) -> [i32; 8] {
    let [
        input0,
        input1,
        input2,
        input3,
        input4,
        input5,
        input6,
        input7,
    ] = input;
    let even = (input2 + input6) * FIX_0_541196100;
    let even2 = even - input6 * FIX_1_847759065;
    let even3 = even + input2 * FIX_0_765366865;
    let even0 = (input0 + input4) << 13;
    let even1 = (input0 - input4) << 13;
    let sum10 = even0 + even3;
    let sum13 = even0 - even3;
    let sum11 = even1 + even2;
    let sum12 = even1 - even2;

    let mut odd0 = input7;
    let mut odd1 = input5;
    let mut odd2 = input3;
    let mut odd3 = input1;
    let z1 = odd0 + odd3;
    let z2 = odd1 + odd2;
    let mut z3 = odd0 + odd2;
    let mut z4 = odd1 + odd3;
    let z5 = (z3 + z4) * FIX_1_175875602;
    odd0 *= FIX_0_298631336;
    odd1 *= FIX_2_053119869;
    odd2 *= FIX_3_072711026;
    odd3 *= FIX_1_501321110;
    let neg_z1 = -z1 * FIX_0_899976223;
    let neg_z2 = -z2 * FIX_2_562915447;
    z3 = z3 * -FIX_1_961570560 + z5;
    z4 = z4 * -FIX_0_390180644 + z5;
    odd0 += neg_z1 + z3;
    odd1 += neg_z2 + z4;
    odd2 += neg_z2 + z3;
    odd3 += neg_z1 + z4;

    [
        sum10 + odd3,
        sum11 + odd2,
        sum12 + odd1,
        sum13 + odd0,
        sum13 - odd0,
        sum12 - odd1,
        sum11 - odd2,
        sum10 - odd3,
    ]
}

/// 由 Cr 求红色增量。
const fn red_from_cr() -> [i32; 256] {
    let mut table = [0_i32; 256];
    let mut index = 0;
    while index < 256 {
        let chroma = index as i32 - 128;
        table[index] = (91881 * chroma + 32768) >> 16;
        index += 1;
    }
    table
}

/// 由 Cb 求蓝色增量。
const fn blue_from_cb() -> [i32; 256] {
    let mut table = [0_i32; 256];
    let mut index = 0;
    while index < 256 {
        let chroma = index as i32 - 128;
        table[index] = (116130 * chroma + 32768) >> 16;
        index += 1;
    }
    table
}

/// 由 Cb 求绿色分量。
const fn green_from_cb() -> [i32; 256] {
    let mut table = [0_i32; 256];
    let mut index = 0;
    while index < 256 {
        let chroma = index as i32 - 128;
        table[index] = -22554 * chroma;
        index += 1;
    }
    table
}

/// 由 Cr 求绿色分量。
const fn green_from_cr() -> [i32; 256] {
    let mut table = [0_i32; 256];
    let mut index = 0;
    while index < 256 {
        let chroma = index as i32 - 128;
        table[index] = -46802 * chroma + 32768;
        index += 1;
    }
    table
}

const RED_FROM_CR: [i32; 256] = red_from_cr();
const BLUE_FROM_CB: [i32; 256] = blue_from_cb();
const GREEN_FROM_CB: [i32; 256] = green_from_cb();
const GREEN_FROM_CR: [i32; 256] = green_from_cr();

/// YCbCr 转 BGRA。
pub(crate) fn pixel_from_ycbcr(luma: u8, cb: u8, cr: u8) -> u32 {
    let y = i32::from(luma);
    let red = u32::from(clamp_sample(y + RED_FROM_CR[usize::from(cr)]));
    let green = u32::from(clamp_sample(
        y + ((GREEN_FROM_CB[usize::from(cb)] + GREEN_FROM_CR[usize::from(cr)]) >> 16),
    ));
    let blue = u32::from(clamp_sample(y + BLUE_FROM_CB[usize::from(cb)]));
    blue | green << 8 | red << 16 | 0xff00_0000
}

/// RGB 转 BGRA。
pub(crate) fn pixel_from_rgb(red: u8, green: u8, blue: u8) -> u32 {
    u32::from(blue) | u32::from(green) << 8 | u32::from(red) << 16 | 0xff00_0000
}

/// 由直流系数与量化步长生成样本。
pub(crate) fn dc_sample(coefficient: i16, quantization: i32) -> u8 {
    clamp_sample(((i32::from(coefficient) * quantization + 4) >> 3) + 128)
}

/// 8×8 像素块；每行 8 个 BGRA 像素。
pub(crate) type TilePixels = [[u8; 32]; 8];

/// 用同一颜色填满块。
fn fill_pixels(pixels: &mut TilePixels, color: u32) {
    let bytes = color.to_le_bytes();
    for row in pixels.iter_mut() {
        for column in (0..32).step_by(4) {
            row[column..column + 4].copy_from_slice(&bytes);
        }
    }
}

/// 填满样本块。
fn fill_samples(output: &mut [u8; 64], value: u8) {
    output.fill(value);
}

/// 渲染亮度块。
fn render_luma(
    luma: &[i16; 64],
    luma_ac: bool,
    cb: u8,
    cr: u8,
    luminance_quantization: &[i32; 64],
    pixels: &mut TilePixels,
) {
    if !luma_ac {
        fill_pixels(
            pixels,
            pixel_from_ycbcr(dc_sample(luma[0], luminance_quantization[0]), cb, cr),
        );
        return;
    }
    let mut luma_y = [0_u8; 64];
    inverse_dct(luma, luminance_quantization, &mut luma_y);
    let red = RED_FROM_CR[usize::from(cr)];
    let green = (GREEN_FROM_CB[usize::from(cb)] + GREEN_FROM_CR[usize::from(cr)]) >> 16;
    let blue = BLUE_FROM_CB[usize::from(cb)];
    for (row, line) in pixels.iter_mut().enumerate() {
        for column in 0..8 {
            let y = i32::from(luma_y[row * 8 + column]);
            let color = u32::from(clamp_sample(y + blue))
                | u32::from(clamp_sample(y + green)) << 8
                | u32::from(clamp_sample(y + red)) << 16
                | 0xff00_0000;
            line[column * 4..column * 4 + 4].copy_from_slice(&color.to_le_bytes());
        }
    }
}

/// 渲染 DCT 系数到 BGRA 块。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_dct(
    luma: &[i16; 64],
    luma_ac: bool,
    cb: &[i16; 64],
    cb_ac: bool,
    cr: &[i16; 64],
    cr_ac: bool,
    luminance_quantization: &[i32; 64],
    chrominance_quantization: &[i32; 64],
    pixels: &mut TilePixels,
) {
    if !cb_ac && !cr_ac {
        let quantization = chrominance_quantization[0];
        render_luma(
            luma,
            luma_ac,
            dc_sample(cb[0], quantization),
            dc_sample(cr[0], quantization),
            luminance_quantization,
            pixels,
        );
        return;
    }
    let mut luma_y = [0_u8; 64];
    let mut cb_y = [0_u8; 64];
    let mut cr_y = [0_u8; 64];
    if luma_ac {
        inverse_dct(luma, luminance_quantization, &mut luma_y);
    } else {
        fill_samples(&mut luma_y, dc_sample(luma[0], luminance_quantization[0]));
    }
    if cb_ac {
        inverse_dct(cb, chrominance_quantization, &mut cb_y);
    } else {
        fill_samples(&mut cb_y, dc_sample(cb[0], chrominance_quantization[0]));
    }
    if cr_ac {
        inverse_dct(cr, chrominance_quantization, &mut cr_y);
    } else {
        fill_samples(&mut cr_y, dc_sample(cr[0], chrominance_quantization[0]));
    }
    for (row, line) in pixels.iter_mut().enumerate() {
        for column in 0..8 {
            let color = pixel_from_ycbcr(
                luma_y[row * 8 + column],
                cb_y[row * 8 + column],
                cr_y[row * 8 + column],
            );
            line[column * 4..column * 4 + 4].copy_from_slice(&color.to_le_bytes());
        }
    }
}

/// 按旧值符号加幅值。
pub(crate) fn signed_delta(old: i8, magnitude: u32) -> i8 {
    if old < 0 {
        old.wrapping_sub(magnitude as i8)
    } else {
        old.wrapping_add(magnitude as i8)
    }
}

/// 一步 DC 变化。
pub(crate) fn one_step_dc(reader: &mut BitReader<'_>, old: i8) -> i8 {
    let changes = reader.read_bit();
    match (old, changes) {
        (0, false) => 0,
        (0, true) => {
            if reader.read_bit() {
                -1
            } else {
                1
            }
        }
        (old, false) => old,
        (old, true) if old < 0 => old - 1,
        (old, _) => old + 1,
    }
}

/// 读取 DC 差分（Rice 码）。
pub(crate) fn read_dc_rice(reader: &mut BitReader<'_>) -> i16 {
    if reader.count < 44 {
        reader.refill();
    }
    let prefix = reader.leading_ones();
    let suffixes = reader.value << (prefix + 1);
    let (magnitude, sign, skip) = match prefix {
        0 => {
            if suffixes >> 63 == 0 {
                reader.skip(2);
                return 0;
            }
            (1_u32, ((suffixes >> 62) & 1) as u32, 3_u32)
        }
        1 => {
            let suffix = (suffixes >> 62) as u32;
            (2 + (suffix >> 1), suffix & 1, 4)
        }
        2 => {
            let suffix = (suffixes >> 61) as u32;
            (4 + (suffix >> 1), suffix & 1, 6)
        }
        prefix if prefix < 40 => {
            let suffix = (suffixes >> 60) as u32;
            (prefix * 8 - 16 + (suffix >> 1), suffix & 1, prefix + 5)
        }
        _ => {
            reader.invalid = true;
            return 0;
        }
    };
    reader.skip(skip);
    if sign != 0 {
        -(magnitude as i16)
    } else {
        magnitude as i16
    }
}

/// 读取 AC Rice 系数；返回是否出现非零系数。
pub(crate) fn read_ac_rice(
    reader: &mut BitReader<'_>,
    coefficients: &mut [i16; 64],
    limit: u8,
) -> bool {
    let (shift_below_limit, shift_from_limit) = if limit > 14 { (1_u32, 3_u32) } else { (3, 4) };
    let mut present = false;
    let mut scan = 1_usize;
    while scan < 64 {
        let shift = if scan < usize::from(limit) {
            shift_below_limit
        } else {
            shift_from_limit
        };
        if reader.count < 40 {
            reader.refill();
        }
        let window = reader.value;
        if window >> 63 != 0 {
            let prefix = (!(window << 1)).leading_zeros();
            let suffixes = window << (prefix + 2);
            let (magnitude, sign, skip) = if scan < 6 && prefix < 4 {
                let suffix = (suffixes >> 61) as u32;
                (prefix * 4 + 2 + (suffix >> 1), suffix & 1, prefix + 5)
            } else if scan < 6 && prefix <= 33 {
                let suffix = (suffixes >> 60) as u32;
                (prefix * 8 - 14 + (suffix >> 1), suffix & 1, prefix + 6)
            } else if scan < 6 {
                reader.invalid = true;
                return present;
            } else if prefix == 0 {
                let suffix = (suffixes >> 62) as u32;
                (2 + (suffix >> 1), suffix & 1, 4)
            } else if prefix == 1 {
                let suffix = (suffixes >> 61) as u32;
                (4 + (suffix >> 1), suffix & 1, 6)
            } else if prefix <= 19 {
                let suffix = (suffixes >> 60) as u32;
                (prefix * 8 - 8 + (suffix >> 1), suffix & 1, prefix + 6)
            } else {
                reader.invalid = true;
                return present;
            };
            reader.skip(skip);
            let mut value = (magnitude << shift) as i16;
            if sign != 0 {
                value = -value;
            }
            coefficients[ZIGZAG[scan]] = value;
            present = true;
            scan += 1;
            continue;
        }
        match (window >> 61) & 3 {
            0 => {
                reader.skip(3);
                scan += 1;
            }
            2 => {
                reader.skip(3);
                coefficients[ZIGZAG[scan]] = 1_i16 << shift;
                present = true;
                scan += 1;
            }
            3 => {
                reader.skip(3);
                coefficients[ZIGZAG[scan]] = -(1_i16 << shift);
                present = true;
                scan += 1;
            }
            _ => {
                if (window >> 60) & 1 == 0 {
                    reader.skip(4);
                    return present;
                }
                let first = ((window >> 58) & 3) as usize;
                reader.skip(6);
                let mut run = first + 3;
                if first == 3 {
                    loop {
                        let extension = reader.read(3);
                        run += extension as usize;
                        if extension != 7 {
                            break;
                        }
                    }
                }
                scan += run;
                if scan > 64 {
                    reader.invalid = true;
                    return present;
                }
            }
        }
    }
    present
}

/// 读取 Huffman AC 系数；返回是否出现与是否无损。
pub(crate) fn read_huffman_ac(
    reader: &mut BitReader<'_>,
    coefficients: &mut [i16; 64],
    limit: usize,
    cached: usize,
) -> (bool, bool) {
    let mut present = false;
    let mut lossless = true;
    let mut scan = 1_usize;
    while scan <= limit {
        let symbol = read_huffman_symbol(reader);
        let run = usize::from(symbol >> 4);
        let size = u32::from(symbol & 0x0f);
        if size == 0 {
            if run != 15 {
                break;
            }
            scan += 16;
            continue;
        }
        scan += run;
        if scan >= 80 {
            reader.invalid = true;
            break;
        }
        let mut encoded = reader.read(size) as i32;
        if encoded < 1 << (size - 1) {
            encoded += 1 - (1 << size);
        }
        coefficients[ZIGZAG[scan.min(63)]] = encoded as i16;
        present = true;
        if scan >= cached || !(-128..=127).contains(&encoded) {
            lossless = false;
        }
        scan += 1;
    }
    (present, lossless)
}

/// 更新类型：完整帧。
const UPDATE_FULL: u8 = 1;
/// 更新类型：量化表。
const UPDATE_QUANTIZATION: u8 = 2;
/// 量化表更新长度。
const QUANTIZATION_UPDATE_LENGTH: usize = 129;
/// 缓存最大索引。
const CACHE_LAST_INDEX: u16 = 64999;
/// 缓存分块位数。
const CACHE_CHUNK_BITS: usize = 10;

/// MVS 解码错误。
#[derive(Debug, thiserror::Error)]
pub(crate) enum MvsError {
    /// 空更新。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("MVS 更新为空", "Empty MVS update"))]
    Empty,
    /// 未知更新类型。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("未知 MVS 更新类型 ", "Unknown MVS update type "))]
    UnknownUpdate(u8),
    /// 矩形越界。
    #[error("{_mrg_l0}{0}x{1}{_mrg_l2}{2},{3}{_mrg_l4}", _mrg_l0 = mirrorage_core::locale::tr("MVS 矩形 ", "MVS rectangle "), _mrg_l2 = mirrorage_core::locale::tr(" 在 ", " at "), _mrg_l4 = mirrorage_core::locale::tr(" 越界", " is out of bounds"))]
    Rectangle(usize, usize, usize, usize),
    /// 量化表长度错误。
    #[error("{_mrg_l0}{0}{_mrg_l1}{QUANTIZATION_UPDATE_LENGTH}", _mrg_l0 = mirrorage_core::locale::tr("MVS 量化表 ", "MVS quantization table "), _mrg_l1 = mirrorage_core::locale::tr(" 字节，期望 ", " bytes, expected "))]
    QuantizationLength(usize),
    /// 完整更新过短。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("MVS 完整更新长度不足", "MVS full update too short"))]
    ShortFull,
    /// 完整更新标记错误。
    #[error("{_mrg_l0}{0:06x}{_mrg_l1}", _mrg_l0 = mirrorage_core::locale::tr("MVS 完整更新标记 0x", "MVS full update marker 0x"), _mrg_l1 = mirrorage_core::locale::tr("，期望 0x6d7673", ", expected 0x6d7673"))]
    BadMarker(u32),
    /// 完整更新数据无效。
    #[error("{_mrg_l0}{0}{_mrg_l1}", _mrg_l0 = mirrorage_core::locale::tr("MVS 完整更新在 tile 行 ", "MVS full update invalid at tile row "), _mrg_l1 = mirrorage_core::locale::tr(" 无效", ""))]
    InvalidFull(usize),
    /// 部分更新错误。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("MVS 部分更新错误: ", "MVS partial update error: "))]
    Partial(String),
}

/// tile 状态。
#[derive(Clone, Copy)]
struct TileState {
    generation: u32,
    copy_source: Option<usize>,
}

/// tile 基线。
#[derive(Clone, Copy)]
struct TileBaseline {
    luma_count: u8,
    cb_dc: i8,
    cr_dc: i8,
    luma: [i8; 64],
}

impl Default for TileBaseline {
    fn default() -> Self {
        Self {
            luma_count: 0,
            cb_dc: 0,
            cr_dc: 0,
            luma: [0; 64],
        }
    }
}

/// 缓存条目。
#[derive(Clone)]
struct CacheEntry {
    luma: [i8; 64],
    cb: [i8; 20],
    cr: [i8; 15],
    rendered: u32,
    pixels: TilePixels,
}

impl Default for CacheEntry {
    fn default() -> Self {
        Self {
            luma: [0; 64],
            cb: [0; 20],
            cr: [0; 15],
            rendered: 0,
            pixels: [[0; 32]; 8],
        }
    }
}

/// MVS 解码器状态。
pub(crate) struct Decoder {
    width: usize,
    height: usize,
    tiles_wide: usize,
    tiles: Vec<TileState>,
    baselines: Vec<TileBaseline>,
    generation: u32,
    luminance_quantization: [i32; 64],
    chrominance_quantization: [i32; 64],
    quantization_generation: u32,
    cache: Vec<Vec<CacheEntry>>,
    cache_length: usize,
    cache_write_index: u16,
    last_cache_reference: u16,
    full_updates: u64,
    partial_updates: u64,
}

impl Decoder {
    /// 创建解码器。
    pub(crate) fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            tiles_wide: 0,
            tiles: Vec::new(),
            baselines: Vec::new(),
            generation: 0,
            luminance_quantization: LUMINANCE_QUANTIZATION,
            chrominance_quantization: CHROMINANCE_QUANTIZATION,
            quantization_generation: 1,
            cache: Vec::new(),
            cache_length: 0,
            cache_write_index: 0,
            last_cache_reference: 0,
            full_updates: 0,
            partial_updates: 0,
        }
    }

    /// 按帧尺寸重置 tile 状态。
    fn reset(&mut self, width: usize, height: usize) {
        if width == self.width && height == self.height && !self.tiles.is_empty() {
            return;
        }
        self.width = width;
        self.height = height;
        self.tiles_wide = width.div_ceil(8);
        let count = self.tiles_wide * height.div_ceil(8);
        self.tiles = vec![
            TileState {
                generation: 0,
                copy_source: None,
            };
            count
        ];
        self.baselines = vec![TileBaseline::default(); count];
        self.generation = 0;
    }

    /// 应用量化表更新。
    fn apply_quantization(&mut self, update: &[u8]) -> Result<(), MvsError> {
        if update.len() != QUANTIZATION_UPDATE_LENGTH {
            return Err(MvsError::QuantizationLength(update.len()));
        }
        for index in 0..64 {
            self.luminance_quantization[index] = i32::from(update[1 + index]);
            self.chrominance_quantization[index] = i32::from(update[65 + index]);
        }
        self.quantization_generation += 1;
        Ok(())
    }

    /// 读取缓存条目并按需重新渲染。
    fn cached_entry(&mut self, index: u16) -> Option<&mut CacheEntry> {
        if index == 0 || usize::from(index) >= self.cache_length {
            return None;
        }
        self.last_cache_reference = index;
        let chunk = usize::from(index) >> CACHE_CHUNK_BITS;
        let slot = usize::from(index) & ((1 << CACHE_CHUNK_BITS) - 1);
        let luminance = self.luminance_quantization;
        let chrominance = self.chrominance_quantization;
        let entry = &mut self.cache[chunk][slot];
        if entry.rendered != self.quantization_generation {
            render_cache_entry(entry, &luminance, &chrominance);
            entry.rendered = self.quantization_generation;
        }
        Some(entry)
    }

    /// 插入缓存条目。
    fn insert_cache(
        &mut self,
        lossless: bool,
        luma_scan: &[i8; 64],
        cb: &[i16; 64],
        cr: &[i16; 64],
        pixels: &TilePixels,
    ) {
        let index = if self.cache_write_index == CACHE_LAST_INDEX {
            1
        } else {
            self.cache_write_index + 1
        };
        self.cache_write_index = index;
        let chunk = usize::from(index) >> CACHE_CHUNK_BITS;
        if chunk == self.cache.len() {
            self.cache
                .push(vec![CacheEntry::default(); 1 << CACHE_CHUNK_BITS]);
        }
        self.cache_length = self.cache_length.max(usize::from(index) + 1);
        let entry = &mut self.cache[chunk][usize::from(index) & ((1 << CACHE_CHUNK_BITS) - 1)];
        entry.luma = *luma_scan;
        for scan in 0..entry.cb.len() {
            entry.cb[scan] = cb[ZIGZAG[scan]] as i8;
        }
        for scan in 0..entry.cr.len() {
            entry.cr[scan] = cr[ZIGZAG[scan]] as i8;
        }
        if lossless {
            entry.pixels = *pixels;
            entry.rendered = self.quantization_generation;
        } else {
            entry.rendered = 0;
        }
    }

    /// 解码一条 MVS 更新到帧缓冲。
    pub(crate) fn decode(
        &mut self,
        update: &[u8],
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        target: &mut Framebuffer,
    ) -> Result<(), MvsError> {
        let Some(kind) = update.first().copied() else {
            return Err(MvsError::Empty);
        };
        if kind == UPDATE_QUANTIZATION {
            return self.apply_quantization(update);
        }
        if kind != UPDATE_FULL && kind != 0 {
            return Err(MvsError::UnknownUpdate(kind));
        }
        if width == 0 || height == 0 {
            return Err(MvsError::Rectangle(width, height, x, y));
        }
        if x + width > target.width() as usize || y + height > target.height() as usize {
            return Err(MvsError::Rectangle(width, height, x, y));
        }
        let (target_width, target_height) = (target.width() as usize, target.height() as usize);
        self.reset(target_width, target_height);
        if kind == 0 {
            self.partial_updates += 1;
            return self.decode_partial(update, x, y, width, height, target);
        }
        self.full_updates += 1;
        self.decode_full(update, x, y, width, height, target)
    }

    /// 解码部分更新。
    fn decode_partial(
        &mut self,
        update: &[u8],
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        target: &mut Framebuffer,
    ) -> Result<(), MvsError> {
        if update.len() < 6 {
            return Err(MvsError::Partial(
                mirrorage_core::locale::tr("头部不足 6 字节", "Header shorter than 6 bytes").into(),
            ));
        }
        let secondary_offset =
            (usize::from(update[3]) << 16) | (usize::from(update[4]) << 8) | usize::from(update[5]);
        if secondary_offset < 6 || secondary_offset > update.len() {
            return Err(MvsError::Partial(mirrorage_core::loc!(
                format,
                "辅助流偏移 {secondary_offset} 非法",
                "Invalid secondary stream offset {secondary_offset}"
            )));
        }
        let mut primary = BitReader::new(&update[6..secondary_offset]);
        let mut secondary = BitReader::new(&update[secondary_offset..]);
        let luminance_limit = update[1];
        let chrominance_limit = update[2];
        primary.read(1);
        let tiles_wide = width.div_ceil(8);
        let total = tiles_wide * height.div_ceil(8);
        let color_white = pixel_from_rgb(255, 255, 255);
        let color_black = pixel_from_rgb(0, 0, 0);
        let mut first_color = color_white;
        let mut second_color = pixel_from_rgb(0xb5, 0xd5, 0xfe);
        let mut solid_color = color_black;
        let mut previous = RiceBlock::default();
        let mut has_previous = false;
        self.generation += 1;
        let generation = self.generation;
        let mut tile_index = 0_usize;
        let mut column = 0_usize;
        let mut row = 0_usize;
        while tile_index < total {
            let tile_type = primary.read(3);
            let run = read_repeat_count(&mut primary);
            if run > total - tile_index {
                return Err(MvsError::Partial(mirrorage_core::loc!(
                    format,
                    "tile 游程 {run} 在 {tile_index} 越界 {total}",
                    "Tile run {run} at {tile_index} exceeds {total}"
                )));
            }
            let end = tile_index + run;
            while tile_index < end {
                let local_x = column * 8;
                let local_y = row * 8;
                let tile_width = 8.min(width - local_x);
                let tile_height = 8.min(height - local_y);
                let pixel_x = x + local_x;
                let pixel_y = y + local_y;
                let global_tile = (pixel_y / 8) * self.tiles_wide + pixel_x / 8;
                {
                    let state = &mut self.tiles[global_tile];
                    state.generation = generation;
                    state.copy_source = None;
                }
                column += 1;
                if column == tiles_wide {
                    column = 0;
                    row += 1;
                }
                match tile_type {
                    TILE_WHITE => {
                        fill_tile(
                            target,
                            pixel_x,
                            pixel_y,
                            tile_width,
                            tile_height,
                            color_white,
                        );
                    }
                    TILE_COPY_LEFT | TILE_COPY_ABOVE => {
                        let source = if tile_type == TILE_COPY_ABOVE {
                            global_tile.checked_sub(self.tiles_wide)
                        } else {
                            global_tile.checked_sub(1)
                        };
                        let Some(source) = source else {
                            tile_index += 1;
                            continue;
                        };
                        self.tiles[global_tile].copy_source = Some(source);
                        target.copy_rect(
                            pixel_x as u32,
                            pixel_y as u32,
                            (source % self.tiles_wide * 8) as u32,
                            (source / self.tiles_wide * 8) as u32,
                            tile_width as u32,
                            tile_height as u32,
                        );
                    }
                    TILE_BILEVEL => {
                        let mut pixels = [[0_u8; 32]; 8];
                        decode_bilevel(
                            &mut secondary,
                            color_white,
                            color_black,
                            color_white,
                            &mut pixels,
                        );
                        blit_tile(target, pixel_x, pixel_y, tile_width, tile_height, &pixels);
                    }
                    TILE_COLORS => {
                        if secondary.read_bit() {
                            if !secondary.read_bit() {
                                first_color = read_color(&mut secondary);
                                second_color = read_color(&mut secondary);
                            }
                            let mut pixels = [[0_u8; 32]; 8];
                            decode_bilevel(
                                &mut secondary,
                                first_color,
                                second_color,
                                first_color,
                                &mut pixels,
                            );
                            blit_tile(target, pixel_x, pixel_y, tile_width, tile_height, &pixels);
                        } else {
                            if !secondary.read_bit() {
                                solid_color = read_color(&mut secondary);
                            }
                            fill_tile(
                                target,
                                pixel_x,
                                pixel_y,
                                tile_width,
                                tile_height,
                                solid_color,
                            );
                        }
                    }
                    TILE_RICE => {
                        if secondary.read_bit() {
                            if !has_previous {
                                return Err(MvsError::Partial(mirrorage_core::loc!(
                                    format,
                                    "Rice tile {tile_index} 无上一块",
                                    "Rice tile {tile_index} has no previous block"
                                )));
                            }
                        } else {
                            decode_rice(
                                &mut secondary,
                                &mut previous,
                                has_previous,
                                luminance_limit,
                                chrominance_limit,
                            );
                            has_previous = true;
                            let quantization = self.chrominance_quantization[0];
                            render_luma(
                                &previous.coefficients,
                                previous.luma_ac,
                                dc_sample(previous.cb_dc, quantization),
                                dc_sample(previous.cr_dc, quantization),
                                &self.luminance_quantization,
                                &mut previous.pixels,
                            );
                        }
                        self.baselines[global_tile] = previous.baseline;
                        blit_tile(
                            target,
                            pixel_x,
                            pixel_y,
                            tile_width,
                            tile_height,
                            &previous.pixels,
                        );
                    }
                    _ => {
                        let index = if tile_type == TILE_CACHE_INDEX {
                            secondary.read(16) as u16
                        } else if self.last_cache_reference == CACHE_LAST_INDEX {
                            1
                        } else {
                            self.last_cache_reference + 1
                        };
                        if let Some(entry) = self.cached_entry(index) {
                            blit_tile(
                                target,
                                pixel_x,
                                pixel_y,
                                tile_width,
                                tile_height,
                                &entry.pixels,
                            );
                        }
                    }
                }
                tile_index += 1;
            }
            if primary.failed() || secondary.failed() {
                return Err(MvsError::Partial(mirrorage_core::loc!(
                    format,
                    "部分更新在 {tile_index}/{total} tile 后无效",
                    "Partial update invalid after tile {tile_index}/{total}"
                )));
            }
        }
        let primary_marker = primary.read(8);
        let secondary_marker = secondary.read(8);
        if primary_marker != 0x6d
            || secondary_marker != 0x6d
            || primary.failed()
            || secondary.failed()
        {
            return Err(MvsError::Partial(mirrorage_core::loc!(
                format,
                "标记 0x{primary_marker:02x}/0x{secondary_marker:02x}，期望 0x6d",
                "Marker 0x{primary_marker:02x}/0x{secondary_marker:02x}, expected 0x6d"
            )));
        }
        Ok(())
    }

    /// 解码完整帧更新。
    fn decode_full(
        &mut self,
        update: &[u8],
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        target: &mut Framebuffer,
    ) -> Result<(), MvsError> {
        if update.len() < 3 {
            return Err(MvsError::ShortFull);
        }
        let mut reader = BitReader::new(&update[3..]);
        let luminance_limit = usize::from(update[1].min(64));
        let chrominance_limit = usize::from(update[2].min(64));
        let mut local_y = 0_usize;
        while local_y < height {
            let tile_height = 8.min(height - local_y);
            let pixel_y = y + local_y;
            let row_tile = (pixel_y / 8) * self.tiles_wide;
            let mut local_x = 0_usize;
            while local_x < width {
                let tile_width = 8.min(width - local_x);
                let pixel_x = x + local_x;
                let global_tile = row_tile + pixel_x / 8;
                match reader.read(2) {
                    0 => {}
                    1 => {
                        let baseline = self.baselines[global_tile];
                        let refinement = decode_refinement(
                            &mut reader,
                            &baseline,
                            luminance_limit,
                            chrominance_limit,
                        );
                        let mut pixels = [[0_u8; 32]; 8];
                        render_dct(
                            &refinement.luma,
                            refinement.luma_ac,
                            &refinement.cb,
                            refinement.cb_ac,
                            &refinement.cr,
                            refinement.cr_ac,
                            &self.luminance_quantization,
                            &self.chrominance_quantization,
                            &mut pixels,
                        );
                        blit_tile(target, pixel_x, pixel_y, tile_width, tile_height, &pixels);
                        self.insert_cache(
                            refinement.lossless,
                            &refinement.luma_scan,
                            &refinement.cb,
                            &refinement.cr,
                            &pixels,
                        );
                    }
                    2 => {
                        let state = self.tiles[global_tile];
                        let Some(source) = state.copy_source else {
                            local_x += 8;
                            continue;
                        };
                        if self.tiles[source].generation != state.generation {
                            local_x += 8;
                            continue;
                        }
                        let source_x = source % self.tiles_wide * 8;
                        let source_y = source / self.tiles_wide * 8;
                        target.copy_rect(
                            pixel_x as u32,
                            pixel_y as u32,
                            source_x as u32,
                            source_y as u32,
                            tile_width as u32,
                            tile_height as u32,
                        );
                    }
                    _ => {
                        let index = if reader.read_bit() {
                            if self.last_cache_reference == CACHE_LAST_INDEX {
                                1
                            } else {
                                self.last_cache_reference + 1
                            }
                        } else {
                            reader.read(16) as u16
                        };
                        if let Some(entry) = self.cached_entry(index) {
                            blit_tile(
                                target,
                                pixel_x,
                                pixel_y,
                                tile_width,
                                tile_height,
                                &entry.pixels,
                            );
                        }
                    }
                }
                local_x += 8;
            }
            if reader.failed() {
                return Err(MvsError::InvalidFull(local_y / 8));
            }
            local_y += 8;
        }
        let marker = reader.read(24);
        if marker != 0x6d_7673 || reader.failed() {
            return Err(MvsError::BadMarker(marker));
        }
        Ok(())
    }
}

const TILE_WHITE: u32 = 0;
const TILE_COPY_LEFT: u32 = 1;
const TILE_COPY_ABOVE: u32 = 2;
const TILE_BILEVEL: u32 = 3;
const TILE_COLORS: u32 = 4;
const TILE_RICE: u32 = 5;
const TILE_CACHE_INDEX: u32 = 6;

/// 部分更新的 Rice 块状态。
#[derive(Clone, Copy)]
struct RiceBlock {
    coefficients: [i16; 64],
    luma_ac: bool,
    cb_dc: i16,
    cr_dc: i16,
    baseline: TileBaseline,
    pixels: TilePixels,
}

impl Default for RiceBlock {
    fn default() -> Self {
        Self {
            coefficients: [0; 64],
            luma_ac: false,
            cb_dc: 0,
            cr_dc: 0,
            baseline: TileBaseline::default(),
            pixels: [[0; 32]; 8],
        }
    }
}

/// 读取重复次数。
fn read_repeat_count(reader: &mut BitReader<'_>) -> usize {
    if !reader.read_bit() {
        return 1;
    }
    let short = reader.read(4);
    if short != 15 {
        return short as usize + 2;
    }
    let mut value = 0_u32;
    let mut shift = 0_u32;
    while shift < 21 {
        let group = reader.read(8);
        value |= (group & 0x7f) << shift;
        if group & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    value as usize + 17
}

/// 读取 20 位颜色。
fn read_color(reader: &mut BitReader<'_>) -> u32 {
    let fields = reader.read(20);
    pixel_from_ycbcr(
        (fields >> 12) as u8,
        (((fields >> 6) & 0x3f) as u8) << 2,
        ((fields & 0x3f) as u8) << 2,
    )
}

/// 解码双色 tile。
fn decode_bilevel(
    reader: &mut BitReader<'_>,
    uniform: u32,
    zero: u32,
    one: u32,
    pixels: &mut TilePixels,
) {
    let uniform_rows = reader.read(8);
    for (row, line) in pixels.iter_mut().enumerate() {
        if uniform_rows & (0x80 >> row) != 0 {
            let bytes = uniform.to_le_bytes();
            for column in (0..32).step_by(4) {
                line[column..column + 4].copy_from_slice(&bytes);
            }
            continue;
        }
        let mask = reader.read(8);
        for column in 0..8 {
            let color = if mask & (0x80 >> column) != 0 {
                one
            } else {
                zero
            };
            line[column * 4..column * 4 + 4].copy_from_slice(&color.to_le_bytes());
        }
    }
}

/// 解码 Rice tile。
fn decode_rice(
    reader: &mut BitReader<'_>,
    previous: &mut RiceBlock,
    has_previous: bool,
    luminance_limit: u8,
    chrominance_limit: u8,
) {
    let predictor_mode = reader.read(2);
    let (mut previous_luma, mut previous_cb, mut previous_cr) = (0_i16, 0_i16, 0_i16);
    if has_previous {
        previous_luma = previous.coefficients[0];
        previous_cb = previous.cb_dc;
        previous_cr = previous.cr_dc;
    }
    let mut cb_dc = previous_cb;
    let mut cr_dc = previous_cr;
    if predictor_mode & 2 == 0 {
        cb_dc = (previous_cb / 2 - read_dc_rice(reader)) * 2;
        cr_dc = (previous_cr / 2 - read_dc_rice(reader)) * 2;
    }
    let luma_dc = previous_luma - read_dc_rice(reader);
    let limit = if predictor_mode & 1 != 0 {
        chrominance_limit
    } else {
        luminance_limit
    };
    previous.coefficients.fill(0);
    previous.coefficients[0] = luma_dc;
    previous.cb_dc = cb_dc;
    previous.cr_dc = cr_dc;
    previous.luma_ac = read_ac_rice(reader, &mut previous.coefficients, limit);
    previous.baseline.luma_count = limit;
    previous.baseline.cb_dc = cb_dc as i8;
    previous.baseline.cr_dc = cr_dc as i8;
    for (index, value) in previous.coefficients.iter().enumerate() {
        previous.baseline.luma[index] = *value as i8;
    }
}

/// 用颜色填满 tile。
fn fill_tile(
    target: &mut Framebuffer,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    color: u32,
) {
    let rect = Rect::new(x as u32, y as u32, width as u32, height as u32);
    target.fill(rect, color.to_le_bytes());
}

/// 完整更新中的细化结果。
struct Refinement {
    lossless: bool,
    luma_scan: [i8; 64],
    luma: [i16; 64],
    cb: [i16; 64],
    cr: [i16; 64],
    luma_ac: bool,
    cb_ac: bool,
    cr_ac: bool,
}

impl Refinement {
    /// 无效输入的占位结果。
    fn invalid() -> Self {
        Self {
            lossless: false,
            luma_scan: [0; 64],
            luma: [0; 64],
            cb: [0; 64],
            cr: [0; 64],
            luma_ac: false,
            cb_ac: false,
            cr_ac: false,
        }
    }
}

/// 解码 tile 细化数据。
fn decode_refinement(
    reader: &mut BitReader<'_>,
    baseline: &TileBaseline,
    luminance_limit: usize,
    chrominance_limit: usize,
) -> Refinement {
    let old_count = usize::from(baseline.luma_count);
    if old_count > 64 {
        reader.invalid = true;
        return Refinement::invalid();
    }
    let new_count = reader.read(6) as usize + 1;
    let mut values = [0_i8; 64];
    values[0] = baseline.luma[0];
    let shared_end = old_count.min(new_count);
    if old_count < 15 {
        for scan in 1..shared_end {
            let old = baseline.luma[ZIGZAG[scan]];
            values[scan] = if old == 0 {
                read_dc_rice(reader) as i8
            } else {
                signed_delta(old, reader.read(3))
            };
        }
    } else {
        for scan in 1..shared_end {
            let old = baseline.luma[ZIGZAG[scan]];
            if old != 0 {
                values[scan] = signed_delta(old, reader.read(1));
            } else if reader.read_bit() {
                values[scan] = 1 - 2 * reader.read(1) as i8;
            }
        }
    }
    let extension_bits = if old_count < 15 { 4 } else { 3 };
    for scan in old_count..new_count {
        let old = baseline.luma[ZIGZAG[scan]];
        values[scan] = if old == 0 {
            read_dc_rice(reader) as i8
        } else {
            signed_delta(old, reader.read(extension_bits))
        };
    }
    let mut luma = [0_i16; 64];
    let mut luma_ac = false;
    for scan in 0..new_count {
        luma[ZIGZAG[scan]] = i16::from(values[scan]);
        luma_ac |= scan > 0 && values[scan] != 0;
    }
    let mut cr = [0_i16; 64];
    cr[0] = i16::from(one_step_dc(reader, baseline.cr_dc));
    let (cr_ac, cr_lossless) = read_huffman_ac(reader, &mut cr, luminance_limit, 15);
    let mut cb = [0_i16; 64];
    cb[0] = i16::from(one_step_dc(reader, baseline.cb_dc));
    let (cb_ac, cb_lossless) = read_huffman_ac(reader, &mut cb, chrominance_limit, 20);
    Refinement {
        lossless: cr_lossless && cb_lossless,
        luma_scan: values,
        luma,
        cb,
        cr,
        luma_ac,
        cb_ac,
        cr_ac,
    }
}

/// 把 tile 像素复制到帧缓冲。
fn blit_tile(
    target: &mut Framebuffer,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    pixels: &TilePixels,
) {
    let mut data = Vec::with_capacity(width * height * 4);
    for row in pixels.iter().take(height) {
        data.extend_from_slice(&row[..width * 4]);
    }
    let rect = Rect::new(x as u32, y as u32, width as u32, height as u32);
    let _ = target.blit_bgra(rect, &data);
}

/// 从缓存系数渲染条目。
fn render_cache_entry(entry: &mut CacheEntry, luminance: &[i32; 64], chrominance: &[i32; 64]) {
    let mut luma = [0_i16; 64];
    let mut cb = [0_i16; 64];
    let mut cr = [0_i16; 64];
    let mut luma_ac = false;
    let mut cb_ac = false;
    let mut cr_ac = false;
    for scan in 0..64 {
        luma[ZIGZAG[scan]] = i16::from(entry.luma[scan]);
        luma_ac |= scan > 0 && entry.luma[scan] != 0;
    }
    for scan in 0..entry.cb.len() {
        cb[ZIGZAG[scan]] = i16::from(entry.cb[scan]);
        cb_ac |= scan > 0 && entry.cb[scan] != 0;
    }
    for scan in 0..entry.cr.len() {
        cr[ZIGZAG[scan]] = i16::from(entry.cr[scan]);
        cr_ac |= scan > 0 && entry.cr[scan] != 0;
    }
    render_dct(
        &luma,
        luma_ac,
        &cb,
        cb_ac,
        &cr,
        cr_ac,
        luminance,
        chrominance,
        &mut entry.pixels,
    );
}

#[cfg(test)]
mod tests {
    use super::{
        BitReader, dc_sample, inverse_dct, pixel_from_rgb, pixel_from_ycbcr, read_huffman_symbol,
        render_dct, signed_delta,
    };

    /// 全零块渲染为 128 灰。
    #[test]
    fn renders_zero_block_gray() {
        let luma = [0_i16; 64];
        let mut pixels = [[0_u8; 32]; 8];
        render_dct(
            &luma,
            false,
            &luma,
            false,
            &luma,
            false,
            &super::LUMINANCE_QUANTIZATION,
            &super::CHROMINANCE_QUANTIZATION,
            &mut pixels,
        );
        assert!(
            pixels
                .iter()
                .all(|row| row[0..4] == [0x80, 0x80, 0x80, 0xff])
        );
    }

    /// 量化更新生效并递增代数。
    #[test]
    fn decodes_quantization_update() {
        let mut decoder = super::Decoder::new();
        let mut update = vec![super::UPDATE_QUANTIZATION];
        update.extend_from_slice(&[3_u8; 128]);
        decoder.apply_quantization(&update).expect("量化");
        assert_eq!(decoder.luminance_quantization[0], 3);
        assert_eq!(decoder.quantization_generation, 2);
    }

    /// 空更新与部分更新被拒绝。
    #[test]
    fn rejects_empty_and_partial() {
        let mut decoder = super::Decoder::new();
        let mut target = crate::Framebuffer::new(8, 8).expect("帧缓冲");
        assert!(matches!(
            decoder.decode(&[], 0, 0, 8, 8, &mut target),
            Err(super::MvsError::Empty)
        ));
        assert!(matches!(
            decoder.decode(&[0], 0, 0, 8, 8, &mut target),
            Err(super::MvsError::Partial(_))
        ));
        assert!(matches!(
            decoder.decode(&[9], 0, 0, 8, 8, &mut target),
            Err(super::MvsError::UnknownUpdate(9))
        ));
    }

    /// 浮点参考 IDCT（测试用）。
    fn reference_idct(coefficients: &[i16; 64]) -> [f64; 64] {
        let mut output = [0.0_f64; 64];
        for y in 0..8 {
            for x in 0..8 {
                let mut sum = 0.0_f64;
                for v in 0..8 {
                    for u in 0..8 {
                        let cu = if u == 0 {
                            std::f64::consts::FRAC_1_SQRT_2
                        } else {
                            1.0
                        };
                        let cv = if v == 0 {
                            std::f64::consts::FRAC_1_SQRT_2
                        } else {
                            1.0
                        };
                        let coefficient = f64::from(coefficients[v * 8 + u])
                            * f64::from(super::LUMINANCE_QUANTIZATION[v * 8 + u]);
                        sum += cu
                            * cv
                            * coefficient
                            * (std::f64::consts::PI * (2 * x + 1) as f64 * u as f64 / 16.0).cos()
                            * (std::f64::consts::PI * (2 * y + 1) as f64 * v as f64 / 16.0).cos();
                    }
                }
                output[y * 8 + x] = sum / 4.0 + 128.0;
            }
        }
        output
    }

    /// 整数 IDCT 与浮点参考一致（AC 路径）。
    #[test]
    fn idct_matches_floating_reference() {
        let mut coefficients = [0_i16; 64];
        coefficients[1] = 1;
        coefficients[8] = -2;
        coefficients[9] = 3;
        let mut output = [0_u8; 64];
        inverse_dct(&coefficients, &super::LUMINANCE_QUANTIZATION, &mut output);
        let reference = reference_idct(&coefficients);
        for index in 0..64 {
            let expected = reference[index].round().clamp(0.0, 255.0) as u8;
            let difference = i32::from(output[index]) - i32::from(expected);
            assert!(
                difference.abs() <= 2,
                "IDCT[{index}] = {}, 参考 = {expected}",
                output[index]
            );
        }
    }

    /// 非零 DC 系数输出 130。
    #[test]
    fn dct_dc_sample() {
        let mut coefficients = [0_i16; 64];
        coefficients[0] = 1;
        let mut output = [0_u8; 64];
        inverse_dct(&coefficients, &super::LUMINANCE_QUANTIZATION, &mut output);
        assert!(output.iter().all(|sample| *sample == 130));
    }

    /// DC Rice 前缀码符号与幅值。
    #[test]
    fn dc_rice_prefix_codes() {
        for (byte, expected) in [(0b0100_0000, 1), (0b0110_0000, -1), (0b1000_0000, 2)] {
            let data = [byte, 0, 0, 0, 0, 0, 0, 0];
            let mut reader = BitReader::new(&data);
            assert_eq!(super::read_dc_rice(&mut reader), expected);
        }
        let zeros = [0_u8; 8];
        let mut reader = BitReader::new(&zeros);
        assert_eq!(super::read_dc_rice(&mut reader), 0);
    }

    /// AC Rice ±1 系数使用 shift。
    #[test]
    fn ac_rice_positive_and_negative() {
        let data = [0b0100_0000, 0, 0, 0, 0, 0, 0, 0];
        let mut reader = BitReader::new(&data);
        let mut coefficients = [0_i16; 64];
        assert!(super::read_ac_rice(&mut reader, &mut coefficients, 64));
        assert_eq!(coefficients[super::ZIGZAG[1]], 2);
        let negative = [0b0110_0000, 0, 0, 0, 0, 0, 0, 0];
        let mut reader = BitReader::new(&negative);
        let mut coefficients = [0_i16; 64];
        assert!(super::read_ac_rice(&mut reader, &mut coefficients, 64));
        assert_eq!(coefficients[super::ZIGZAG[1]], -2);
    }

    /// 20 位颜色字段拆分。
    #[test]
    fn reads_color_fields() {
        let mut reader = BitReader::new(&[0x12, 0x34, 0x50]);
        assert_eq!(
            super::read_color(&mut reader),
            pixel_from_ycbcr(0x12, 52, 20)
        );
    }

    /// 全 uniform 行的双色块为单色。
    #[test]
    fn bilevel_uniform_rows() {
        let mut reader = BitReader::new(&[0xFF]);
        let mut pixels = [[0_u8; 32]; 8];
        super::decode_bilevel(
            &mut reader,
            pixel_from_rgb(255, 255, 255),
            0,
            pixel_from_rgb(255, 255, 255),
            &mut pixels,
        );
        assert!(
            pixels
                .iter()
                .all(|row| row[0..4] == [0xff, 0xff, 0xff, 0xff])
        );
    }

    /// BT.601 全范围主色转换。
    #[test]
    fn converts_ycbcr_primary_colors() {
        assert_eq!(pixel_from_ycbcr(235, 128, 128), 0xffeb_ebeb);
        let red = pixel_from_ycbcr(81, 90, 240).to_le_bytes();
        assert!(red[2] > 200 && red[1] < 60 && red[0] < 60, "{red:?}");
        let blue = pixel_from_ycbcr(41, 240, 110).to_le_bytes();
        assert!(blue[0] > 200 && blue[1] < 60 && blue[2] < 60, "{blue:?}");
    }

    /// 解码器重置与缓存往返。
    #[test]
    fn resets_and_caches_blocks() {
        let mut decoder = super::Decoder::new();
        decoder.reset(16, 16);
        assert_eq!(decoder.tiles.len(), 4);
        let luma = [0_i8; 64];
        let cb = [0_i16; 64];
        let pixels = [[0_u8; 32]; 8];
        decoder.insert_cache(false, &luma, &cb, &cb, &pixels);
        let entry = decoder.cached_entry(1).expect("缓存条目");
        assert_eq!(entry.pixels[0][0..4], [0x80, 0x80, 0x80, 0xff]);
        assert!(decoder.cached_entry(2).is_none());
    }

    /// 全零输入不产生 AC 系数。
    #[test]
    fn ac_rice_zero_input() {
        let data = [0_u8; 32];
        let mut reader = BitReader::new(&data);
        let mut coefficients = [0_i16; 64];
        assert!(!super::read_ac_rice(&mut reader, &mut coefficients, 64));
        assert!(coefficients.iter().all(|value| *value == 0));
    }

    /// 差分按旧值符号累加。
    #[test]
    fn applies_signed_delta() {
        assert_eq!(signed_delta(3, 2), 5);
        assert_eq!(signed_delta(-3, 2), -5);
        assert_eq!(signed_delta(0, 1), 1);
    }

    /// 全零系数反 DCT 输出 128。
    #[test]
    fn zero_block_is_mid_gray() {
        let coefficients = [0_i16; 64];
        let mut output = [0_u8; 64];
        inverse_dct(&coefficients, &super::LUMINANCE_QUANTIZATION, &mut output);
        assert!(output.iter().all(|sample| *sample == 128));
    }

    /// 直流样本与颜色转换。
    #[test]
    fn converts_dc_and_colors() {
        assert_eq!(dc_sample(8, 16), 144);
        assert_eq!(dc_sample(0, 0), 128);
        assert_eq!(pixel_from_ycbcr(0, 128, 128), 0xff00_0000);
        assert_eq!(pixel_from_ycbcr(255, 128, 128), 0xffff_ffff);
        assert_eq!(pixel_from_rgb(255, 0, 0), 0xffff_0000);
    }

    /// 按大端顺序读取位。
    #[test]
    fn reads_bits() {
        let data = [0b1010_0110, 0b1100_0011];
        let mut reader = BitReader::new(&data);
        assert_eq!(reader.read(4), 0b1010);
        assert_eq!(reader.read(4), 0b0110);
        assert_eq!(reader.read(8), 0b1100_0011);
    }

    /// 码 00 → 0x01、码 01 → 0x02。
    #[test]
    fn decodes_huffman_symbols() {
        let data = [0b0001_0000, 0b0000_0000];
        let mut reader = BitReader::new(&data);
        assert_eq!(read_huffman_symbol(&mut reader), 0x01);
        assert_eq!(read_huffman_symbol(&mut reader), 0x02);
    }

    /// 读取越界被标记。
    #[test]
    fn reports_overrun() {
        let data = [0_u8; 1];
        let mut reader = BitReader::new(&data);
        let _ = reader.read(16);
        assert!(reader.failed());
    }
}
