//! Apple 0x1c 媒体 Offer 生成。

use std::time::{SystemTime, UNIX_EPOCH};

use plist::{Dictionary, Value};
use rand::RngCore;
use rand::rngs::OsRng;

use super::protobuf::ProtoBuilder;
use super::{MediaError, Result, zlib_compress};

const CLIENT_MESSAGE_MEDIA_STREAM: u8 = 0x1c;
const MEDIA_STREAM_VERSION: u16 = 3;
const FLAG_60FPS: u32 = 1;
const FLAG_NO_CURSOR: u32 = 1 << 2;
const MODE_REMOTE_MIC: i64 = 4;
const MODE_CORE_DEVICE: i64 = 5;
const MODE_REMOTE_DESKTOP: i64 = 7;
const MODE_REMOTE_DESKTOP_AUDIO: i64 = 8;
const MODE_NEARBY: i64 = 9;
const MASTER_KEY_LEN: usize = 46;
const MINIMUM_VIDEO_BITRATE: u64 = 5_000_000;
const MAXIMUM_VIDEO_BITRATE: u64 = 60_000_000;
const NEARBY_MAXIMUM_BITRATE: u64 = 40_000_000;
const NEARBY_BANDWIDTH_BIT: u64 = 4096;
const H264_FEATURES: &str =
    "FLS;MS:-1;LF:-1;LTR;CABAC;POS:0;EOD:1;HTS:2;RR:3;SW:4;AR:16/9,5/8;XR:16/9,5/8;";
const HEVC_FEATURES: &str = "FLS;LF:-1;POS:5;EOD:1;HTS:2;RR:3;POSE:4;SW:0;AR:16/9,5/8;XR:16/9,5/8;";
const PAYLOAD_HEVC: u64 = 100;
const PAYLOAD_H264: u64 = 123;
const USER_AGENT: &str = "Viceroy 1.7.0";
const ENDPOINT_MODEL: &str = "Mac14,3";
const ENDPOINT_AVCONFERENCE: &str = "2215.5.1";
const ENDPOINT_OS_BUILD: &str = "25G72";

/// 视频编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    /// H.264。
    H264,
    /// HEVC。
    Hevc,
}

/// 像素格式位图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormats(pub u32);

impl PixelFormats {
    /// 4:2:0 full/video range。
    pub const SDR420: Self = Self(1 | 2);
    /// 4:4:4 10-bit full range（bit 5）。
    pub const TEN_BIT_444: Self = Self(1 << 5);
}

/// AVConference 视频模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMode {
    /// 自动选择。
    Automatic,
    /// CoreDevice。
    CoreDevice,
    /// RemoteDesktop。
    RemoteDesktop,
    /// Nearby。
    Nearby,
}

impl VideoMode {
    /// 线上值。
    const fn raw(self) -> i64 {
        match self {
            Self::Automatic => 0,
            Self::CoreDevice => MODE_CORE_DEVICE,
            Self::RemoteDesktop => MODE_REMOTE_DESKTOP,
            Self::Nearby => MODE_NEARBY,
        }
    }
}

/// Offer 选项。
#[derive(Debug, Clone)]
pub struct OfferOptions {
    /// 编码列表。
    pub codecs: Vec<Codec>,
    /// 解码器最大像素率；0 表示未声明。
    pub decoder_max_pixel_rate: i64,
    /// 最大帧率；0/30/60。
    pub maximum_frame_rate: u32,
    /// 最大码率，bit/s；0 使用默认。
    pub maximum_bitrate: u64,
    /// 是否把光标烘进视频。
    pub cursor_in_video: bool,
    /// 像素格式位图；0 使用 SDR420。
    pub pixel_formats: u32,
    /// 每帧条带数；1 或 4。
    pub tiles_per_frame: u8,
    /// 视频模式。
    pub video_mode: VideoMode,
    /// 是否请求音频。
    pub audio: bool,
    /// 是否声明 60 FPS。
    pub fps60: bool,
    /// 是否请求 HDR reference 模式（与 444 10-bit 配合）。
    pub hdr: bool,
}

impl Default for OfferOptions {
    fn default() -> Self {
        Self {
            codecs: vec![Codec::Hevc],
            decoder_max_pixel_rate: 0,
            maximum_frame_rate: 0,
            maximum_bitrate: MAXIMUM_VIDEO_BITRATE,
            cursor_in_video: false,
            pixel_formats: 0,
            tiles_per_frame: 1,
            video_mode: VideoMode::Automatic,
            audio: false,
            fps60: false,
            hdr: false,
        }
    }
}

/// 媒体 Offer；随机密钥与 SSRC 在构造时固定。
#[derive(Clone)]
pub struct Offer {
    options: OfferOptions,
    video_mode: i64,
    hdr_modes: u64,
    session_id: [u8; 16],
    audio_call_id: String,
    video_call_id: String,
    audio_send: [u8; MASTER_KEY_LEN],
    audio_receive: [u8; MASTER_KEY_LEN],
    video_send: [u8; MASTER_KEY_LEN],
    video_receive: [u8; MASTER_KEY_LEN],
    audio_ssrc: u32,
    video_ssrc: u32,
}

impl Offer {
    /// 校验选项并生成随机材料。
    pub fn new(mut options: OfferOptions) -> Result<Self> {
        if options.pixel_formats == 0 {
            options.pixel_formats = PixelFormats::SDR420.0;
        }
        if options.pixel_formats > 0xff {
            return Err(MediaError::Protocol(
                mirrorage_core::locale::tr(
                    "像素格式只允许低 8 位",
                    "Pixel format may only use the low 8 bits",
                )
                .into(),
            ));
        }
        match options.tiles_per_frame {
            0 => options.tiles_per_frame = 1,
            1 | 4 => {}
            other => {
                return Err(MediaError::Protocol(mirrorage_core::loc!(
                    format,
                    "不支持的条带数 {other}",
                    "Unsupported band count {other}"
                )));
            }
        }
        if options.decoder_max_pixel_rate < 0 {
            return Err(MediaError::Protocol(
                mirrorage_core::locale::tr(
                    "解码器像素率不能为负",
                    "Decoder pixel rate must not be negative",
                )
                .into(),
            ));
        }
        if !matches!(options.maximum_frame_rate, 0 | 30 | 60) {
            return Err(MediaError::Protocol(mirrorage_core::loc!(
                format,
                "不支持的帧率 {}",
                "Unsupported frame rate {}",
                options.maximum_frame_rate
            )));
        }
        if options.maximum_bitrate == 0 {
            options.maximum_bitrate = MAXIMUM_VIDEO_BITRATE;
        }
        if !(MINIMUM_VIDEO_BITRATE..=MAXIMUM_VIDEO_BITRATE).contains(&options.maximum_bitrate) {
            return Err(MediaError::Protocol(mirrorage_core::loc!(
                format,
                "码率 {} 不在 {MINIMUM_VIDEO_BITRATE} 到 {MAXIMUM_VIDEO_BITRATE} 之间",
                "Bitrate {} outside {MINIMUM_VIDEO_BITRATE}–{MAXIMUM_VIDEO_BITRATE}",
                options.maximum_bitrate
            )));
        }
        let video_mode = match options.video_mode {
            VideoMode::Automatic => {
                if options.tiles_per_frame == 1 {
                    MODE_NEARBY
                } else {
                    MODE_REMOTE_DESKTOP
                }
            }
            VideoMode::Nearby => {
                if options.tiles_per_frame != 1 {
                    return Err(MediaError::Protocol(
                        mirrorage_core::locale::tr(
                            "Nearby 模式只支持单条带",
                            "Nearby mode only supports one band",
                        )
                        .into(),
                    ));
                }
                MODE_NEARBY
            }
            mode => mode.raw(),
        };

        let mut session_id = [0_u8; 16];
        OsRng.fill_bytes(&mut session_id);
        set_uuid_v4(&mut session_id);
        let audio_call_id = uuid_v4_string();
        let video_call_id = uuid_v4_string();
        let audio_send = random_key();
        let audio_receive = random_key();
        let video_send = random_key();
        let video_receive = random_key();
        let audio_ssrc = random_ssrc();
        let video_ssrc = random_ssrc();

        let mut hdr_modes = 1_u64;
        if options.hdr && options.pixel_formats & PixelFormats::TEN_BIT_444.0 != 0 {
            hdr_modes |= 1 << 3;
        }
        Ok(Self {
            options,
            video_mode,
            hdr_modes,
            session_id,
            audio_call_id,
            video_call_id,
            audio_send,
            audio_receive,
            video_send,
            video_receive,
            audio_ssrc,
            video_ssrc,
        })
    }

    /// 生成 0x1c 线上消息。
    pub fn message(&self) -> Result<Vec<u8>> {
        let created = ntp_time();
        let audio_mode = if self.options.audio {
            MODE_REMOTE_DESKTOP_AUDIO
        } else {
            MODE_REMOTE_MIC
        };
        let audio_offer =
            self.stream_offer(audio_mode, &self.audio_call_id, &self.audio_blob(created))?;
        let video_offer = self.stream_offer(
            self.video_mode,
            &self.video_call_id,
            &self.video_blob(created),
        )?;
        let total = 0x80 + audio_offer.len() + MASTER_KEY_LEN * 2 + video_offer.len();
        let body_length = total - 4;
        if body_length > usize::from(u16::MAX)
            || audio_offer.len() > usize::from(u16::MAX)
            || video_offer.len() > usize::from(u16::MAX)
        {
            return Err(MediaError::TooLarge);
        }

        let mut message = vec![0_u8; total];
        message[0] = CLIENT_MESSAGE_MEDIA_STREAM;
        message[2..4].copy_from_slice(&(body_length as u16).to_be_bytes());
        message[4..6].copy_from_slice(&MEDIA_STREAM_VERSION.to_be_bytes());
        let mut flags = 0;
        if self.options.maximum_frame_rate != 30 && self.options.fps60 {
            flags |= FLAG_60FPS;
        }
        if !self.options.cursor_in_video {
            flags |= FLAG_NO_CURSOR;
        }
        message[6..10].copy_from_slice(&flags.to_be_bytes());
        message[10..12].copy_from_slice(&(audio_offer.len() as u16).to_be_bytes());
        message[12..14].copy_from_slice(&(video_offer.len() as u16).to_be_bytes());
        message[0x14..0x24].copy_from_slice(&self.session_id);
        message[0x24..0x52].copy_from_slice(&self.audio_send);
        message[0x52..0x80].copy_from_slice(&self.audio_receive);
        message[0x80..0x80 + audio_offer.len()].copy_from_slice(&audio_offer);
        let video_offset = 0x80 + audio_offer.len();
        message[video_offset..video_offset + MASTER_KEY_LEN].copy_from_slice(&self.video_send);
        message[video_offset + MASTER_KEY_LEN..video_offset + MASTER_KEY_LEN * 2]
            .copy_from_slice(&self.video_receive);
        message[video_offset + MASTER_KEY_LEN * 2..].copy_from_slice(&video_offer);
        Ok(message)
    }

    /// 兼容回退 Offer。
    pub fn legacy_fallback(&self) -> Result<Option<Self>> {
        if self.video_mode != MODE_NEARBY {
            return Ok(None);
        }
        let mut fallback = Self::new(self.options.clone())?;
        fallback.video_mode = MODE_REMOTE_DESKTOP;
        fallback.hdr_modes = self.hdr_modes;
        Ok(Some(fallback))
    }

    /// 视频 SSRC。
    pub const fn video_ssrc(&self) -> u32 {
        self.video_ssrc
    }

    /// 请求的视频条带数。
    pub const fn band_cnt(&self) -> u8 {
        self.options.tiles_per_frame
    }

    /// 音频 SSRC。
    pub const fn audio_ssrc(&self) -> u32 {
        self.audio_ssrc
    }

    /// 视频发送密钥。
    pub const fn video_send(&self) -> &[u8; MASTER_KEY_LEN] {
        &self.video_send
    }

    /// 视频接收密钥。
    pub const fn video_receive(&self) -> &[u8; MASTER_KEY_LEN] {
        &self.video_receive
    }

    /// 音频发送密钥。
    pub const fn audio_send(&self) -> &[u8; MASTER_KEY_LEN] {
        &self.audio_send
    }

    /// 音频接收密钥。
    pub const fn audio_receive(&self) -> &[u8; MASTER_KEY_LEN] {
        &self.audio_receive
    }

    /// 选定的 AVConference 模式。
    pub const fn video_mode(&self) -> i64 {
        self.video_mode
    }

    /// 生成单路 Offer plist。
    fn stream_offer(&self, mode: i64, call_id: &str, blob: &[u8]) -> Result<Vec<u8>> {
        let compressed = zlib_compress(blob)?;
        let endpoint = ProtoBuilder::new()
            .uint(1, 0)
            .uint(2, 1)
            .bytes(3, ENDPOINT_MODEL.as_bytes())
            .bytes(4, ENDPOINT_AVCONFERENCE.as_bytes())
            .bytes(5, ENDPOINT_OS_BUILD.as_bytes())
            .into_bytes();
        let mut dictionary = Dictionary::new();
        dictionary.insert(
            "avcMediaStreamOptionRemoteEndpointInfo".into(),
            Value::Data(endpoint),
        );
        dictionary.insert(
            "avcMediaStreamNegotiatorMode".into(),
            Value::Integer(mode.into()),
        );
        dictionary.insert(
            "avcMediaStreamNegotiatorMediaBlob".into(),
            Value::Data(compressed),
        );
        dictionary.insert(
            "avcMediaStreamOptionCallID".into(),
            Value::String(call_id.to_owned()),
        );
        if mode == MODE_NEARBY {
            dictionary.insert(
                "avcMediaStreamNegotiatorDirection".into(),
                Value::Integer(2_i64.into()),
            );
        }
        let mut output = Vec::new();
        Value::Dictionary(dictionary)
            .to_writer_binary(&mut output)
            .map_err(|error| MediaError::Plist(error.to_string()))?;
        Ok(output)
    }

    /// 音频协商 blob。
    fn audio_blob(&self, created: u64) -> Vec<u8> {
        let stream = ProtoBuilder::new()
            .uint(1, u64::from(self.audio_ssrc))
            .uint(2, 0)
            .uint(3, 0)
            .uint(4, 0x5e7f)
            .uint(5, 0)
            .uint(6, 0);
        let blob = ProtoBuilder::new()
            .uint(1, 1)
            .uint(2, 1)
            .message(3, &stream);
        append_tail(
            blob,
            created,
            false,
            self.video_mode,
            self.options.maximum_bitrate,
        )
        .into_bytes()
    }

    /// 视频协商 blob。
    fn video_blob(&self, created: u64) -> Vec<u8> {
        let mut stream = ProtoBuilder::new()
            .uint(1, u64::from(self.video_ssrc))
            .uint(2, 0);
        for codec in [Codec::H264, Codec::Hevc] {
            if !self.options.codecs.contains(&codec) {
                continue;
            }
            let (payload_type, features, parameter_sets) = match codec {
                Codec::H264 => (PAYLOAD_H264, H264_FEATURES, 1_u64),
                Codec::Hevc => (PAYLOAD_HEVC, HEVC_FEATURES, 14_u64),
            };
            let mut payload = ProtoBuilder::new().uint(1, payload_type);
            for operation in [1_u64, 2] {
                let rule = ProtoBuilder::new()
                    .uint(1, 1)
                    .uint(2, operation)
                    .uint(3, 0xc3c3)
                    .uint(4, 0);
                payload = payload.message(2, &rule);
            }
            payload = payload
                .bytes(3, features.as_bytes())
                .uint(4, parameter_sets);
            stream = stream.message(3, &payload);
        }
        stream = stream
            .uint(6, u64::from(self.options.tiles_per_frame))
            .uint(7, 1)
            .uint(8, u64::from(self.options.pixel_formats))
            .uint(9, self.hdr_modes)
            .uint(12, 1);
        let blob = ProtoBuilder::new()
            .uint(1, 1)
            .uint(2, 1)
            .message(5, &stream);
        append_tail(
            blob,
            created,
            true,
            self.video_mode,
            self.options.maximum_bitrate,
        )
        .into_bytes()
    }
}

/// 追加公共尾部字段。
fn append_tail(
    mut blob: ProtoBuilder,
    created: u64,
    video: bool,
    video_mode: i64,
    maximum_bitrate: u64,
) -> ProtoBuilder {
    blob = blob.bytes(6, USER_AGENT.as_bytes()).uint(8, 0);
    let tiers: [(u64, u64, Option<u64>); 10] = [
        (4074, 0, Some(16384)),
        (0, 20_000_000, Some(98304)),
        (0, 40_000_000, Some(12288)),
        (0, 100_000_000, Some(1048576)),
        (0, 6_000_000, Some(131072)),
        (1, 299, None),
        (16, 4100, None),
        (0, maximum_bitrate, Some(262144)),
        (4, 6500, None),
        (0, 75_000_000, Some(524288)),
    ];
    for (field_one, mut field_two, mut field_three) in tiers {
        if video && video_mode == MODE_NEARBY && field_three == Some(12288) {
            field_two = maximum_bitrate.min(NEARBY_MAXIMUM_BITRATE);
            field_three = Some(NEARBY_BANDWIDTH_BIT);
        }
        let mut item = ProtoBuilder::new().uint(1, field_one).uint(2, field_two);
        if let Some(value) = field_three {
            item = item.uint(3, value);
        }
        blob = blob.message(9, &item);
    }
    blob.uint(13, created).uint(14, 2).uint(16, 0).uint(18, 1)
}

/// NTP 时间戳。
fn ntp_time() -> u64 {
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return 0;
    };
    let seconds = now.as_secs() + 2_208_988_800;
    let fraction = (u64::from(now.subsec_nanos()) << 32) / 1_000_000_000;
    seconds << 32 | fraction
}

/// 设置 UUID v4 位。
fn set_uuid_v4(id: &mut [u8; 16]) {
    id[6] = id[6] & 0x0f | 0x40;
    id[8] = id[8] & 0x3f | 0x80;
}

/// 生成大写 UUID 字符串。
fn uuid_v4_string() -> String {
    let mut id = [0_u8; 16];
    OsRng.fill_bytes(&mut id);
    set_uuid_v4(&mut id);
    let mut text = String::with_capacity(36);
    for (index, byte) in id.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02X}");
    }
    text
}

/// 随机 46 字节主密钥。
fn random_key() -> [u8; MASTER_KEY_LEN] {
    let mut key = [0_u8; MASTER_KEY_LEN];
    OsRng.fill_bytes(&mut key);
    key
}

/// 随机非零 SSRC。
fn random_ssrc() -> u32 {
    loop {
        let value = OsRng.next_u32();
        if value != 0 {
            return value;
        }
    }
}

#[cfg(test)]
mod tests {
    use plist::Value;

    use super::{Codec, Offer, OfferOptions, PixelFormats, VideoMode};
    use crate::media::zlib_decompress;

    /// HDR 与 444 10-bit 同请求时置 reference 位。
    #[test]
    fn hdr_reference_bit_with_ten_bit_444() {
        let offer = Offer::new(OfferOptions {
            pixel_formats: 0x38,
            hdr: true,
            ..Default::default()
        })
        .expect("offer");
        assert_eq!(offer.hdr_modes, 9);
        let plain = Offer::new(OfferOptions {
            pixel_formats: 0x38,
            ..Default::default()
        })
        .expect("offer");
        assert_eq!(plain.hdr_modes, 1);
    }

    #[test]
    fn default_offer_has_expected_layout() {
        let offer = Offer::new(OfferOptions::default()).expect("Offer");
        assert_eq!(offer.video_mode(), 9);
        let message = offer.message().expect("消息");
        assert_eq!(message[0], 0x1c);
        assert_eq!(
            u16::from_be_bytes([message[2], message[3]]) as usize,
            message.len() - 4
        );
        assert_eq!(&message[4..6], &3_u16.to_be_bytes());
        assert_eq!(&message[6..10], &4_u32.to_be_bytes());
        let audio_len = u16::from_be_bytes([message[10], message[11]]) as usize;
        let video_len = u16::from_be_bytes([message[12], message[13]]) as usize;
        assert_eq!(message.len(), 0x80 + audio_len + 92 + video_len);
        assert_eq!(&message[0x80..0x86], b"bplist");
        let video_offset = 0x80 + audio_len + 92;
        assert_eq!(&message[video_offset..video_offset + 6], b"bplist");
        assert_eq!(&message[0x24..0x52], offer.audio_send());
        assert_eq!(&message[0x52..0x80], offer.audio_receive());
        assert_eq!(
            &message[0x80 + audio_len..0x80 + audio_len + 46],
            offer.video_send()
        );
    }

    #[test]
    fn video_offer_requests_one_tile_and_hevc() {
        let offer = Offer::new(OfferOptions::default()).expect("Offer");
        let message = offer.message().expect("消息");
        let audio_len = u16::from_be_bytes([message[10], message[11]]) as usize;
        let video_offset = 0x80 + audio_len + 92;
        let value = plist::from_bytes::<Value>(&message[video_offset..]).expect("plist");
        let dictionary = value.as_dictionary().expect("字典");
        assert_eq!(
            dictionary
                .get("avcMediaStreamNegotiatorMode")
                .and_then(Value::as_signed_integer),
            Some(9)
        );
        let blob = dictionary
            .get("avcMediaStreamNegotiatorMediaBlob")
            .and_then(Value::as_data)
            .expect("媒体 blob");
        let raw = zlib_decompress(blob, 1 << 20).expect("解压");
        let fields = crate::media::protobuf::parse(&raw).expect("protobuf");
        let video = crate::media::protobuf::messages(&fields, 5)
            .expect("视频消息")
            .into_iter()
            .next()
            .expect("视频描述");
        assert_eq!(crate::media::protobuf::uint(&video, 6), Some(1));
        assert_eq!(crate::media::protobuf::uint(&video, 7), Some(1));
        assert_eq!(
            crate::media::protobuf::uint(&video, 8),
            Some(u64::from(PixelFormats::SDR420.0))
        );
        assert!(video.iter().any(|field| {
            matches!(field.value, crate::media::protobuf::ProtoValue::Bytes(_)) && field.number == 3
        }));
    }

    /// 验证帧率标志。
    #[test]
    fn fps_flags() {
        for (maximum_frame_rate, fps60, expected) in
            [(0, false, 0), (30, true, 0), (60, true, super::FLAG_60FPS)]
        {
            let offer = Offer::new(OfferOptions {
                maximum_frame_rate,
                fps60,
                ..OfferOptions::default()
            })
            .expect("Offer");
            let message = offer.message().expect("消息");
            let flags = u32::from_be_bytes(message[6..10].try_into().unwrap());
            assert_eq!(flags & super::FLAG_60FPS, expected);
        }
    }

    #[test]
    fn rejects_invalid_options() {
        let options = OfferOptions {
            tiles_per_frame: 2,
            ..OfferOptions::default()
        };
        assert!(Offer::new(options).is_err());

        let options = OfferOptions {
            maximum_bitrate: 1,
            ..OfferOptions::default()
        };
        assert!(Offer::new(options).is_err());

        let options = OfferOptions {
            maximum_frame_rate: 50,
            ..OfferOptions::default()
        };
        assert!(Offer::new(options).is_err());

        let options = OfferOptions {
            video_mode: VideoMode::Nearby,
            tiles_per_frame: 4,
            ..OfferOptions::default()
        };
        assert!(Offer::new(options).is_err());

        let options = OfferOptions {
            decoder_max_pixel_rate: -1,
            ..OfferOptions::default()
        };
        assert!(Offer::new(options).is_err());

        let options = OfferOptions {
            codecs: vec![Codec::H264],
            video_mode: VideoMode::RemoteDesktop,
            ..OfferOptions::default()
        };
        assert!(Offer::new(options).is_ok());
    }

    #[test]
    fn uuid_string_has_canonical_shape() {
        let text = super::uuid_v4_string();
        assert_eq!(text.len(), 36);
        assert_eq!(&text[8..9], "-");
        assert_eq!(&text[13..14], "-");
        assert_eq!(&text[18..19], "-");
        assert_eq!(&text[23..24], "-");
        assert_eq!(&text[14..15], "4");
    }
}
