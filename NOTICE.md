# 源码来源与许可

Mirrorage 的 Rust 后端与 Windows GUI 随本仓库分发。项目许可见 [AGPL-3.0](LICENSE)。

| 组件 | 来源与版本 | 许可 |
| --- | --- | --- |
| Rust 后端 | 本地移植基线 `4804e0b282edfb4d87fbe8422d664e5c0f6b9ce2` | AGPL-3.0-or-later |
| Windows GUI 与 D3D11 桥接 | GUI 基线 `6d9064e75604c127e083a60e0965a09a86f54bf9`，桥接基线 `9a7ffd7`，已合入多条带和 Display P3 补丁 | 项目许可与[原项目 GPL-3.0 文本](LICENSES/Mirrorage-original-GPL-3.0.txt) |
| iwmeiUI_WIN | 经授权收录 `82637ccd9a6b82bee86a5c8496f347a9abef0da6` 的构建所需源码 | [AGPL-3.0-or-later](vendor/iwmeiui/LICENSE) |
| Core UI | [原始提交](https://github.com/ghboke/core-ui/tree/1840d689b51a32d392dbf06b8d594aef96696a80)，已应用 `vendor/iwmeiui/cmake/core-ui-native.patch` | [MIT](vendor/core-ui/LICENSE) |
| LunaSVG 与 PlutoVG | 随 Core UI 提供，保持其嵌入目录结构 | [LunaSVG MIT](vendor/core-ui/third_party/lunasvg/LICENSE)、[PlutoVG MIT](vendor/core-ui/third_party/lunasvg/plutovg/LICENSE) |
| MingCute Icons | [MingCute Design / mingcute-icons](https://github.com/mingcute-design/mingcute-icons)，SVG 图标路径集成于 `gui/src/icons.h` | [Apache-2.0](https://github.com/mingcute-design/mingcute-icons/blob/main/LICENSE)（随包提供 Apache-2.0 完整文本） |
| IronRDP | [原始提交](https://github.com/Devolutions/IronRDP/tree/814816c0dd61f7dd3a1833240368ffcd057b1acb)，两个 UDP crate 收录在 `vendor/` | [ironrdp-rdpeudp MIT](vendor/ironrdp-rdpeudp/LICENSE-MIT) / [Apache-2.0](vendor/ironrdp-rdpeudp/LICENSE-APACHE)、[ironrdp-rdpeudp-tokio MIT](vendor/ironrdp-rdpeudp-tokio/LICENSE-MIT) / [Apache-2.0](vendor/ironrdp-rdpeudp-tokio/LICENSE-APACHE) |
| FFmpeg 9.1 | [原始提交](https://github.com/FFmpeg/FFmpeg/commit/74e4393595cf2b5857f0da925c4e0dd74ea306e5)，硬解兼容改动见 `windows/ffmpeg/patches/` | [LGPL-2.1-or-later](LICENSES/FFmpeg-LGPL-2.1.txt) |

原 [Mirrorage Go 客户端](https://github.com/nekohasekai/open-screen-sharing) 的参考基线为 `ed127bf741b41ef0ea2ba40bdf7019d164681918`。本仓库的桥接代码源自该项目的原生 Windows 路径。

## 实现参考

- [MacCanvas](https://github.com/false00/maccanvas) `5602254681b43ace6d49ea141101fb74b9bc861c`，AGPL-3.0-or-later。参考屏幕共享、认证、剪贴板及 Win32 接线。
- [Pippin](https://github.com/jonesy827/pippin) `5f3cc89968287342b2ca329aef298e2a88da9abf`，AGPL-3.0-or-later。参考 Apple 媒体协商、记录层、RTP 和 SRTP。
- [rootshell-vnc](https://github.com/rootshell-vnc/rootshell-vnc) `dda3c70ac3e9b18151734b9051752a773a07519c`，MIT。参考富剪贴板、原生文件拖放和多条带测试。
- [iShareScreen](https://github.com/renegadelink/iShareScreen) `9ab40d3a3151524f954cff9d6239d891197c1705`，AGPL-3.0-or-later。参考 Apple 高性能协议、输入和剪贴板。
- [Moonlight Qt](https://github.com/moonlight-stream/moonlight-qt) `d0ce158513ee2033ae7c80ce37963a4c0ac6934d`。参考 Windows D3D11 设备、解码帧池和 DXGI 呈现，许可见原项目。

- Sunshine 原生串流静态链接 [Moonlight V+ common-c](https://github.com/qiin2333/moonlight-common-c/tree/39e442e1f30c5687bab370f82f9f908063c8113f)（GPL-3.0），使用 OpenSSL、Opus、Mirrorage 媒体组件。协议功能参考 [Moonlight V+](https://github.com/qiin2333/moonlight-qt/tree/4b5efe28aab44ab0755b5b4f9519e4cd4d4112d9)，客户端界面及运行时无需 Qt。对应源码、许可及下载说明见 [SOURCES](windows/moonlight/SOURCES.txt)、[COPYING](windows/moonlight/COPYING) 与[第三方声明](windows/moonlight/THIRD-PARTY.txt)。
- FFmpeg 动态库中的 AV1 软件解码器来自 [dav1d 1.5.5](https://download.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz)，BSD-2-Clause。HTTP 解析器来自 [picohttpparser](https://github.com/h2o/picohttpparser/tree/dd573d8fa9264c646a400e96ce9f07dea6f156e4)，MIT。
- 可选 PyroWave 解码仅收录固定版本 [API 声明头](https://github.com/AlkaidLab/pyrowave/tree/cc91cbf6363721d19d135d05ca8e3d8665ea6afd)，MIT AND GPL-3.0-only；默认安装包不提供其 DLL 与 Vulkan 运行库。
