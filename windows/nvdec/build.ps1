#requires -Version 7.0
# 构建 Windows x64 D3D11 硬解桥接库。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$FFmpegRoot,
    [string]$OutputDir = (Join-Path $PSScriptRoot '../../build/native')
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$compiler = (Get-Command cl.exe -ErrorAction Stop).Source
$linker = (Get-Command link.exe -ErrorAction Stop).Source
$sdk = (Resolve-Path -LiteralPath $FFmpegRoot).ProviderPath
$include = Join-Path $sdk 'include'
if (!(Test-Path -LiteralPath (Join-Path $include 'libavcodec/avcodec.h') -PathType Leaf)) {
    throw 'FFmpegRoot must contain the FFmpeg development headers.'
}

$libs = @('lib', 'bin') | ForEach-Object { Join-Path $sdk $_ } | Where-Object {
    (Test-Path -LiteralPath (Join-Path $_ 'avcodec.lib') -PathType Leaf) -and
    (Test-Path -LiteralPath (Join-Path $_ 'avutil.lib') -PathType Leaf)
} | Select-Object -First 1
if (!$libs) { throw 'FFmpegRoot must contain the x64 avcodec.lib and avutil.lib import libraries.' }

$out = New-Item -ItemType Directory -Path $OutputDir -Force
$src = @('decoder.cpp', 'present.cpp', 'render.cpp', 'bridge.cpp') | ForEach-Object {
    Join-Path $PSScriptRoot $_
}

Push-Location -LiteralPath $out.FullName
try {
    & $compiler /nologo /std:c++17 /permissive- /W4 /WX /utf-8 /EHsc /O2 /MD /external:W0 "/external:I$include" "/I$PSScriptRoot" /c @src
    & $linker /NOLOGO /DLL /OUT:mirrorage-nvdec-bridge.dll "/LIBPATH:$libs" decoder.obj present.obj render.obj bridge.obj avcodec.lib avutil.lib d3d11.lib dxgi.lib d3dcompiler.lib dxguid.lib user32.lib
    Join-Path $out.FullName 'mirrorage-nvdec-bridge.dll'
} finally {
    Pop-Location
}
