//! 会话参数。

use std::time::Duration;

use mirrorage_protocol::{
    AuthMode, Credentials, Dialect, Encoding, HandshakeOptions, SUPPORTED_ENCODINGS, VirtualDisplay,
};

/// 会话选择策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionChoice {
    /// 分享控制台。
    #[default]
    ShareConsole,
    /// 创建独立会话。
    OwnSession,
    /// 取消连接。
    Cancel,
}

/// RFB 会话参数。
#[derive(Clone)]
pub struct SessionOptions {
    /// 主机名或地址。
    pub host: String,
    /// 端口。
    pub port: u16,
    /// 认证模式。
    pub auth: AuthMode,
    /// 凭据。
    pub credentials: Credentials,
    /// 已信任的服务器指纹。
    pub trusted_fingerprint: Option<[u8; 32]>,
    /// 允许无法验证服务器身份的登录方式。
    pub allow_unverified: bool,
    /// 首次连接时信任并保存服务器指纹。
    pub trust_new: bool,
    /// RFB 共享标志。
    pub shared: bool,
    /// 客户端名称。
    pub client_name: String,
    /// 连接超时。
    pub connect_timeout: Duration,
    /// 握手读超时。
    pub handshake_timeout: Duration,
    /// 写超时。
    pub write_timeout: Duration,
    /// 会话读超时；`None` 表示阻塞等待。
    pub read_timeout: Option<Duration>,
    /// 请求的编码顺序。
    pub encodings: Vec<Encoding>,
    /// 每次更新后自动请求下一次增量刷新。
    pub auto_refresh: bool,
    /// 把帧缓冲脏区像素附带为事件（标准画面兜底）。
    pub mirror_frames: bool,
    /// 只观察，不发送控制输入。
    pub observe: bool,
    /// 启用 Apple 剪贴板自动同步。
    pub clipboard: bool,
    /// 请求的虚拟显示器；`None` 使用本机显示。
    pub display: Option<VirtualDisplay>,
    /// 会话选择策略。
    pub session_choice: SessionChoice,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 5900,
            auth: AuthMode::None,
            credentials: Credentials::new("", ""),
            trusted_fingerprint: None,
            allow_unverified: false,
            trust_new: false,
            shared: true,
            client_name: "Mirrorage".into(),
            connect_timeout: Duration::from_secs(10),
            handshake_timeout: Duration::from_secs(30),
            write_timeout: Duration::from_secs(10),
            read_timeout: None,
            encodings: SUPPORTED_ENCODINGS.to_vec(),
            auto_refresh: true,
            mirror_frames: false,
            observe: false,
            clipboard: false,
            display: None,
            session_choice: SessionChoice::ShareConsole,
        }
    }
}

impl SessionOptions {
    /// 校验参数。
    pub fn validate(&self) -> Result<(), String> {
        if self.host.is_empty() {
            return Err(mirrorage_core::locale::tr("主机不能为空", "Host cannot be empty").into());
        }
        if self.port == 0 {
            return Err(mirrorage_core::locale::tr("端口不能为 0", "Port cannot be 0").into());
        }
        if self.encodings.is_empty() {
            return Err(mirrorage_core::locale::tr(
                "编码列表不能为空",
                "Encoding list cannot be empty",
            )
            .into());
        }
        match self.auth {
            AuthMode::Account => self
                .credentials
                .validate_apple()
                .map_err(|error| error.to_string())?,
            AuthMode::VncPassword | AuthMode::None => {}
        }
        Ok(())
    }

    /// 转为握手参数。
    pub fn handshake_options(&self) -> HandshakeOptions {
        HandshakeOptions {
            mode: self.auth,
            credentials: self.credentials.clone(),
            client_name: self.client_name.clone(),
            shared: self.shared,
            trusted_fingerprint: self.trusted_fingerprint,
            allow_unverified: self.allow_unverified,
            trust_new: self.trust_new,
        }
    }

    /// 根据方言选择编码顺序。
    pub fn encodings_for(&self, dialect: Dialect) -> Vec<Encoding> {
        if dialect == Dialect::Apple {
            self.encodings.clone()
        } else {
            self.encodings
                .iter()
                .copied()
                .filter(|encoding| {
                    !matches!(
                        encoding.0,
                        1000..=1002 | 1010..=1011 | 1100..=1110
                    )
                })
                .collect()
        }
    }
}
