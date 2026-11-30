#pragma once

#include "decoder.h"
#include "present.h"
#include "render.h"

#include <chrono>
#include <cerrno>
#include <cwchar>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <limits>
#include <new>
#include <string>
#include <thread>

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>

// D3D11 头文件带 C++ 运算符重载，必须位于 extern "C" 之外。
#include <d3d11.h>
#include <dxgi.h>
#include <dxgi1_2.h>
// IDXGIFactory6 提供按GPU偏好枚举适配器。
#include <dxgi1_6.h>

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavcodec/bsf.h>
#include <libavformat/avformat.h>
#include <libavutil/dict.h>
#include <libavutil/error.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_d3d11va.h>
#include <libavutil/mem.h>
#include <libavutil/pixdesc.h>
}
