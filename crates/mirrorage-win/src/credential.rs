//! Windows 凭据管理器：服务器密码的保存、读取与删除。

use std::ffi::c_void;

use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::error::{Result, WinError};

/// 凭据目标前缀。
const TARGET_PREFIX: &str = "Mirrorage";

/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`（1168）`.
const NOT_FOUND_HRESULT: i32 = 0x8007_0490_u32 as i32;

/// 把字符串转换为 NUL 结尾的 UTF-16。
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 生成凭据目标名。
fn target(host: &str, port: u16) -> String {
    format!("{TARGET_PREFIX}/{host}:{port}")
}

/// 保存服务器密码。
pub fn save_password(host: &str, port: u16, password: &str) -> Result<()> {
    let target = wide(&target(host, port));
    let mut blob: Vec<u16> = password.encode_utf16().collect();
    let size = u32::try_from(blob.len() * 2).map_err(|_| {
        WinError::InvalidArgument(mirrorage_core::locale::tr("密码过长", "Password too long"))
    })?;
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr().cast_mut()),
        CredentialBlobSize: size,
        CredentialBlob: blob.as_mut_ptr().cast(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }?;
    Ok(())
}

/// 读取服务器密码；不存在时返回 `None`。
pub fn load_password(host: &str, port: u16) -> Result<Option<String>> {
    let target = wide(&target(host, port));
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    match unsafe {
        CredReadW(
            PCWSTR(target.as_ptr()),
            CRED_TYPE_GENERIC,
            None,
            &mut credential,
        )
    } {
        Ok(()) => {
            let text = unsafe {
                let credential = &*credential;
                let bytes = std::slice::from_raw_parts(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                );
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|chunk| u16::from_ne_bytes(*chunk))
                    .collect();
                CredFree(credential as *const CREDENTIALW as *const c_void);
                String::from_utf16_lossy(&units)
            };
            Ok(Some(text))
        }
        Err(error) if error.code().0 == NOT_FOUND_HRESULT => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// 删除服务器密码；不存在时视为成功。
pub fn forget_password(host: &str, port: u16) -> Result<()> {
    let target = wide(&target(host, port));
    match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(error) if error.code().0 == NOT_FOUND_HRESULT => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{forget_password, load_password, save_password};

    /// 保存、读取并删除测试凭据。
    #[test]
    fn round_trips_password() {
        let host = format!("test-{}", std::process::id());
        save_password(&host, 5900, "secret").expect("保存");
        assert_eq!(
            load_password(&host, 5900).expect("读取").as_deref(),
            Some("secret")
        );
        forget_password(&host, 5900).expect("删除");
        assert_eq!(load_password(&host, 5900).expect("读取"), None);
    }
}
