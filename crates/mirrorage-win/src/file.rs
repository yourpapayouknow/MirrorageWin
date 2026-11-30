//! 本地文件发布。

use std::{
    fs::{FileTimes, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::Path,
};
use windows::{
    Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES, MoveFileW},
    core::PCWSTR,
};

use crate::error::Result;

/// 保存目录时间。
pub fn dir_tms(path: &Path, times: FileTimes) -> std::io::Result<()> {
    OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)?
        .set_times(times)
}

/// 将文件移到未占用的位置。
pub fn mv_new(source: &Path, destination: &Path) -> Result<()> {
    let source = source
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    unsafe { MoveFileW(PCWSTR(source.as_ptr()), PCWSTR(destination.as_ptr()))? };
    Ok(())
}
