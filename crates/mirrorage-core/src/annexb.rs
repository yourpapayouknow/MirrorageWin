//! Annex B 起始码解析与桥接 DLL 所需的长度前缀访问单元。

use crate::error::{Error, Result};
use crate::wire::Writer;

const NAL_VPS: u8 = 32;
const NAL_SPS: u8 = 33;
const NAL_PPS: u8 = 34;

/// 拆分后的 Annex B 文件内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnexBFile {
    /// VPS/SPS/PPS 参数集，保持出现顺序。
    pub parameter_sets: Vec<Vec<u8>>,
    /// 四字节大端长度前缀的访问单元。
    pub access_unit: Vec<u8>,
}

/// 按起始码拆分 NAL 单元，返回不含起始码的切片。
///
/// 中间的 NAL 去掉尾部零字节；最后一个 NAL 沿用 Go 基线行为，保留到输入末尾。
pub fn split_annex_b(data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let mut start = None;
    let mut index = 0;

    while index + 3 <= data.len() {
        let prefix_length = if data[index] == 0 && data[index + 1] == 0 && data[index + 2] == 1 {
            3
        } else if index + 4 <= data.len()
            && data[index] == 0
            && data[index + 1] == 0
            && data[index + 2] == 0
            && data[index + 3] == 1
        {
            4
        } else {
            index += 1;
            continue;
        };

        if let Some(unit_start) = start {
            let mut end = index;
            while end > unit_start && data[end - 1] == 0 {
                end -= 1;
            }
            if end > unit_start {
                units.push(&data[unit_start..end]);
            }
        }

        index += prefix_length;
        start = Some(index);
    }

    if let Some(unit_start) = start
        && unit_start < data.len()
    {
        units.push(&data[unit_start..]);
    }

    units
}

/// 读取 NAL 头中的 HEVC NAL 类型。
pub fn nal_type(nal: &[u8]) -> Option<u8> {
    nal.first().map(|header| (header >> 1) & 0x3f)
}

/// 判断 NAL 是否为 VPS/SPS/PPS。
pub fn is_parameter_set(nal: &[u8]) -> bool {
    matches!(nal_type(nal), Some(NAL_VPS | NAL_SPS | NAL_PPS))
}

/// 解析 Annex B 文件，分离参数集与长度前缀访问单元。
pub fn parse_annex_b_file(data: &[u8]) -> Result<AnnexBFile> {
    let mut parameter_sets = Vec::new();
    let mut access_unit = Writer::new();

    for nal in split_annex_b(data) {
        if nal.is_empty() {
            continue;
        }
        if is_parameter_set(nal) {
            parameter_sets.push(nal.to_vec());
        } else {
            push_length_prefixed(&mut access_unit, nal)?;
        }
    }

    if parameter_sets.is_empty() || access_unit.is_empty() {
        return Err(Error::InvalidData("文件中没有可解码的访问单元".into()));
    }

    Ok(AnnexBFile {
        parameter_sets,
        access_unit: access_unit.into_inner(),
    })
}

/// 把参数集拼接为桥接 DLL 接受的 Annex B 配置。
pub fn build_parameter_sets_annex_b(parameter_sets: &[Vec<u8>]) -> Vec<u8> {
    let mut config = Writer::new();
    for nal in parameter_sets {
        config.push_bytes(&[0, 0, 0, 1]);
        config.push_bytes(nal);
    }
    config.into_inner()
}

/// 把 NAL 序列拼接为四字节大端长度前缀的访问单元。
pub fn length_prefix_nals<'a>(nals: impl IntoIterator<Item = &'a [u8]>) -> Result<Vec<u8>> {
    let mut unit = Writer::new();
    for nal in nals {
        if !nal.is_empty() {
            push_length_prefixed(&mut unit, nal)?;
        }
    }
    Ok(unit.into_inner())
}

/// 追加一个长度前缀 NAL。
fn push_length_prefixed(writer: &mut Writer, nal: &[u8]) -> Result<()> {
    let length = u32::try_from(nal.len()).map_err(|_| {
        Error::InvalidData(crate::locale::tr("NAL 长度超过 u32", "NAL length exceeds u32").into())
    })?;
    writer.push_u32_be(length);
    writer.push_bytes(nal);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        AnnexBFile, build_parameter_sets_annex_b, is_parameter_set, length_prefix_nals,
        parse_annex_b_file, split_annex_b,
    };
    use crate::error::Error;

    const VPS: &[u8] = &[0x40, 0x01];
    const SPS: &[u8] = &[0x42, 0x02];
    const PPS: &[u8] = &[0x44, 0x03];
    const IDR: &[u8] = &[0x26, 0x04];

    fn annex_b(nals: &[&[u8]]) -> Vec<u8> {
        let mut data = Vec::new();
        for nal in nals {
            data.extend_from_slice(&[0, 0, 0, 1]);
            data.extend_from_slice(nal);
        }
        data
    }

    #[test]
    fn splits_three_and_four_byte_start_codes() {
        let mut data = Vec::new();
        data.extend_from_slice(&[0, 0, 1]);
        data.extend_from_slice(IDR);
        data.extend_from_slice(&[0, 0, 0, 1]);
        data.extend_from_slice(SPS);
        data.extend_from_slice(&[0, 0, 1]);
        data.extend_from_slice(PPS);
        let units = split_annex_b(&data);
        assert_eq!(units, [IDR, SPS, PPS]);
    }

    #[test]
    fn trims_zero_padding_between_units() {
        let data = [0, 0, 1, 0x40, 0x01, 0, 0, 0, 0, 1, 0x41];
        let units = split_annex_b(&data);
        assert_eq!(units, [&[0x40, 0x01][..], &[0x41][..]]);
    }

    #[test]
    fn separates_parameter_sets_from_access_unit() {
        let data = annex_b(&[VPS, SPS, PPS, IDR]);
        let parsed = parse_annex_b_file(&data).expect("解析文件");
        assert_eq!(
            parsed,
            AnnexBFile {
                parameter_sets: vec![VPS.to_vec(), SPS.to_vec(), PPS.to_vec()],
                access_unit: vec![0, 0, 0, 2, 0x26, 0x04],
            }
        );
    }

    #[test]
    fn rejects_input_without_access_unit() {
        let data = annex_b(&[VPS, SPS, PPS]);
        let error = parse_annex_b_file(&data).expect_err("缺少访问单元");
        assert!(matches!(error, Error::InvalidData(_)));
    }

    #[test]
    fn rejects_input_without_parameter_sets() {
        let data = annex_b(&[IDR]);
        let error = parse_annex_b_file(&data).expect_err("缺少参数集");
        assert!(matches!(error, Error::InvalidData(_)));
    }

    #[test]
    fn builds_annex_b_parameter_config() {
        let config = build_parameter_sets_annex_b(&[VPS.to_vec(), SPS.to_vec()]);
        assert_eq!(config, [0, 0, 0, 1, 0x40, 0x01, 0, 0, 0, 1, 0x42, 0x02]);
    }

    #[test]
    fn length_prefixes_each_nal() {
        let unit = length_prefix_nals([IDR, &[0x02, 0x01, 0x03]]).expect("长度前缀");
        assert_eq!(unit, [0, 0, 0, 2, 0x26, 0x04, 0, 0, 0, 3, 0x02, 0x01, 0x03]);
    }

    #[test]
    fn recognizes_parameter_set_headers() {
        assert!(is_parameter_set(VPS));
        assert!(is_parameter_set(SPS));
        assert!(is_parameter_set(PPS));
        assert!(!is_parameter_set(IDR));
        assert!(!is_parameter_set(&[]));
    }
}
