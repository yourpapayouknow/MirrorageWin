# Mirrorage

Mirrorage 是 Windows x64 原生远程桌面客户端，支持 Windows RDP 与 macOS 屏幕共享。GUI 启动 Rust 后端。RDP 使用 D3D11 硬件解码，可协商可靠 UDP。macOS 高性能串流使用 HEVC 硬解、原生 DXGI 呈现和系统音频。

## 构建

需要 PowerShell 7、Visual Studio 2022 x64 C++ 工具、Windows SDK、CMake 3.25 或更高版本、Git 和 Rustup。项目通过 `rust-toolchain.toml` 固定 Rust 版本。GUI 依赖的源码随仓库提供。

在加载 MSVC x64 环境的 PowerShell 7 中，从仓库根目录运行。

```powershell
cargo build --release --locked -p mirrorage-cli
cmake -S gui -B build/gui -G "Visual Studio 17 2022" -A x64
cmake --build build/gui --config Release
```

将 `target/release/mirrorage.exe` 和 `build/gui/Release/mirrorage-gui.exe` 放在同一目录即可启动 GUI。第一次连接使用自签名证书的 RDP 主机时，核对弹窗中的 SHA-256 指纹，再选择是否信任。

macOS 高性能串流另需桥接 DLL 和同一构建的 FFmpeg 运行库。参见 [D3D11 桥接构建](windows/nvdec/BUILD.md)。

## 提交检查

```powershell
cargo fmt --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
ctest --test-dir build/gui -C Release --output-on-failure
```

`gui/` 是原生界面，`cli/mirrorage/` 是 Rust 会话入口，`crates/` 包含协议、媒体与 Windows 平台代码，`windows/` 保存原生解码桥接和 FFmpeg 兼容补丁。

依赖版本与来源见 [NOTICE.md](NOTICE.md)。
