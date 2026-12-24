# Windows D3D11 硬解桥接库

Apple 高性能串流与 Sunshine 共用 C++ 解码和呈现桥。正常 GUI 构建会编译
当前源码的 `mirrorage-nvdec-bridge.dll`，无需另行使用旧版桥接 DLL。

## FFmpeg 运行库与开发 SDK

Windows x64 的共享 FFmpeg 9.1 SDK 需要同时支持 Apple HEVC RExt/AAC 与
Sunshine H.264、HEVC、AV1（含 D3D11VA 和 dav1d 软件解码）。发布版使用
[固定的源码与 SHA256](../moonlight/SOURCES.txt)。预编译 DLL 和头文件/导入库
必须属于同一 SDK。

如需从零构建，准备 Linux 或 WSL、llvm-mingw（x64、UCRT）工具链、
NASM、Meson、Ninja、GNU Make、pkg-config。下载当前 Release 的
`FFmpegSource.tar.gz` 和 [dav1d-1.5.5.tar.xz](https://download.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz)，
放在某个可由 Windows 和 WSL 共用的目录中，在仓库根目录运行：

```bash
bash windows/ffmpeg/build-moon-runtime.sh \
  /mnt/c/sdk/FFmpegSource.tar.gz \
  /mnt/c/sdk/dav1d-1.5.5.tar.xz \
  /path/to/llvm-mingw/bin/x86_64-w64-mingw32- \
  /mnt/c/sdk/mirrorage-ffmpeg
```

该脚本验证两个源码归档的 SHA256，应用
[HEVC RExt 三份替换文件](../ffmpeg/patches/README.md)，编译共享 FFmpeg，
生成 `include/`、`lib/avcodec.lib`、`lib/avutil.lib` 与 `bin/` 内的 DLL。
构建过程中不会覆盖现有的 SDK。随后在 Windows 将 `avcodec-63.dll`、
`avutil-61.dll` 从新 SDK 的 `bin/` 复制到一个独立的运行库目录，
再从本机 Visual Studio C++ x64 Redistributable 的 Microsoft.VC143.CRT
目录复制 `msvcp140.dll`、`vcruntime140.dll` 和 `vcruntime140_1.dll`。
编译器和 SDK 包含文件版本应一致。Redistributable 用于最终离线打包。

## 编译

在已加载 MSVC x64 与 Windows SDK 环境的 Git Bash：

```bash
cargo build --release --locked -p mirrorage-cli
cmake -S gui -B build/gui -G "Visual Studio 17 2022" -A x64 \
  -DMRG_FFMPEG_INCLUDE_DIR=C:/sdk/mirrorage-ffmpeg/include \
  -DMRG_MEDIA_RUNTIME_DIR=C:/sdk/mirrorage-runtime
cmake --build build/gui --config Release
```

配置中的 `MRG_MEDIA_RUNTIME_DIR` 应指向上述五个 DLL 的独立目录；
运行时程序及桥接 DLL 见 [README](../../README.md)。
现有 Release 运行库可用于校验，重编的 DLL 可能因工具链和构建路径不同而具有不同的哈希。
