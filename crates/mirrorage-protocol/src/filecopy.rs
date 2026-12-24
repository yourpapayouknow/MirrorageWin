//! Apple 文件复制 0x22 协议：消息头、物品记录、日期与扩展属性。

use std::io::Read;

/// 文件复制消息类型。
pub const MESSAGE_TYPE: u8 = 0x22;
/// 固定头长度。
pub const HEADER_SIZE: usize = 14;
/// 协议版本。
pub const PROTOCOL_VERSION: u16 = 1;
/// 服务器消息上限。
pub const MAXIMUM_SERVER_MESSAGE_SIZE: usize = 4 << 20;
/// 客户端消息上限。
pub const MAXIMUM_CLIENT_MESSAGE_SIZE: usize = 1 << 20;
/// 数据分块大小。
pub const CHUNK_SIZE: usize = 64 << 10;
/// 物品信息体长度。
pub const ITEM_INFO_BODY_SIZE: usize = 52;
/// 新物品记录固定长度。
pub const NEW_ITEM_BODY_SIZE: usize = 104;

/// 文件。
pub const ITEM_TYPE_FILE: u8 = 1;
/// 文件夹。
pub const ITEM_TYPE_FOLDER: u8 = 2;
/// 符号链接。
pub const ITEM_TYPE_LINK: u8 = 3;

/// 开始发送。
pub const COMMAND_START_SEND: u16 = 1;
/// 开始接收。
pub const COMMAND_START_RECEIVE: u16 = 2;
/// 暂停。
pub const COMMAND_PAUSE: u16 = 3;
/// 继续。
pub const COMMAND_CONTINUE: u16 = 4;
/// 停止。
pub const COMMAND_STOP: u16 = 5;
/// 物品统计。
pub const COMMAND_ITEM_INFO: u16 = 100;
/// 新物品。
pub const COMMAND_NEW_ITEM: u16 = 101;
/// 数据。
pub const COMMAND_DATA: u16 = 102;
/// 压缩数据。
pub const COMMAND_COMPRESSED_DATA: u16 = 103;
/// 结束。
pub const COMMAND_END: u16 = 104;
/// 接收方完成。
pub const COMMAND_RECEIVER_DONE: u16 = 200;

/// zlib 压缩。
pub const COMPRESSION_ZLIB: u16 = 1;
/// 立即开始发送。
pub const START_SEND_IMMEDIATELY: u32 = 1;
/// 单个文件统计。
pub const ITEM_INFO_SINGLE_FILE: u32 = 1;
/// 目录节点标志。
pub const NODE_FLAG_DIRECTORY: u16 = 0x0010;

/// Carbon 纪元相对 Unix 的秒偏移（1904-01-01）。
const CARBON_EPOCH_UNIX: i64 = -2_082_844_800;
/// 扩展属性魔数。
const ATTRIBUTES_MAGIC: &[u8; 4] = b"ext1";

/// 文件复制错误。
#[derive(Debug, thiserror::Error)]
pub enum FileCopyError {
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("文件复制 I/O 错误: ", "File copy I/O error: "))]
    Io(#[from] std::io::Error),
    /// 消息或字段超限。
    #[error("{_mrg_l0}{length}{_mrg_l1}{limit}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("文件复制长度 ", "File copy length "), _mrg_l1 = mirrorage_core::locale::tr(" 超过 ", " exceeds the "), _mrg_l2 = mirrorage_core::locale::tr(" 字节上限", "-byte limit"))]
    TooLarge {
        /// 实际长度。
        length: usize,
        /// 上限。
        limit: usize,
    },
    /// 数据不足。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("文件复制数据截断", "File copy data truncated"))]
    Truncated,
    /// 协议字段非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("文件复制协议错误: ", "File copy protocol error: "))]
    Protocol(String),
}

/// 解析结果类型。
pub type Result<T> = std::result::Result<T, FileCopyError>;

/// 一条文件复制消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCopyMessage {
    /// 协议版本。
    pub version: u16,
    /// 命令。
    pub command: u16,
    /// 会话号。
    pub session: u32,
    /// 消息体。
    pub body: Vec<u8>,
}

/// 从流读取一条文件复制消息（含 0x22 类型字节）。
pub fn read_message(stream: &mut impl Read) -> Result<FileCopyMessage> {
    let mut kind = [0_u8; 1];
    stream.read_exact(&mut kind)?;
    if kind[0] != MESSAGE_TYPE {
        return Err(FileCopyError::Protocol(mirrorage_core::loc!(
            format,
            "消息类型 0x{:02X}，期望 0x22",
            "Message type 0x{:02X}, expected 0x22",
            kind[0]
        )));
    }
    read_message_after_type(stream)
}

/// 读取已消费 0x22 类型字节后的消息。
pub fn read_message_after_type(stream: &mut impl Read) -> Result<FileCopyMessage> {
    let mut head = [0_u8; 5];
    stream.read_exact(&mut head)?;
    let size = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if !(8..=MAXIMUM_SERVER_MESSAGE_SIZE).contains(&size) {
        return Err(FileCopyError::TooLarge {
            length: size,
            limit: MAXIMUM_SERVER_MESSAGE_SIZE,
        });
    }
    let mut payload = vec![0_u8; size];
    stream.read_exact(&mut payload)?;
    let version = u16::from_be_bytes([payload[0], payload[1]]);
    let command = u16::from_be_bytes([payload[2], payload[3]]);
    let session = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
    Ok(FileCopyMessage {
        version,
        command,
        session,
        body: payload[8..].to_vec(),
    })
}

/// 构建消息头与空体。
fn message_header(command: u16, session: u32, body_size: usize) -> Result<Vec<u8>> {
    let size = 8 + body_size;
    if size > MAXIMUM_CLIENT_MESSAGE_SIZE {
        return Err(FileCopyError::TooLarge {
            length: size,
            limit: MAXIMUM_CLIENT_MESSAGE_SIZE,
        });
    }
    let mut message = Vec::with_capacity(6 + size);
    message.extend_from_slice(&[MESSAGE_TYPE, 0]);
    message.extend_from_slice(&(size as u32).to_be_bytes());
    message.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    message.extend_from_slice(&command.to_be_bytes());
    message.extend_from_slice(&session.to_be_bytes());
    Ok(message)
}

/// 构建无体的暂停/继续/停止消息。
pub fn session_state_message(command: u16, session: u32) -> Result<Vec<u8>> {
    message_header(command, session, 0)
}

/// 构建开始发送/接收消息。
pub fn start_message(command: u16, session: u32, flags: u32, path: &str) -> Result<Vec<u8>> {
    let path = path.as_bytes();
    let path_len = u16::try_from(path.len()).map_err(|_| FileCopyError::TooLarge {
        length: path.len(),
        limit: usize::from(u16::MAX),
    })?;
    let body_size = 10 + path.len() + 1;
    let mut message = message_header(command, session, body_size)?;
    message.extend_from_slice(&flags.to_be_bytes());
    message.extend_from_slice(&0_u32.to_be_bytes());
    message.extend_from_slice(&path_len.to_be_bytes());
    message.extend_from_slice(path);
    message.push(0);
    Ok(message)
}

/// 解析开始消息体。
pub fn parse_start(body: &[u8]) -> Result<(u32, &[u8])> {
    if body.len() < 10 {
        return Err(FileCopyError::Truncated);
    }
    let flags = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
    let path_len = usize::from(u16::from_be_bytes([body[8], body[9]]));
    if 10 + path_len >= body.len() {
        return Err(FileCopyError::Truncated);
    }
    if body[10 + path_len] != 0 {
        return Err(FileCopyError::Protocol(
            mirrorage_core::locale::tr("路径缺少 NUL 结尾", "Path missing NUL terminator").into(),
        ));
    }
    Ok((flags, &body[10..10 + path_len]))
}

/// 物品统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemTotals {
    /// 是否单个文件。
    pub single_file: bool,
    /// 逻辑大小。
    pub logical: u64,
    /// 物理大小。
    pub physical: u64,
    /// 文件数。
    pub files: u64,
    /// 目录数。
    pub folders: u64,
}

/// 构建物品统计消息。
pub fn item_info_message(session: u32, totals: &ItemTotals) -> Result<Vec<u8>> {
    let mut message = message_header(COMMAND_ITEM_INFO, session, ITEM_INFO_BODY_SIZE)?;
    let flags = if totals.single_file {
        ITEM_INFO_SINGLE_FILE
    } else {
        0
    };
    message.extend_from_slice(&flags.to_be_bytes());
    message.extend_from_slice(&0_u32.to_be_bytes());
    message.extend_from_slice(&totals.logical.to_be_bytes());
    message.extend_from_slice(&totals.physical.to_be_bytes());
    message.extend_from_slice(&totals.files.to_be_bytes());
    message.extend_from_slice(&0_u64.to_be_bytes());
    message.extend_from_slice(&totals.folders.to_be_bytes());
    message.extend_from_slice(&0_u32.to_be_bytes());
    Ok(message)
}

/// 解析物品统计体。
pub fn parse_item_info(body: &[u8]) -> Result<ItemTotals> {
    if body.len() < ITEM_INFO_BODY_SIZE {
        return Err(FileCopyError::Truncated);
    }
    Ok(ItemTotals {
        single_file: u32::from_be_bytes([body[0], body[1], body[2], body[3]])
            & ITEM_INFO_SINGLE_FILE
            != 0,
        logical: u64::from_be_bytes(body[8..16].try_into().expect("logical")),
        physical: u64::from_be_bytes(body[16..24].try_into().expect("physical")),
        files: u64::from_be_bytes(body[24..32].try_into().expect("files")),
        folders: u64::from_be_bytes(body[40..48].try_into().expect("folders")),
    })
}

/// Mac/Carbon 日期。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MacDate {
    /// 1904 年起的秒数。
    pub seconds: u64,
    /// 16 位小数秒。
    pub fraction: u16,
}

impl MacDate {
    /// 零日期。
    pub const ZERO: Self = Self {
        seconds: 0,
        fraction: 0,
    };

    /// 从 Unix 秒与纳秒构造；早于 1904 年返回零。
    pub fn from_unix(seconds: i64, nanoseconds: u32) -> Self {
        if seconds < CARBON_EPOCH_UNIX {
            return Self::ZERO;
        }
        let since = (seconds - CARBON_EPOCH_UNIX) as u64;
        let fraction = ((u64::from(nanoseconds) << 16) / 1_000_000_000) as u16;
        Self {
            seconds: since,
            fraction,
        }
    }

    /// 转为 Unix 秒与纳秒；零日期返回 `None`。
    pub fn to_unix(self) -> Option<(i64, u32)> {
        if self.seconds == 0 && self.fraction == 0 {
            return None;
        }
        let seconds = self.seconds as i64 + CARBON_EPOCH_UNIX;
        let nanoseconds = ((u64::from(self.fraction) * 1_000_000_000) >> 16) as u32;
        Some((seconds, nanoseconds))
    }

    /// 追加 8 字节日期。
    fn encode(self, output: &mut Vec<u8>) {
        output.extend_from_slice(&((self.seconds >> 32) as u16).to_be_bytes());
        output.extend_from_slice(&(self.seconds as u32).to_be_bytes());
        output.extend_from_slice(&self.fraction.to_be_bytes());
    }

    /// 解析 8 字节日期。
    fn decode(bytes: &[u8]) -> Self {
        let seconds = (u64::from(u16::from_be_bytes([bytes[0], bytes[1]])) << 32)
            | u64::from(u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]));
        let fraction = u16::from_be_bytes([bytes[6], bytes[7]]);
        if seconds == 0 && fraction == 0 {
            Self::ZERO
        } else {
            Self { seconds, fraction }
        }
    }
}

/// 新物品记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireItem {
    /// 类型。
    pub item_type: u8,
    /// 用户权限。
    pub user_access: u8,
    /// Finder 信息。
    pub finder_info: [u8; 16],
    /// 扩展 Finder 信息。
    pub extended_finder_info: [u8; 16],
    /// 资源叉大小。
    pub resource_fork_size: u64,
    /// 数据大小。
    pub data_size: u64,
    /// 创建时间。
    pub created: MacDate,
    /// 修改时间。
    pub modified: MacDate,
    /// 属性修改时间。
    pub attributes_modified: MacDate,
    /// 访问时间。
    pub accessed: MacDate,
    /// 备份时间。
    pub backed_up: MacDate,
    /// 节点标志。
    pub node_flags: u16,
    /// 层级。
    pub level: u16,
    /// POSIX 模式。
    pub mode: u16,
    /// 文本编码。
    pub text_encoding: u32,
    /// 名称字节。
    pub name: Vec<u8>,
    /// 符号链接目标字节。
    pub link_target: Vec<u8>,
}

impl WireItem {
    /// 以名称与类型创建空记录。
    pub fn new(item_type: u8, name: impl Into<Vec<u8>>) -> Self {
        Self {
            item_type,
            user_access: 0,
            finder_info: [0; 16],
            extended_finder_info: [0; 16],
            resource_fork_size: 0,
            data_size: 0,
            created: MacDate::ZERO,
            modified: MacDate::ZERO,
            attributes_modified: MacDate::ZERO,
            accessed: MacDate::ZERO,
            backed_up: MacDate::ZERO,
            node_flags: 0,
            level: 0,
            mode: 0,
            text_encoding: 0,
            name: name.into(),
            link_target: Vec::new(),
        }
    }
}

/// 构建新物品消息。
pub fn new_item_message(session: u32, item: &WireItem) -> Result<Vec<u8>> {
    let link_length = if item.item_type == ITEM_TYPE_LINK {
        if item.link_target.is_empty() {
            return Err(FileCopyError::Protocol(
                mirrorage_core::locale::tr("符号链接缺少目标", "Symbolic link has no target")
                    .into(),
            ));
        }
        u16::try_from(item.link_target.len() - 1).map_err(|_| FileCopyError::TooLarge {
            length: item.link_target.len(),
            limit: usize::from(u16::MAX),
        })?
    } else {
        0
    };
    let name_len = u16::try_from(item.name.len()).map_err(|_| FileCopyError::TooLarge {
        length: item.name.len(),
        limit: usize::from(u16::MAX),
    })?;
    let body_size = NEW_ITEM_BODY_SIZE + item.name.len() + 1 + item.link_target.len();
    let mut message = message_header(COMMAND_NEW_ITEM, session, body_size)?;
    message.push(item.item_type);
    message.push(item.user_access);
    message.extend_from_slice(&item.finder_info);
    message.extend_from_slice(&item.extended_finder_info);
    message.extend_from_slice(&item.resource_fork_size.to_be_bytes());
    message.extend_from_slice(&item.data_size.to_be_bytes());
    for date in [
        item.created,
        item.modified,
        item.attributes_modified,
        item.accessed,
        item.backed_up,
    ] {
        date.encode(&mut message);
    }
    message.extend_from_slice(&item.node_flags.to_be_bytes());
    message.extend_from_slice(&item.level.to_be_bytes());
    message.extend_from_slice(&item.mode.to_be_bytes());
    message.extend_from_slice(&item.text_encoding.to_be_bytes());
    message.extend_from_slice(&name_len.to_be_bytes());
    message.extend_from_slice(&link_length.to_be_bytes());
    message.extend_from_slice(&item.name);
    message.push(0);
    message.extend_from_slice(&item.link_target);
    Ok(message)
}

/// 解析新物品体。
pub fn parse_new_item(body: &[u8]) -> Result<WireItem> {
    if body.len() < NEW_ITEM_BODY_SIZE {
        return Err(FileCopyError::Truncated);
    }
    let item_type = body[0];
    let user_access = body[1];
    let mut finder_info = [0_u8; 16];
    finder_info.copy_from_slice(&body[2..18]);
    let mut extended_finder_info = [0_u8; 16];
    extended_finder_info.copy_from_slice(&body[18..34]);
    let resource_fork_size = u64::from_be_bytes(body[34..42].try_into().expect("resource"));
    let data_size = u64::from_be_bytes(body[42..50].try_into().expect("data"));
    let mut dates = [MacDate::ZERO; 5];
    for (index, date) in dates.iter_mut().enumerate() {
        *date = MacDate::decode(&body[50 + index * 8..58 + index * 8]);
    }
    let node_flags = u16::from_be_bytes([body[90], body[91]]);
    let level = u16::from_be_bytes([body[92], body[93]]);
    let mode = u16::from_be_bytes([body[94], body[95]]);
    let text_encoding = u32::from_be_bytes([body[96], body[97], body[98], body[99]]);
    let name_length = usize::from(u16::from_be_bytes([body[100], body[101]]));
    let mut rest = &body[NEW_ITEM_BODY_SIZE..];
    if name_length == 0 || name_length >= rest.len() || rest[name_length] != 0 {
        return Err(FileCopyError::Protocol(
            mirrorage_core::locale::tr("物品名称非法", "Invalid item name").into(),
        ));
    }
    let name = rest[..name_length].to_vec();
    rest = &rest[name_length + 1..];
    let mut link_target = Vec::new();
    if item_type == ITEM_TYPE_LINK {
        let target = usize::try_from(data_size).unwrap_or(usize::MAX);
        if target == 0 || target > rest.len() {
            return Err(FileCopyError::Protocol(
                mirrorage_core::locale::tr("符号链接目标非法", "Invalid symbolic link target")
                    .into(),
            ));
        }
        link_target = rest[..target].to_vec();
        rest = &rest[target..];
    }
    if !rest.is_empty() {
        validate_extended_attributes(rest)?;
    }
    Ok(WireItem {
        item_type,
        user_access,
        finder_info,
        extended_finder_info,
        resource_fork_size,
        data_size,
        created: dates[0],
        modified: dates[1],
        attributes_modified: dates[2],
        accessed: dates[3],
        backed_up: dates[4],
        node_flags,
        level,
        mode,
        text_encoding,
        name,
        link_target,
    })
}

/// 构建数据消息。
pub fn data_message(session: u32, data: &[u8]) -> Result<Vec<u8>> {
    let length = u32::try_from(data.len()).map_err(|_| FileCopyError::TooLarge {
        length: data.len(),
        limit: u32::MAX as usize,
    })?;
    let mut message = message_header(COMMAND_DATA, session, 4 + data.len())?;
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(data);
    Ok(message)
}

/// 解析数据体。
pub fn parse_data(body: &[u8]) -> Result<&[u8]> {
    if body.len() < 4 {
        return Err(FileCopyError::Truncated);
    }
    let length = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize;
    if length > body.len() - 4 {
        return Err(FileCopyError::Protocol(
            mirrorage_core::locale::tr("数据长度超过记录", "Data length exceeds record").into(),
        ));
    }
    Ok(&body[4..4 + length])
}

/// 压缩数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressedData<'a> {
    /// 解压后大小。
    pub uncompressed_size: u32,
    /// 压缩数据。
    pub data: &'a [u8],
}

/// 连续 FileCopy 压缩块解码器。
#[derive(Default)]
pub struct FileInflater(Option<crate::decode::ZlibStream>);

impl FileInflater {
    /// 解压一个 FileCopy 数据块。
    pub fn infl(&mut self, packet: CompressedData<'_>, remaining: u64) -> Result<&[u8]> {
        let size = packet.uncompressed_size as usize;
        let limit = remaining.min(16 << 20) as usize;
        if size > limit {
            return Err(FileCopyError::TooLarge {
                length: size,
                limit,
            });
        }
        let data = self
            .0
            .get_or_insert_with(Default::default)
            .inflate(packet.data, size)
            .map_err(|error| FileCopyError::Protocol(error.to_string()))?;
        if data.len() != size {
            return Err(FileCopyError::Truncated);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod inflater_tests {
    use std::io::Write;

    use flate2::{Compression, write::ZlibEncoder};

    use super::{CompressedData, FileInflater};

    /// 验证连续压缩块和解压上限。
    #[test]
    fn infl_seq() {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        let mut decoder = FileInflater::default();
        let mut offset = 0;
        for data in [b"hello".as_slice(), b" world", b" again"] {
            encoder.write_all(data).unwrap();
            encoder.flush().unwrap();
            let bytes = encoder.get_ref();
            let packet = CompressedData {
                uncompressed_size: data.len() as u32,
                data: &bytes[offset..],
            };
            assert!(decoder.infl(packet, 2).is_err());
            assert_eq!(decoder.infl(packet, 40).unwrap(), data);
            offset = bytes.len();
        }
    }
}

/// 构建压缩数据消息。
pub fn compressed_data_message(
    session: u32,
    uncompressed_size: u32,
    data: &[u8],
) -> Result<Vec<u8>> {
    let length = u32::try_from(data.len()).map_err(|_| FileCopyError::TooLarge {
        length: data.len(),
        limit: u32::MAX as usize,
    })?;
    let mut message = message_header(COMMAND_COMPRESSED_DATA, session, 10 + data.len())?;
    message.extend_from_slice(&COMPRESSION_ZLIB.to_be_bytes());
    message.extend_from_slice(&uncompressed_size.to_be_bytes());
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(data);
    Ok(message)
}

/// 解析压缩数据体。
pub fn parse_compressed_data(body: &[u8]) -> Result<CompressedData<'_>> {
    if body.len() < 10 {
        return Err(FileCopyError::Truncated);
    }
    let compression = u16::from_be_bytes([body[0], body[1]]);
    if compression != COMPRESSION_ZLIB {
        return Err(FileCopyError::Protocol(mirrorage_core::loc!(
            format,
            "未知压缩方式 {compression}",
            "Unknown compression method {compression}"
        )));
    }
    let length = u32::from_be_bytes([body[6], body[7], body[8], body[9]]) as usize;
    if length > body.len() - 10 {
        return Err(FileCopyError::Protocol(
            mirrorage_core::locale::tr(
                "压缩数据长度超过记录",
                "Compressed data length exceeds record",
            )
            .into(),
        ));
    }
    Ok(CompressedData {
        uncompressed_size: u32::from_be_bytes([body[2], body[3], body[4], body[5]]),
        data: &body[10..10 + length],
    })
}

/// 构建结束消息；状态按小端写入。
pub fn end_message(session: u32, status: u32) -> Result<Vec<u8>> {
    let mut message = message_header(COMMAND_END, session, 4)?;
    message.extend_from_slice(&status.to_le_bytes());
    Ok(message)
}

/// 解析结束体。
pub fn parse_end(body: &[u8]) -> i32 {
    if body.len() < 4 {
        return 0;
    }
    i32::from_le_bytes([body[0], body[1], body[2], body[3]])
}

/// 解析接收方完成体。
pub fn parse_receiver_done(body: &[u8]) -> Result<(i16, &[u8])> {
    if body.len() < 4 {
        return Err(FileCopyError::Truncated);
    }
    let status = i16::from_be_bytes([body[0], body[1]]);
    let name_length = usize::from(u16::from_be_bytes([body[2], body[3]]));
    if name_length > body.len() - 4 {
        return Err(FileCopyError::Protocol(
            mirrorage_core::locale::tr(
                "接收结果名称超过记录",
                "Receiver result name exceeds record",
            )
            .into(),
        ));
    }
    Ok((status, &body[4..4 + name_length]))
}

/// 校验 `ext1` 扩展属性块；非 `ext1` 块直接接受。
pub fn validate_extended_attributes(block: &[u8]) -> Result<()> {
    if block.len() < 18 || &block[..4] != ATTRIBUTES_MAGIC {
        return Ok(());
    }
    let block_length = usize::from(u16::from_be_bytes([block[8], block[9]]));
    if block_length < 18 || block_length > block.len() {
        return Err(FileCopyError::Protocol(mirrorage_core::loc!(
            format,
            "扩展属性块长度 {block_length} 非法",
            "Invalid extended attribute block length {block_length}"
        )));
    }
    let table = &block[10..block_length];
    if table.len() < 8 {
        return Err(FileCopyError::Protocol(
            mirrorage_core::locale::tr("扩展属性表过短", "Extended attribute table too short")
                .into(),
        ));
    }
    let count = u32::from_be_bytes([table[4], table[5], table[6], table[7]]) as usize;
    if count > (table.len() - 8) / 8 {
        return Err(FileCopyError::Protocol(mirrorage_core::loc!(
            format,
            "{count} 个扩展属性无法放入 {} 字节",
            "{count} extended attributes cannot fit in {} bytes",
            table.len()
        )));
    }
    let mut data = &table[8 + 8 * count..];
    for index in 0..count {
        let name_length = u32::from_be_bytes(
            table[8 + 8 * index..12 + 8 * index]
                .try_into()
                .expect("name"),
        ) as usize;
        let value_length = u32::from_be_bytes(
            table[12 + 8 * index..16 + 8 * index]
                .try_into()
                .expect("value"),
        ) as usize;
        if name_length == 0 || name_length > data.len() || value_length > data.len() - name_length {
            return Err(FileCopyError::Protocol(mirrorage_core::loc!(
                format,
                "扩展属性 {index} 超出 {len} 字节",
                "Extended attribute {index} exceeds {len} bytes",
                len = data.len()
            )));
        }
        data = &data[name_length + value_length..];
    }
    Ok(())
}

/// POSIX 文件类型位。
pub const MODE_TYPE_MASK: u16 = 0o170000;
/// 普通文件类型位。
pub const MODE_TYPE_FILE: u16 = 0o100000;
/// 目录类型位。
pub const MODE_TYPE_FOLDER: u16 = 0o040000;
/// 符号链接类型位。
pub const MODE_TYPE_LINK: u16 = 0o120000;
/// setuid 位。
pub const MODE_SETUID: u16 = 0o4000;
/// setgid 位。
pub const MODE_SETGID: u16 = 0o2000;
/// sticky 位。
pub const MODE_STICKY: u16 = 0o1000;

/// 由权限位与物品类型组成 POSIX 模式。
pub fn posix_mode(permissions: u16, item_type: u8) -> u16 {
    let kind = match item_type {
        ITEM_TYPE_FOLDER => MODE_TYPE_FOLDER,
        ITEM_TYPE_LINK => MODE_TYPE_LINK,
        _ => MODE_TYPE_FILE,
    };
    (permissions & 0o777) | kind
}

/// 由 POSIX 模式读取物品类型。
pub fn item_type_from_mode(mode: u16) -> u8 {
    match mode & MODE_TYPE_MASK {
        MODE_TYPE_FOLDER => ITEM_TYPE_FOLDER,
        MODE_TYPE_LINK => ITEM_TYPE_LINK,
        _ => ITEM_TYPE_FILE,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{
        COMMAND_START_SEND, FileCopyError, ITEM_TYPE_FILE, ITEM_TYPE_LINK, ItemTotals,
        MESSAGE_TYPE, MacDate, WireItem, compressed_data_message, data_message, end_message,
        item_info_message, new_item_message, parse_compressed_data, parse_data, parse_end,
        parse_item_info, parse_new_item, parse_receiver_done, parse_start, posix_mode,
        read_message, session_state_message, start_message, validate_extended_attributes,
    };

    /// 开始消息的头部、标志与路径。
    #[test]
    fn builds_start_message() {
        let message = start_message(COMMAND_START_SEND, 7, 1, "/tmp/a").expect("start");
        assert_eq!(message[0], MESSAGE_TYPE);
        assert_eq!(
            u32::from_be_bytes([message[2], message[3], message[4], message[5]]),
            8 + 10 + 6 + 1
        );
        assert_eq!(u16::from_be_bytes([message[6], message[7]]), 1);
        assert_eq!(
            u16::from_be_bytes([message[8], message[9]]),
            COMMAND_START_SEND
        );
        assert_eq!(
            u32::from_be_bytes([message[10], message[11], message[12], message[13]]),
            7
        );
        let (flags, path) = parse_start(&message[14..]).expect("parse start");
        assert_eq!(flags, 1);
        assert_eq!(path, b"/tmp/a");
    }

    /// 物品统计往返。
    #[test]
    fn round_trips_item_info() {
        let totals = ItemTotals {
            single_file: true,
            logical: 100,
            physical: 4096,
            files: 1,
            folders: 0,
        };
        let message = item_info_message(9, &totals).expect("message");
        let parsed = parse_item_info(&message[14..]).expect("parse");
        assert_eq!(parsed, totals);
    }

    /// 普通文件记录往返。
    #[test]
    fn round_trips_file_item() {
        let mut item = WireItem::new(ITEM_TYPE_FILE, b"hello.txt".to_vec());
        item.data_size = 5;
        item.mode = posix_mode(0o644, ITEM_TYPE_FILE);
        item.created = MacDate::from_unix(0, 0);
        item.modified = MacDate::from_unix(1_700_000_000, 500_000_000);
        item.text_encoding = 0x8000_0600;
        let message = new_item_message(11, &item).expect("message");
        let parsed = parse_new_item(&message[14..]).expect("parse");
        assert_eq!(parsed, item);
    }

    /// 符号链接记录往返。
    #[test]
    fn round_trips_link_item() {
        let mut item = WireItem::new(ITEM_TYPE_LINK, b"link".to_vec());
        item.link_target = b"target.txt".to_vec();
        item.data_size = item.link_target.len() as u64;
        let message = new_item_message(12, &item).expect("message");
        let parsed = parse_new_item(&message[14..]).expect("parse");
        assert_eq!(parsed, item);
    }

    /// 数据与压缩数据往返。
    #[test]
    fn round_trips_data() {
        let message = data_message(13, b"payload").expect("data");
        assert_eq!(parse_data(&message[14..]).expect("parse"), b"payload");
        let message = compressed_data_message(13, 7, b"zipped").expect("compressed");
        let parsed = parse_compressed_data(&message[14..]).expect("parse");
        assert_eq!(parsed.uncompressed_size, 7);
        assert_eq!(parsed.data, b"zipped");
    }

    /// 结束状态按小端解析。
    #[test]
    fn end_status_is_little_endian() {
        let message = end_message(14, 1).expect("end");
        assert_eq!(&message[14..18], &[1, 0, 0, 0]);
        assert_eq!(parse_end(&message[14..]), 1);
    }

    /// 接收方完成体。
    #[test]
    fn parses_receiver_done() {
        let mut body = vec![0, 0, 0, 5];
        body.extend_from_slice(b"a.txt");
        let (status, name) = parse_receiver_done(&body).expect("parse");
        assert_eq!(status, 0);
        assert_eq!(name, b"a.txt");
    }

    /// Mac 日期往返与 1904 前归零。
    #[test]
    fn round_trips_mac_date() {
        let date = MacDate::from_unix(0, 0);
        let (seconds, nanos) = date.to_unix().expect("date");
        assert_eq!(seconds, 0);
        assert_eq!(nanos, 0);
        assert_eq!(MacDate::from_unix(-2_100_000_000, 0), MacDate::ZERO);
    }

    /// 扩展属性校验。
    #[test]
    fn validates_extended_attributes() {
        let mut block = vec![0_u8; 33];
        block[..4].copy_from_slice(b"ext1");
        block[8..10].copy_from_slice(&33_u16.to_be_bytes());
        block[14..18].copy_from_slice(&1_u32.to_be_bytes());
        block[18..22].copy_from_slice(&4_u32.to_be_bytes());
        block[22..26].copy_from_slice(&3_u32.to_be_bytes());
        block[26..].copy_from_slice(b"nameabc");
        validate_extended_attributes(&block).expect("valid");
    }

    /// 超长名称被拒绝。
    #[test]
    fn rejects_oversized_item() {
        let item = WireItem::new(ITEM_TYPE_FILE, vec![b'a'; 70_000]);
        let error = new_item_message(1, &item).expect_err("must reject");
        assert!(matches!(error, FileCopyError::TooLarge { .. }));
    }

    /// 消息读取与头部校验。
    #[test]
    fn reads_message_from_stream() {
        let message = session_state_message(4, 3).expect("state");
        let mut cursor = Cursor::new(message);
        let parsed = read_message(&mut cursor).expect("read");
        assert_eq!(parsed.command, 4);
        assert_eq!(parsed.session, 3);
        assert!(parsed.body.is_empty());
    }
}
