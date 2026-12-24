#define IWMEIUI_CORE_INTERNALS
#include "head.h"

namespace iwmeiui {
namespace {

// 将品牌色转换为原生绘制样式所用的颜色。
D2D1_COLOR_F d2d(UiColor color, float opacity = 1.0f) {
    return {color.r, color.g, color.b, color.a * opacity};
}

// 将品牌色转换为系统标题栏颜色。
COLORREF winclr(UiColor color) {
    return RGB(color.r * 255 + 0.5f, color.g * 255 + 0.5f, color.b * 255 + 0.5f);
}

// 设置 Core UI 控件的圆角、描边与下缘。
ui::Widget& surf(UiWidget handle, UiColor fill, float radius, UiColor border = {}, UiColor lip = {}) {
    ui::Widget& widget = *ui::GetContext().handles.LookupRaw(handle);
    widget.bgColor = d2d(fill);
    widget.css.borderRadius = radius;
    widget.css.hasBorderColor = border.a > 0;
    widget.css.borderColor = d2d(border);
    widget.boxShadow = {0, 1, 0, 0, d2d(lip), lip.a > 0};
    return widget;
}

// 设置开关和复选框的共享样式。
void chstyl(UiWidget handle, UiColor accent) {
    ui_widget_set_height(handle, 40);
    ui_widget_set_font_size(handle, 14);
    ui_widget_set_text_color(handle, palette::ink);
    auto& style = ui::GetContext().handles.LookupRaw(handle)->css;
    style.hasAccent = true;
    style.accent = d2d(accent);
}

}  // namespace

void tooltipTheme(UiWindow window, UiColor fill, UiColor edge, UiColor text) {
    if (auto* native = ui::GetContext().GetWindow(window)) {
        native->SetTooltipPalette(d2d(fill), d2d(edge), d2d(text));
    }
}

void tooltip(UiWidget target, const wchar_t* hint) {
    ui_widget_set_tooltip(target, hint ? hint : L"");
}

// 为宿主窗口设置字体、焦点和系统标题栏配色。
void wndstyl(UiWindow window) {
    tooltipTheme(window);
    if (auto* native = ui::GetContext().GetWindow(window)) {
        native->tabNavigationEnabled_ = true;
        ui_window_set_default_font(window, L"Microsoft YaHei UI");
        ui_theme_set_accent(palette::cyanInk);
        const HWND hwnd = native->Handle();
        const COLORREF caption = winclr(palette::night);
        const COLORREF text = winclr(palette::paper);
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption, sizeof(caption));
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &caption, sizeof(caption));
        DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text, sizeof(text));
    }
}

// 一起更新交互状态和禁用反馈。
void enbl(UiWidget widget, bool enabled) {
    ui_widget_set_enabled(widget, enabled);
    ui_widget_set_opacity(widget, enabled ? 1.0f : 0.55f);
    auto& context = ui::GetContext();
    if (!enabled) {
        auto* control = context.handles.LookupRaw(widget);
        if (auto* window = context.FindWindowByWidget(control); window && window->focusedWidget_ == control) {
            window->ClearFocus();
        }
    }
    context.InvalidateAllWindows();
}

// 创建带内边距的纸白卡片。
UiWidget crd() {
    const UiWidget widget = ui_vbox();
    auto& card = surf(widget, palette::paper, 16, palette::line);
    // 设置近远投影和内侧亮顶缘。
    card.boxShadows = {
        {0, 4, 0, 3, d2d(palette::ink, 0.04f), false},
        {0, 2, 0, 1, d2d(palette::ink, 0.10f), false},
        {0, 1.5f, 0, 0, d2d(palette::rgb(0xFFFFFF), 0.80f), true},
    };
    ui_widget_set_padding_uniform(widget, 24);
    ui_widget_set_gap(widget, 16);
    return widget;
}

// 创建使用原生事件的胶囊按钮。
UiWidget bttn(const wchar_t* text, bool primary) {
    const UiWidget widget = ui_button(text);
    const UiColor edge = primary ? palette::cyanInk : palette::line;
    auto* button = &surf(widget, primary ? palette::cyan : palette::paper, 20, edge, edge);
    ui_widget_set_height(widget, 40);
    button->minW = 112;
    button->boxShadow.offsetY = 1.5f;
    // 按下时下移按钮面并收起下缘。
    button->recomputeStyle = [button](uint32_t) {
        button->boxShadow.set = !button->pressed;
        button->transformY = button->pressed ? 1.0f : 0.0f;
    };
    ui_button_set_font_size(widget, 14);
    ui_button_set_text_color(widget, primary ? palette::night : palette::ink);
    return widget;
}

// 创建左对齐的侧栏按钮并使用系统图标字形。
UiWidget navbtn(const wchar_t* text, const wchar_t* glyph) {
    const UiWidget widget = ui_button(text);
    surf(widget, palette::night, 8);
    ui_widget_set_height(widget, 40);
    auto* button = static_cast<ui::ButtonWidget*>(ui::GetContext().handles.LookupRaw(widget));
    if (glyph) button->SetIcon(glyph);
    ui_button_set_text_color(widget, palette::paper);
    return widget;
}

// 更新侧栏按钮的选中配色。
void navsel(UiWidget widget, bool selected) {
    ui_widget_set_bg_color(widget, selected ? palette::ink : palette::night);
    ui_button_set_text_color(widget, selected ? palette::cyan : palette::paper);
}

// 创建带选区和光标样式的单行输入框。
UiWidget txtin(const wchar_t* placeholder) {
    const UiWidget widget = ui_text_input(placeholder);
    surf(widget, palette::ivory, 8, palette::muted);
    ui_widget_set_height(widget, 44);
    ui_widget_set_font_size(widget, 14);
    ui_widget_set_text_color(widget, palette::ink);
    auto* field = ui::GetContext().handles.LookupRaw(widget);
    auto& style = field->css;
    style.hasPlaceholderColor = style.hasCaretColor = true;
    style.placeholderColor = d2d(palette::muted);
    style.caretColor = d2d(palette::cyanInk);
    style.hasSelTextBg = style.hasSelTextFg = true;
    style.selTextBg = d2d(palette::cyanMist);
    style.selTextFg = d2d(palette::ink);
    // 通过原生焦点状态更新输入框描边。
    field->recomputeStyle = [field](uint32_t) {
        field->css.borderWidth = field->focused_ ? 2.0f : 1.0f;
        field->css.borderColor = d2d(field->focused_ ? palette::cyanInk : palette::muted);
    };
    return widget;
}

// 创建使用主色青滑道的原生开关。
UiWidget tggl(const wchar_t* text) {
    const UiWidget widget = ui_toggle(text);
    chstyl(widget, palette::cyan);
    return widget;
}

// 创建使用青墨底色的原生复选框。
UiWidget chck(const wchar_t* text) {
    const UiWidget widget = ui_checkbox(text);
    chstyl(widget, palette::cyanInk);
    return widget;
}

// 创建带状态指示点和文字的提示条。
UiWidget stts(const wchar_t* text, bool warning) {
    const UiWidget widget = ui_hbox();
    surf(widget, warning ? palette::orangeMist : palette::cyanMist, 8, {},
         warning ? palette::orangeInk : UiColor{});
    ui_widget_set_height(widget, 40);
    ui_widget_set_padding(widget, 16, 0, 16, 0);
    ui_widget_set_gap(widget, 8);
    static_cast<ui::HBoxWidget*>(ui::GetContext().handles.LookupRaw(widget))
        ->crossAlign_ = ui::LayoutAlign::Center;

    const UiWidget dot = ui_vbox();
    ui_widget_set_size(dot, 8, 8);
    surf(dot, warning ? palette::orange : palette::cyanInk, 4);
    ui_widget_add_child(widget, dot);

    const UiWidget label = ui_label(text);
    ui_label_set_font_size(label, 14);
    ui_label_set_text_color(label, warning ? palette::ink : palette::cyanInk);
    ui_widget_add_child(widget, label);
    return widget;
}

}  // namespace iwmeiui
