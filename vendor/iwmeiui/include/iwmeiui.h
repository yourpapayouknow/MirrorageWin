#pragma once

#include <ui_core.h>

namespace iwmeiui {

namespace palette {

// 将截图中的 RGB 色值转换为 Core UI 颜色。
constexpr UiColor rgb(unsigned value) {
    return {((value >> 16) & 0xff) / 255.0f, ((value >> 8) & 0xff) / 255.0f,
            (value & 0xff) / 255.0f, 1.0f};
}

inline constexpr auto ink = rgb(0x102F40);
inline constexpr auto cyan = rgb(0x00B5D4);
inline constexpr auto orange = rgb(0xFF925B);
inline constexpr auto ivory = rgb(0xF1EBE5);
inline constexpr auto night = rgb(0x0A2534);
inline constexpr auto muted = rgb(0x4A6B79);
inline constexpr auto cyanInk = rgb(0x006F85);
inline constexpr auto cyanMist = rgb(0xD7F5F9);
inline constexpr auto orangeInk = rgb(0xA94F27);
inline constexpr auto orangeMist = rgb(0xFFE2D2);
inline constexpr auto paper = rgb(0xFBF8F5);
inline constexpr auto line = rgb(0xD8CDC4);

}  // namespace palette

// 在 UI 线程调用。控件返回 Core UI 句柄，可直接传给 ui_widget_* 接口。
// wndstyl 启用窗口字体和键盘导航，并设置进程内的 Core UI 焦点色。
void wndstyl(UiWindow window);
// 窗口级气泡样式；绑定的提示在鼠标停留时出现，移开或按下时消失，不拦截点击。
void tooltipTheme(UiWindow window, UiColor fill = palette::ink, UiColor edge = palette::muted,
                  UiColor text = palette::paper);
void tooltip(UiWidget target, const wchar_t* hint);
void enbl(UiWidget widget, bool enabled);
UiWidget crd();
UiWidget bttn(const wchar_t* text, bool primary = false);
UiWidget navbtn(const wchar_t* text, const wchar_t* glyph);
void navsel(UiWidget widget, bool selected);
UiWidget txtin(const wchar_t* placeholder);
UiWidget tggl(const wchar_t* text);
UiWidget chck(const wchar_t* text);
UiWidget stts(const wchar_t* text, bool warning = false);

}  // namespace iwmeiui
