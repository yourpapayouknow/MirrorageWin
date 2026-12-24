<div align="center">

<img src="assets/readme-badge.png" alt="MirrorageWin 项目横幅" />

# MirrorageWin

*支持 Windows RDP、macOS 屏幕共享与 Sunshine 串流的原生远程桌面客户端*

<img src="https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-Windows%20x64-blue.svg?style=flat-square" alt="平台：Windows x64" />
<img src="https://img.shields.io/badge/%E5%90%8E%E7%AB%AF-Rust-orange.svg?style=flat-square" alt="后端：Rust" />
<img src="https://img.shields.io/badge/%E7%95%8C%E9%9D%A2-iwmeiUI-green.svg?style=flat-square" alt="界面：iwmeiUI" />

</div>

---

在同一个界面里添加 RDP、Apple 屏幕共享或 Sunshine 主机。Sunshine 在 Mirrorage 内配对、读取应用和串流，其余连接沿用原后端。

*Tips：GUI也是超低占用的。*

## 功能特性

| 连接 | 主要能力 |
| --- | --- |
| Windows RDP | D3D11 硬件解码、可靠 UDP 与 TCP 回退、动态分辨率与缩放、键鼠和系统快捷键、剪贴板、麦克风与本地磁盘重定向 |
| macOS Apple VNC | Apple 高性能串流、HEVC 硬件解码、DXGI 呈现、系统音频、剪贴板与文件拖放 |
| Sunshine / 兼容服务端 | PIN 配对、应用列表、串流、每台主机独立的画质/网络/输入设置；扩展能力取决于服务端 |

## 快速开始

从 [GitHub 发布页](https://github.com/yourpapayouknow/MirrorageWin/releases/latest) 下载 Windows x64 安装包。v0.2.0 起支持 Sunshine 串流。

- **推荐：`MirrorageSetup.exe`**。双击后选择简体中文或 English、浏览安装目录。
- **`MirrorageWin.msi`**：标准 Windows Installer，支持双击安装或自动部署。与 EXE 安装的是同一个产品，任选一种。
- **`MirrorageWin.zip`**：免安装，完整解压后运行 `mirrorage-gui.exe`。Sunshine 使用同一程序，无需另装 Moonlight。

### 使用代码助手构建

将以下内容发送给代码助手。

```text
帮我安装这个仓库并打开 MirrorageWin，按 README 中的 Windows x64 步骤从源码构建。
https://github.com/yourpapayouknow/MirrorageWin
```

## 传统开始

被控电脑需要开启对应服务。Windows 开启**远程桌面**，Mac 开启**屏幕共享**。在本机的 MirrorageWin 中添加主机地址和账号，选择协议后进入桌面。

### 从源码构建

需要 Windows x64、Visual Studio 2022 C++ x64 构建工具、Windows SDK、Git for Windows、Rustup 和 CMake 3.25 或更新版本。Rust 工具链由 `rust-toolchain.toml` 固定。以下命令在能调用 Rust 和 CMake 的 Git Bash 中执行。

```bash
git clone https://github.com/yourpapayouknow/MirrorageWin.git
cd MirrorageWin

cargo build --release --locked -p mirrorage-cli
cmake -S gui -B build/gui -G "Visual Studio 17 2022" -A x64 \
  -DMRG_FFMPEG_INCLUDE_DIR=C:/sdk/mirrorage-ffmpeg/include \
  -DMRG_MEDIA_RUNTIME_DIR=C:/sdk/mirrorage-runtime
cmake --build build/gui --config Release
```

Sunshine 的 GameStream 协议由现有 Rust 后端按需加载原生模块运行；配对与目录在 GUI 内完成；构建依赖由 CMake 按固定版本获取，无需 Qt SDK。离线构建可用 `MRG_COMMON_SOURCE` 指向含子模块的协议源码，用 `MRG_WINDOWS_DEPS` 指向已解压的 Windows x64 SDK，版本见 [原生组件来源](windows/moonlight/SOURCES.txt)。

构建前先按 [FFmpeg 与 D3D11 构建说明](windows/nvdec/BUILD.md) 准备与 v0.2.0 兼容的 FFmpeg SDK（包含 HEVC RExt/AAC、H.264、HEVC、AV1 和 dav1d）。示例中 SDK 为 `C:/sdk/mirrorage-ffmpeg`，五个运行库 DLL 放在 `C:/sdk/mirrorage-runtime`，实际安装路径可自选。两个 DLL、开发头及 x64 MSVC 导入库须来自同一版本；将 x64 VC 运行库的 `msvcp140.dll`、`vcruntime140.dll`、`vcruntime140_1.dll` 放入同一运行时目录。Apple 与 Sunshine 共用的 D3D11 桥由 CMake 从当前源码编译。

```bash
mkdir -p build/run &&
cp target/release/mirrorage.exe build/gui/Release/{mirrorage-gui.exe,mirrorage-moon.dll,mirrorage-nvdec-bridge.dll,libcrypto-3-x64.dll,libssl-3-x64.dll,opus.dll} build/run/ &&
cp /c/sdk/mirrorage-runtime/{avcodec-63,avutil-61,msvcp140,vcruntime140,vcruntime140_1}.dll build/run/ &&
./build/run/mirrorage-gui.exe
```

调试安装用 `cmake --build build/gui --config Release --target native-test-package`：输出 `build/gui/Release/Mirrorage-native-test.zip`，含当前 Rust 后端与匹配的原生库，不需要 WiX 或 Inno Setup。解压到独立目录即可比较新旧版本。

### 重新打包

应用未改动时，只重打安装器。确认已验收且支持原生 Sunshine 的 GUI、两份 CLI、项目串流模块、本次构建的 D3D11 桥、许可与 `MRG_MEDIA_RUNTIME_DIR` 的五个 DLL 均通过发行校验；不要为打包而重新编译 FFmpeg。CMake 配置使用 `MIRRORAGE_RUNTIME_DIR` 指定已校验的 CLI 与许可目录，`MIRRORAGE_PREBUILT_GUI` 指定已校验的 GUI，`MIRRORAGE_INSTALLER_VERSION` 指定新安装器版本。

WiX 7 的 UI 扩展路径用 `WIX_UI_EXTENSION` 指定；构建 EXE 需 Inno Setup 6.7.4，路径为 `INNO_SETUP_COMPILER`。构建 Release 的 `installer` 目标输出 `MirrorageWin.msi`，`setup` 目标将同一 MSI 嵌入 `MirrorageSetup.exe`。`portable` 目标输出离线免安装的 `MirrorageWin.zip`。对应的 MSI 可留作维护时的安装源。

## 项目结构

| 目录 | 内容 |
| --- | --- |
| `gui/` | Win32 原生界面，由 CMake 构建，负责主窗口、设置与连接流程 |
| `cli/mirrorage/` | Rust 会话入口与命令行参数解析，产物为 `mirrorage.exe` |
| `crates/mirrorage-session` | 会话调度：Apple 串流、RDP、音频、网络与事件 |
| `crates/mirrorage-protocol` | Apple 屏幕共享协议：握手、认证、编码、输入与剪贴板 |
| `crates/mirrorage-media` | RTP、SRTP、音频播放与码率控制 |
| `crates/mirrorage-win` | Windows 平台对接：D3D11 呈现、剪贴板、拖放、输入与音频 |
| `windows/nvdec/` | macOS 高性能串流的 D3D11 硬解桥接 |
| `windows/ffmpeg/` | FFmpeg 兼容补丁 |
| `vendor/` | 固定版本的上游源码与 UDP crate |

## 日常使用

- **连接 Sunshine**　在 **添加主机** 中选择 Sunshine，填入地址或使用表单内的局域网发现。点 **PIN 配对**，把四位 PIN 输入服务端的配对页，再保存主机。打开这台主机，直接点应用封面开始串流。
- **Sunshine 串流设置**　选中 Sunshine 主机，点左下角 **设置**，即可为每台主机单独保存分辨率、帧率和码率。标准 Sunshine 提供基础串流；若使用 Foundation Sunshine，双向图片剪贴板、麦克风回传、主机文件共享和自适应码率等扩展取决于服务端支持。
- **Sunshine (English)**　In **Add Host**, select Sunshine and enter an address or discover a host from that form. Pair using the PIN in the host’s Sunshine web UI, then save. Open the host and click an app cover to stream.
- **共享 Windows 磁盘**　打开 **RDP 设置 → 共享本地磁盘**，填写需要共享的盘符，如 `C,D`。连接后，远端资源管理器的 **此电脑** 会按盘符列出它们，也可以在远端地址栏输入 `\\tsclient\C`。留空即可关闭磁盘共享。
- **确认 RDP 证书**　首次连接使用自签名证书的主机时，核对弹窗中的 SHA-256 指纹后选择是否信任。
- **性能监控叠加层**　打开 **设置 → 交互 → 性能监控叠加层**（或命令行传入 `--perf-overlay`），可在远端桌面右上角实时查看帧率、延迟拆解、码率、UDP 丢包率与卡顿时间线。
- **跨网/无线串流调优**　若通过 Tailscale 等跨网链路串流 Mac 出现丢包卡顿，可在 **设置 → 显示** 将 **编码模式** 设为 **远程自适应** 并调整 **码率上限**（如 `10Mbps`–`15Mbps`）。
- **退出会话**　按住 **Shift**，按一下 **Esc**，松开 **Esc** 后再按一下。

## 常见问题

> [!WARNING]
> Mac 端的高性能串流依赖桥接 DLL 与 FFmpeg 运行库，三者必须来自同一次构建，否则连接会因解码器加载失败而中止。

- **GUI 启动后立即退出**　确认 `mirrorage.exe` 与 `mirrorage-gui.exe` 位于同一目录。
- **CMake 找不到编译器**　从已加载 MSVC x64 环境的终端打开 Git Bash，再执行构建。
- **RDP 连接被拒绝**　检查被控端是否已开启远程桌面并放行 3389 端口。
- **Mac 新建虚拟屏幕时顶栏左侧菜单、右键菜单或悬停失效**　可继续同时保留 BetterDisplay 等第三方虚拟屏幕在线，但请将 Mac 的**内建显示屏或物理显示器设为主显示器**（不要将第三方虚拟屏设为主显示器；若 Mac 无物理屏，请先在 BetterDisplay 中断开该虚拟屏再发起新建虚拟屏幕串流）。原因是 macOS 在 `screensharingd` 休眠原显示器并新建虚拟屏时，若原主屏为第三方虚拟屏，`CGMainDisplayID()` 会滞留在已离线且退化为 `1×1` 的旧虚拟屏 ID 上，导致 AppKit 全局 Cocoa 坐标系（`NSScreen`）与 `NSEvent.mouseLocation` 错位，使依赖全局悬停跟踪的菜单与 `NSTrackingArea` 失效（普通按钮与键盘不受影响）。

## 验证构建

```bash
cargo fmt --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
ctest --test-dir build/gui -C Release --output-on-failure
```

