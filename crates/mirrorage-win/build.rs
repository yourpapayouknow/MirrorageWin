//! 在构建阶段编译 RDP AVC444 的 D3D11 着色器。

#![allow(unsafe_code)]

use std::{env, fs, io, path::PathBuf};

use windows::Win32::Graphics::Direct3D::{Fxc::D3DCompile, ID3DBlob};
use windows::core::s;

/// 编译四个入口并将字节码写入 Cargo 输出目录。
fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=src/rdp444.hlsl");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let source = include_bytes!("src/rdp444.hlsl");
    for (file, entry, target) in [
        ("vertex.cso", s!("vertex"), s!("vs_5_0")),
        ("main.cso", s!("mainView"), s!("ps_5_0")),
        ("aux-v1.cso", s!("auxV1"), s!("ps_5_0")),
        ("aux-v2.cso", s!("auxV2"), s!("ps_5_0")),
    ] {
        let mut compiled = None;
        let mut details = None;
        // SAFETY: 源码、字符串和输出槽在调用期间有效。
        unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                s!("rdp444.hlsl"),
                None,
                None,
                entry,
                target,
                0,
                0,
                &mut compiled,
                Some(&mut details),
            )
        }
        .map_err(|error| {
            let details = details
                .as_ref()
                .map(|output| String::from_utf8_lossy(bytes(output)));
            io::Error::other(format!("{file}: {error} {}", details.unwrap_or_default()))
        })?;
        let compiled = compiled.ok_or_else(|| io::Error::other(format!("{file}: empty output")))?;
        fs::write(out.join(file), bytes(&compiled))?;
    }
    Ok(())
}

/// 在编译器对象有效期内读取输出字节。
fn bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: 字节切片借用持有编译器缓冲区的 COM 对象。
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}
