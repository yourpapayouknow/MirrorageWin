# FFmpeg RExt 补丁

三份替换文件基于 FFmpeg 9.1 提交 `74e4393595cf2b5857f0da925c4e0dd74ea306e5`。它们包含 HEVC Range Extensions 支持和 Intel 4:4:4 解码 GUID 映射。

在 POSIX 工具齐备的 FFmpeg 构建环境准备 x64 MSVC 工具链和 NASM。FFmpeg 配置与工具链准备见 [FFmpeg 的 Windows MSVC 构建说明](https://ffmpeg.org/platform.html#Microsoft-Visual-C_002b_002b-or-Intel-C_002b_002b-Compiler-for-Windows)。在独立源码检出中，用此目录的三份文件覆盖 `libavcodec/` 内的同名文件。

```powershell
$ffmpeg = 'C:\src\ffmpeg'
git clone https://github.com/FFmpeg/FFmpeg.git $ffmpeg
git -C $ffmpeg checkout --detach 74e4393595cf2b5857f0da925c4e0dd74ea306e5
Copy-Item -LiteralPath @(
    'windows/ffmpeg/patches/dxva2.c',
    'windows/ffmpeg/patches/dxva2_hevc.c',
    'windows/ffmpeg/patches/dxva2_internal.h'
) -Destination (Join-Path $ffmpeg 'libavcodec')
```

用于 Mirrorage 的 SDK 要启用 `--toolchain=msvc`、`--arch=x86_64`、`--enable-shared`、`--disable-static` 与 D3D11VA。精简配置须保留 HEVC、HEVC D3D11VA 硬解和 AAC。安装后将前缀目录传给 [桥接构建脚本](../../nvdec/BUILD.md)。

保持三份替换源码为 ASCII，便于使用不同 Windows 代码页的 MSVC 工具链。
