//! RFB 版本协商、安全类型选择、认证分派与 ServerInit 解析。

use std::fmt;
use std::io::{Read, Write};

use mirrorage_core::wire::{Reader, read_exact_vec, read_u8, read_u32_be};

use crate::auth::{
    AuthError, AuthOutcome, Credentials, authenticate_apple_dh, authenticate_apple_rsa_plain,
    authenticate_apple_rsa_srp, authenticate_apple_srp, authenticate_none, authenticate_vnc,
    fingerprint_hex,
};
use crate::pixel_format::PixelFormat;
use crate::security::SecurityType;
use crate::text::decode_desktop_name;

const MAX_NAME_LENGTH: usize = 1 << 20;
const MAX_REASON_LENGTH: usize = 1 << 16;
const APPLE_EXTENSION: u8 = 0xc0;

/// 握手错误。
#[derive(Debug, thiserror::Error)]
pub enum HandshakeError {
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] std::io::Error),
    /// 协议字段非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("协议错误: ", "Protocol error: "))]
    Protocol(String),
    /// 安全类型尚未实现。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("不支持: ", "Unsupported: "))]
    Unsupported(String),
    /// 服务器未提供可用安全类型。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("服务器未提供可用安全类型；服务器提供 ", "Server offered no usable security type; offered "))]
    NoSupportedSecurity(String),
    /// 认证失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("认证失败: ", "Authentication failed: "))]
    Authentication(#[from] AuthError),
    /// 服务器指纹未知。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("服务器身份未验证：指纹 ", "Server identity unverified: fingerprint "))]
    FingerprintUnknown(String),
    /// 服务器指纹与信任值不匹配。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("服务器指纹与信任值不匹配", "Server fingerprint does not match trusted value"))]
    FingerprintMismatch,
    /// 安全类型无法验证服务器身份。
    #[error("{_mrg_l0}{0}{_mrg_l1}", _mrg_l0 = mirrorage_core::locale::tr("安全类型 ", "Security type "), _mrg_l1 = mirrorage_core::locale::tr(" 不能验证服务器身份；需要显式允许", " cannot authenticate the server; explicit permission required"))]
    Unverified(SecurityType),
}

impl From<mirrorage_core::Error> for HandshakeError {
    fn from(error: mirrorage_core::Error) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// 认证模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// Apple/macOS 账号密码。
    Account,
    /// 经典 VNC 密码。
    VncPassword,
    /// 不认证。
    None,
}

/// 握手参数。
#[derive(Clone)]
pub struct HandshakeOptions {
    /// 认证模式。
    pub mode: AuthMode,
    /// 账号或 VNC 凭据。
    pub credentials: Credentials,
    /// Apple 客户端名称；观察/控制授权模式使用。
    pub client_name: String,
    /// RFB 共享标志。
    pub shared: bool,
    /// 已信任的服务器 RSA 指纹。
    pub trusted_fingerprint: Option<[u8; 32]>,
    /// 允许无法验证服务器身份的登录方式。
    pub allow_unverified: bool,
    /// 首次连接时信任未知服务器指纹；调用方负责保存。
    pub trust_new: bool,
}

/// RFB 协议版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolVersion {
    /// 主版本。
    pub major: u16,
    /// 次版本。
    pub minor: u16,
}

impl ProtocolVersion {
    /// 构造版本。
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Apple 扩展版本。
    const fn apple(self) -> bool {
        self.major == 3 && (self.minor == 889 || self.minor == 888)
    }
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:03}.{:03}", self.major, self.minor)
    }
}

/// 协议方言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// 标准 RFB。
    Standard,
    /// Apple 扩展 RFB。
    Apple,
}

/// 服务器信息。
#[derive(Debug, Clone)]
pub struct ServerInfo {
    /// 协商后的客户端版本。
    pub version: ProtocolVersion,
    /// 协议方言。
    pub dialect: Dialect,
    /// 服务器提供的安全类型。
    pub security_types: Vec<SecurityType>,
    /// 选中的安全类型。
    pub security_type: SecurityType,
    /// 桌面名称。
    pub name: String,
    /// 桌面宽度。
    pub width: u32,
    /// 桌面高度。
    pub height: u32,
    /// 服务器像素格式。
    pub pixel_format: PixelFormat,
    /// Apple 扩展标志。
    pub flags: u32,
    /// Apple 扩展命令位图。
    pub commands: [u8; 16],
    /// 是否为 Apple 扩展 ServerInit。
    pub extended: bool,
}

impl ServerInfo {
    /// 服务器命令位图判定。
    pub fn accepts(&self, message_type: u8) -> bool {
        let index = usize::from(message_type) / 8;
        self.extended
            && self
                .commands
                .get(index)
                .is_some_and(|byte| byte & (0x80 >> (message_type % 8)) != 0)
    }
}

/// 握手结果。
#[derive(Debug)]
pub struct HandshakeOutcome {
    /// 服务器信息。
    pub info: ServerInfo,
    /// 认证结果。
    pub auth: AuthOutcome,
}

/// 握手结果类型。
pub type HandshakeResult<T> = std::result::Result<T, HandshakeError>;

/// 完成版本协商、认证与 ClientInit/ServerInit。
pub fn handshake<S: Read + Write>(
    stream: &mut S,
    options: &HandshakeOptions,
) -> HandshakeResult<HandshakeOutcome> {
    let banner = read_exact_vec(stream, 12)?;
    let server_version = parse_banner(&banner)?;
    let (client_version, dialect) = negotiate_version(server_version);
    stream.write_all(format!("RFB {client_version}\n").as_bytes())?;
    stream.flush()?;

    let security_types = read_security_types(stream, client_version)?;
    let security_type = choose_security_type(options.mode, dialect, &security_types)?;
    if client_version.minor != 3
        && !matches!(
            security_type,
            SecurityType::APPLE_RSA | SecurityType::APPLE_SRP
        )
    {
        let code = u8::try_from(security_type.code())
            .map_err(|_| HandshakeError::Unsupported(security_type.to_string()))?;
        stream.write_all(&[code])?;
        stream.flush()?;
    }

    let auth = authenticate(stream, security_type, &security_types, options)?;
    verify_fingerprint(security_type, auth, options)?;
    read_security_result(stream, client_version, security_type)?;

    let client_init = if dialect == Dialect::Apple {
        APPLE_EXTENSION | u8::from(options.shared)
    } else {
        u8::from(options.shared)
    };
    stream.write_all(&[client_init])?;
    stream.flush()?;

    let mut info = read_server_init(stream, client_version, dialect)?;
    info.security_types = security_types;
    info.security_type = security_type;
    Ok(HandshakeOutcome { info, auth })
}

/// 探测阶段得到的协商版本与安全类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeInfo {
    /// 客户端协商后的版本。
    pub version: ProtocolVersion,
    /// 服务器提供的安全类型。
    pub security_types: Vec<SecurityType>,
}

/// 只完成版本协商与安全类型读取，不选择认证方式。
pub fn probe_security_types<S: Read + Write>(stream: &mut S) -> HandshakeResult<ProbeInfo> {
    let banner = read_exact_vec(stream, 12)?;
    let server_version = parse_banner(&banner)?;
    let (client_version, _dialect) = negotiate_version(server_version);
    stream.write_all(format!("RFB {client_version}\n").as_bytes())?;
    stream.flush()?;
    let security_types = read_security_types(stream, client_version)?;
    Ok(ProbeInfo {
        version: client_version,
        security_types,
    })
}

/// 解析 12 字节服务器横幅。
fn parse_banner(banner: &[u8]) -> HandshakeResult<ProtocolVersion> {
    if banner.len() != 12 || &banner[..4] != b"RFB " || banner[7] != b'.' || banner[11] != b'\n' {
        return Err(HandshakeError::Protocol(mirrorage_core::loc!(
            format,
            "服务器横幅不是 RFB: {:?}",
            "Server banner is not RFB: {:?}",
            String::from_utf8_lossy(banner)
        )));
    }
    let major = parse_digits(&banner[4..7])?;
    let minor = parse_digits(&banner[8..11])?;
    Ok(ProtocolVersion::new(major, minor))
}

/// 解析三位十进制版本号。
fn parse_digits(bytes: &[u8]) -> HandshakeResult<u16> {
    if bytes.len() != 3 || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(HandshakeError::Protocol(
            mirrorage_core::locale::tr("RFB 版本号不是三位数字", "RFB version is not three digits")
                .into(),
        ));
    }
    Ok(u16::from(bytes[0] - b'0') * 100
        + u16::from(bytes[1] - b'0') * 10
        + u16::from(bytes[2] - b'0'))
}

/// 选择客户端版本与方言。
fn negotiate_version(server: ProtocolVersion) -> (ProtocolVersion, Dialect) {
    if server.apple() {
        (ProtocolVersion::new(3, 889), Dialect::Apple)
    } else if server.major > 3 || server.minor >= 8 {
        (ProtocolVersion::new(3, 8), Dialect::Standard)
    } else if server.minor >= 7 {
        (ProtocolVersion::new(3, 7), Dialect::Standard)
    } else {
        (ProtocolVersion::new(3, 3), Dialect::Standard)
    }
}

/// 读取服务器安全类型。
fn read_security_types<S: Read>(
    stream: &mut S,
    version: ProtocolVersion,
) -> HandshakeResult<Vec<SecurityType>> {
    if version.minor == 3 {
        let code = read_u32_be(stream)?;
        if code == 0 {
            return Err(HandshakeError::Protocol(mirrorage_core::loc!(
                format,
                "服务器拒绝连接: {}",
                "Server rejected connection: {}",
                read_reason(stream)?
            )));
        }
        return Ok(vec![SecurityType(code)]);
    }

    let count = usize::from(read_u8(stream)?);
    if count == 0 {
        return Err(HandshakeError::Protocol(mirrorage_core::loc!(
            format,
            "服务器拒绝连接: {}",
            "Server rejected connection: {}",
            read_reason(stream)?
        )));
    }
    let offered = read_exact_vec(stream, count)?;
    Ok(offered
        .into_iter()
        .map(|code| SecurityType(u32::from(code)))
        .collect())
}

/// 按认证模式选择安全类型。
fn choose_security_type(
    mode: AuthMode,
    dialect: Dialect,
    offered: &[SecurityType],
) -> HandshakeResult<SecurityType> {
    let preferred: &[SecurityType] = match mode {
        AuthMode::Account => &[
            SecurityType::APPLE_RSA,
            SecurityType::APPLE_SRP,
            SecurityType::APPLE_DH,
        ],
        AuthMode::VncPassword => &[SecurityType::VNC_PASSWORD],
        AuthMode::None => &[SecurityType::NONE],
    };

    for candidate in preferred {
        if !offered.contains(candidate) {
            continue;
        }
        if *candidate == SecurityType::APPLE_RSA
            && dialect == Dialect::Apple
            && !offered.contains(&SecurityType::APPLE_SRP)
            && !offered.contains(&SecurityType::KERBEROS)
        {
            continue;
        }
        return Ok(*candidate);
    }

    Err(HandshakeError::NoSupportedSecurity(
        offered
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    ))
}

/// 分派认证机制。
fn authenticate<S: Read + Write>(
    stream: &mut S,
    security_type: SecurityType,
    offered: &[SecurityType],
    options: &HandshakeOptions,
) -> HandshakeResult<AuthOutcome> {
    match security_type {
        SecurityType::NONE => Ok(authenticate_none()),
        SecurityType::VNC_PASSWORD => Ok(authenticate_vnc(
            stream,
            options.credentials.password().as_bytes(),
        )?),
        SecurityType::APPLE_DH => {
            options.credentials.validate_apple()?;
            Ok(authenticate_apple_dh(
                stream,
                options.credentials.username(),
                options.credentials.password(),
            )?)
        }
        SecurityType::APPLE_RSA => {
            options.credentials.validate_apple()?;
            if offered.contains(&SecurityType::APPLE_SRP) {
                Ok(authenticate_apple_rsa_srp(
                    stream,
                    options.credentials.username(),
                    options.credentials.password(),
                )?)
            } else {
                Ok(authenticate_apple_rsa_plain(
                    stream,
                    options.credentials.username(),
                    options.credentials.password(),
                )?)
            }
        }
        SecurityType::APPLE_SRP => {
            options.credentials.validate_apple()?;
            Ok(authenticate_apple_srp(
                stream,
                options.credentials.username(),
                options.credentials.password(),
            )?)
        }
        other => Err(HandshakeError::Unsupported(other.to_string())),
    }
}

/// 校验服务器指纹策略。
fn verify_fingerprint(
    security_type: SecurityType,
    auth: AuthOutcome,
    options: &HandshakeOptions,
) -> HandshakeResult<()> {
    if security_type == SecurityType::APPLE_DH && !options.allow_unverified {
        return Err(HandshakeError::Unverified(security_type));
    }
    if let Some(fingerprint) = auth.server_fingerprint {
        match options.trusted_fingerprint {
            Some(trusted) if trusted == fingerprint => {}
            Some(_) => return Err(HandshakeError::FingerprintMismatch),
            None if options.allow_unverified || options.trust_new => {}
            None => {
                return Err(HandshakeError::FingerprintUnknown(fingerprint_hex(
                    &fingerprint,
                )));
            }
        }
    }
    Ok(())
}

/// 读取安全结果。
fn read_security_result<S: Read>(
    stream: &mut S,
    version: ProtocolVersion,
    security_type: SecurityType,
) -> HandshakeResult<()> {
    if security_type == SecurityType::NONE && version.minor < 8 {
        return Ok(());
    }
    let result = read_u32_be(stream)?;
    if result == 0 {
        return Ok(());
    }
    if version.minor == 8 {
        return Err(HandshakeError::Protocol(mirrorage_core::loc!(
            format,
            "认证被拒绝（结果 {result}）: {}",
            "Authentication rejected (result {result}): {}",
            read_reason(stream)?
        )));
    }
    Err(HandshakeError::Protocol(mirrorage_core::loc!(
        format,
        "认证被拒绝（结果 {result}）",
        "Authentication rejected (result {result})"
    )))
}

/// 读取原因字符串。
fn read_reason<S: Read>(stream: &mut S) -> HandshakeResult<String> {
    let length = read_u32_be(stream)? as usize;
    if length > MAX_REASON_LENGTH {
        return Err(HandshakeError::Protocol(mirrorage_core::loc!(
            format,
            "服务器原因 {length} 字节超过 {MAX_REASON_LENGTH} 字节上限",
            "Server reason {length} bytes exceeds the {MAX_REASON_LENGTH}-byte limit"
        )));
    }
    Ok(String::from_utf8_lossy(&read_exact_vec(stream, length)?).into_owned())
}

/// 读取 ServerInit。
pub(crate) fn read_server_init<S: Read>(
    stream: &mut S,
    version: ProtocolVersion,
    dialect: Dialect,
) -> HandshakeResult<ServerInfo> {
    let header = read_exact_vec(stream, 24)?;
    let mut reader = Reader::new(&header);
    let width = u32::from(reader.u16_be()?);
    let height = u32::from(reader.u16_be()?);
    let pixel_format = PixelFormat::parse(reader.take(16)?)?;
    let name_length = reader.u32_be()? as usize;
    if name_length > MAX_NAME_LENGTH {
        return Err(HandshakeError::Protocol(mirrorage_core::loc!(
            format,
            "桌面名称 {name_length} 字节超过 {MAX_NAME_LENGTH} 字节上限",
            "Desktop name {name_length} bytes exceeds the {MAX_NAME_LENGTH}-byte limit"
        )));
    }
    let mut name_bytes = read_exact_vec(stream, name_length)?;

    let mut flags = 0;
    let mut commands = [0_u8; 16];
    let mut extended = false;
    if dialect == Dialect::Apple
        && name_bytes.len() >= 22
        && name_bytes[0] == 0
        && name_bytes[1] == 0
    {
        extended = true;
        flags = u32::from_be_bytes([name_bytes[2], name_bytes[3], name_bytes[4], name_bytes[5]]);
        commands.copy_from_slice(&name_bytes[6..22]);
        name_bytes = name_bytes[22..].to_vec();
    }

    Ok(ServerInfo {
        version,
        dialect,
        security_types: Vec::new(),
        security_type: SecurityType(0),
        name: decode_desktop_name(&name_bytes),
        width,
        height,
        pixel_format,
        flags,
        commands,
        extended,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read, Write};

    use super::{AuthMode, HandshakeError, HandshakeOptions, authenticate_apple_dh, handshake};
    use crate::auth::Credentials;
    use crate::security::SecurityType;

    struct Duplex {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Duplex {
        fn new(input: Vec<u8>) -> Self {
            Self {
                input: Cursor::new(input),
                output: Vec::new(),
            }
        }
    }

    impl Read for Duplex {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn pixel_format() -> [u8; 16] {
        [32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]
    }

    fn server_init(width: u16, height: u16, name: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&pixel_format());
        bytes.extend_from_slice(&(name.len() as u32).to_be_bytes());
        bytes.extend_from_slice(name);
        bytes
    }

    fn options(mode: AuthMode, username: &str, password: &str) -> HandshakeOptions {
        HandshakeOptions {
            mode,
            credentials: Credentials::new(username, password),
            client_name: "Mirrorage Test".into(),
            shared: true,
            trusted_fingerprint: None,
            allow_unverified: false,
            trust_new: false,
        }
    }

    #[test]
    fn negotiates_3_8_none_and_reads_server_init() {
        let mut input = Vec::new();
        input.extend_from_slice(b"RFB 003.008\n");
        input.extend_from_slice(&[1, 1]);
        input.extend_from_slice(&0_u32.to_be_bytes());
        input.extend_from_slice(&server_init(1280, 720, b"Test"));

        let mut stream = Duplex::new(input);
        let outcome = handshake(&mut stream, &options(AuthMode::None, "", "")).expect("握手");
        assert_eq!(outcome.info.version.to_string(), "003.008");
        assert_eq!(outcome.info.width, 1280);
        assert_eq!(outcome.info.height, 720);
        assert_eq!(outcome.info.name, "Test");
        assert_eq!(outcome.info.security_type, SecurityType::NONE);
        assert!(!outcome.info.extended);
        assert_eq!(
            stream.output,
            [b"RFB 003.008\n".as_slice(), &[1, 1]].concat()
        );
    }

    #[test]
    fn negotiates_3_3_vnc_without_client_type_byte() {
        let mut input = Vec::new();
        input.extend_from_slice(b"RFB 003.003\n");
        input.extend_from_slice(&2_u32.to_be_bytes());
        input.extend_from_slice(&[0x11; 16]);
        input.extend_from_slice(&0_u32.to_be_bytes());
        input.extend_from_slice(&server_init(800, 600, b"VNC"));

        let mut stream = Duplex::new(input);
        let outcome = handshake(&mut stream, &options(AuthMode::VncPassword, "", "secret"))
            .expect("VNC 握手");
        assert_eq!(outcome.info.security_type, SecurityType::VNC_PASSWORD);
        assert_eq!(stream.output.len(), 12 + 16 + 1);
        assert_ne!(&stream.output[12..28], &[0x11; 16]);
        assert_eq!(stream.output[28], 1);
    }

    #[test]
    fn parses_apple_extended_server_init_and_client_flags() {
        let mut metadata = vec![0, 0];
        metadata.extend_from_slice(&0x10_u32.to_be_bytes());
        metadata.extend_from_slice(&[0xff; 16]);
        metadata.extend_from_slice(b"Mac");

        let mut input = Vec::new();
        input.extend_from_slice(b"RFB 003.889\n");
        input.extend_from_slice(&[1, 1]);
        input.extend_from_slice(&0_u32.to_be_bytes());
        input.extend_from_slice(&server_init(1920, 1080, &metadata));

        let mut stream = Duplex::new(input);
        let outcome = handshake(&mut stream, &options(AuthMode::None, "", "")).expect("Apple 握手");
        assert_eq!(outcome.info.version.to_string(), "003.889");
        assert!(outcome.info.extended);
        assert_eq!(outcome.info.flags, 0x10);
        assert_eq!(outcome.info.commands, [0xff; 16]);
        assert_eq!(outcome.info.name, "Mac");
        assert_eq!(
            stream.output,
            [b"RFB 003.889\n".as_slice(), &[1, 0xc1]].concat()
        );
    }

    #[test]
    fn rejects_non_rfb_banner() {
        let mut stream = Duplex::new(b"HTTP/1.1 200".to_vec());
        let error =
            handshake(&mut stream, &options(AuthMode::None, "", "")).expect_err("非 RFB 必须拒绝");
        assert!(matches!(error, HandshakeError::Protocol(_)));
    }

    #[test]
    fn reports_missing_supported_security_type() {
        let mut input = Vec::new();
        input.extend_from_slice(b"RFB 003.008\n");
        input.extend_from_slice(&[1, 2]);
        let mut stream = Duplex::new(input);
        let error =
            handshake(&mut stream, &options(AuthMode::None, "", "")).expect_err("缺少安全类型");
        assert!(matches!(error, HandshakeError::NoSupportedSecurity(_)));
    }

    #[test]
    fn rejects_weak_dh_from_handshake_module() {
        let mut input = Vec::new();
        input.extend_from_slice(&2_u16.to_be_bytes());
        input.extend_from_slice(&64_u16.to_be_bytes());
        input.extend_from_slice(&[0_u8; 64]);
        input.extend_from_slice(&[0_u8; 64]);
        let mut stream = Cursor::new(input);
        let error = authenticate_apple_dh(&mut stream, "u", "p").expect_err("弱模数");
        assert!(matches!(error, crate::auth::AuthError::Protocol(_)));
    }
}
