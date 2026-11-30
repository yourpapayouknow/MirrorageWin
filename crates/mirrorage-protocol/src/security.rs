//! RFB 安全类型编号与名称。

use std::fmt;

/// RFB 安全类型；保留未知编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SecurityType(pub u32);

impl SecurityType {
    /// 无认证。
    pub const NONE: Self = Self(1);
    /// 经典 VNC 密码。
    pub const VNC_PASSWORD: Self = Self(2);
    /// RSA-AES。
    pub const RSA_AES: Self = Self(5);
    /// 未加密 RSA-AES。
    pub const RSA_AES_UNENCRYPTED: Self = Self(6);
    /// VeNCrypt。
    pub const VENCRYPT: Self = Self(19);
    /// Apple Diffie-Hellman 登录。
    pub const APPLE_DH: Self = Self(30);
    /// Apple 请求观察授权。
    pub const ASK_OBSERVE: Self = Self(31);
    /// Apple 请求控制授权。
    pub const ASK_CONTROL: Self = Self(32);
    /// Apple RSA1/SRP 登录。
    pub const APPLE_RSA: Self = Self(33);
    /// Apple PSK。
    pub const APPLE_PSK: Self = Self(34);
    /// Kerberos。
    pub const KERBEROS: Self = Self(35);
    /// Apple 直接 SRP 登录。
    pub const APPLE_SRP: Self = Self(36);
    /// RSA-AES 256。
    pub const RSA_AES_256: Self = Self(129);
    /// 未加密 RSA-AES 256。
    pub const RSA_AES_256_UNENCRYPTED: Self = Self(130);
    /// 明文用户名密码。
    pub const PLAIN: Self = Self(256);
    /// TLS 无认证。
    pub const TLS_NONE: Self = Self(257);
    /// TLS + VNC 密码。
    pub const TLS_VNC: Self = Self(258);
    /// TLS + 明文登录。
    pub const TLS_PLAIN: Self = Self(259);
    /// X509 无认证。
    pub const X509_NONE: Self = Self(260);
    /// X509 + VNC 密码。
    pub const X509_VNC: Self = Self(261);
    /// X509 + 明文登录。
    pub const X509_PLAIN: Self = Self(262);

    /// 线格式编号。
    pub const fn code(self) -> u32 {
        self.0
    }

    /// 类型名称。
    pub const fn name(self) -> &'static str {
        match self.0 {
            1 => "none",
            2 => "vnc-password",
            5 => "rsa-aes",
            6 => "rsa-aes-unencrypted",
            19 => "vencrypt",
            30 => "apple-dh",
            31 => "ask-observe",
            32 => "ask-control",
            33 => "apple-rsa-srp",
            34 => "apple-psk",
            35 => "kerberos",
            36 => "apple-srp",
            129 => "rsa-aes-256",
            130 => "rsa-aes-256-unencrypted",
            256 => "plain",
            257 => "tls-none",
            258 => "tls-vnc",
            259 => "tls-plain",
            260 => "x509-none",
            261 => "x509-vnc",
            262 => "x509-plain",
            _ => "unknown",
        }
    }
}

impl fmt::Display for SecurityType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.name() == "unknown" {
            write!(formatter, "security({})", self.0)
        } else {
            write!(formatter, "{}({})", self.name(), self.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SecurityType;

    #[test]
    fn names_known_types_and_displays_unknown() {
        assert_eq!(SecurityType::APPLE_RSA.name(), "apple-rsa-srp");
        assert_eq!(SecurityType::APPLE_RSA.to_string(), "apple-rsa-srp(33)");
        assert_eq!(SecurityType(9999).to_string(), "security(9999)");
    }
}
