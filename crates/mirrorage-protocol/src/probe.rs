//! RFB 服务器探测：版本、安全类型与认证能力。

use std::io::{Read, Write};

use crate::handshake::{HandshakeResult, ProtocolVersion, probe_security_types};
use crate::security::SecurityType;

/// 账号密码登录可用的安全类型（Apple 账号登录）。
const ACCOUNT_METHODS: &[SecurityType] = &[
    SecurityType::APPLE_DH,
    SecurityType::APPLE_RSA,
    SecurityType::APPLE_SRP,
    SecurityType::KERBEROS,
];

/// VNC 密码可用的安全类型。
const PASSWORD_METHODS: &[SecurityType] = &[SecurityType::VNC_PASSWORD];

/// 无认证可用的安全类型。
const NO_PASSWORD_METHODS: &[SecurityType] = &[SecurityType::NONE];

/// 探测报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    /// 协商后的协议版本。
    pub version: ProtocolVersion,
    /// 服务器提供的安全类型。
    pub security_types: Vec<SecurityType>,
    /// 支持账号密码登录。
    pub supports_account: bool,
    /// 支持 VNC 密码。
    pub supports_vnc_password: bool,
    /// 支持无认证。
    pub supports_no_password: bool,
    /// 支持请求控制授权。
    pub supports_control: bool,
    /// 支持请求观察授权。
    pub supports_observe: bool,
}

/// 探测服务器，不进行认证。
pub fn probe<S: Read + Write>(stream: &mut S) -> HandshakeResult<ProbeReport> {
    let info = probe_security_types(stream)?;
    let security_types = info.security_types;
    let offers =
        |methods: &[SecurityType]| methods.iter().any(|method| security_types.contains(method));
    Ok(ProbeReport {
        version: info.version,
        supports_account: offers(ACCOUNT_METHODS),
        supports_vnc_password: offers(PASSWORD_METHODS),
        supports_no_password: offers(NO_PASSWORD_METHODS),
        supports_control: security_types.contains(&SecurityType::ASK_CONTROL),
        supports_observe: security_types.contains(&SecurityType::ASK_OBSERVE),
        security_types,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    use super::{ProbeReport, probe};

    /// 启动一次性模拟服务器并探测。
    fn probe_with(handler: impl FnOnce(TcpStream) + Send + 'static) -> ProbeReport {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            handler(stream);
        });
        let mut client = TcpStream::connect(address).expect("connect");
        let report = probe(&mut client).expect("probe");
        drop(client);
        server.join().expect("join");
        report
    }

    /// 读取客户端 12 字节版本。
    fn read_version(stream: &mut TcpStream) {
        let mut version = [0_u8; 12];
        stream.read_exact(&mut version).expect("version");
        assert!(version.starts_with(b"RFB 003."));
    }

    /// 3.3 服务器返回单个安全类型。
    #[test]
    fn reads_33_security_type() {
        let report = probe_with(|mut stream| {
            stream.write_all(b"RFB 003.003\n").expect("banner");
            read_version(&mut stream);
            stream
                .write_all(&1_u32.to_be_bytes())
                .expect("security type");
        });
        assert_eq!(report.version.minor, 3);
        assert!(report.supports_no_password);
        assert!(!report.supports_account);
    }

    /// 账号认证类型被识别。
    #[test]
    fn detects_account_methods() {
        let report = probe_with(|mut stream| {
            stream.write_all(b"RFB 003.008\n").expect("banner");
            read_version(&mut stream);
            stream.write_all(&[2, 33, 36]).expect("types");
        });
        assert!(report.supports_account);
        assert!(!report.supports_vnc_password);
        assert!(!report.supports_no_password);
    }

    /// 控制与观察授权类型被识别。
    #[test]
    fn detects_permission_methods() {
        let report = probe_with(|mut stream| {
            stream.write_all(b"RFB 003.008\n").expect("banner");
            read_version(&mut stream);
            stream.write_all(&[2, 31, 32]).expect("types");
        });
        assert!(report.supports_observe);
        assert!(report.supports_control);
        assert!(!report.supports_account);
    }
}
