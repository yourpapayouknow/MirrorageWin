# Windows D3D11 硬解桥接库

macOS 高性能串流使用这套 C++ 桥接库。解码和呈现在同一个 D3D11 设备上执行，解码纹理直接交给 DXGI 呈现。桥接库包含多条带支持。

在已加载 MSVC x64 与 Windows SDK 环境的 PowerShell 7 中，从仓库根目录构建。

```powershell
./windows/nvdec/build.ps1 -FFmpegRoot 'C:\sdk\ffmpeg'
```

`FFmpegRoot` 需要 FFmpeg 9.1 的共享版开发头、`avcodec.lib` 和 `avutil.lib`。生成的 `build/native/mirrorage-nvdec-bridge.dll` 与配套的 `avcodec-63.dll`、`avutil-61.dll` 放在 `mirrorage.exe` 旁。同一套 FFmpeg 需包含 HEVC 的 D3D11VA 解码和 AAC 解码。

Intel HEVC 4:4:4 所需的 FFmpeg 修改见 [补丁说明](../ffmpeg/patches/README.md)。
