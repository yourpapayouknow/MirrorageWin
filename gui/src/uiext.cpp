#define MRG_CORE_INTERNALS
#include "head.h"
#include <unordered_map>

namespace mrg {
namespace {

const wchar_t* uiFont(){return localeEnglish()?L"Segoe UI":L"Microsoft YaHei UI";}

// 将 UiColor 转换为 Direct2D 颜色。
D2D1_COLOR_F d2d(UiColor c, float op = 1.0f) {
    return {c.r, c.g, c.b, c.a * op};
}

// RDP、Apple 屏幕共享与 Sunshine 封面使用相同的 Core UI 投影参数。
constexpr ui::Widget::BoxShadowEx kHeroElevation{
    0.0f, 8.0f, 18.0f, 0.0f, {0.0f, 0.0f, 0.0f, 0.36f}, false
};

// 为控件设置背景色、圆角、描边及机械下缘。
ui::Widget& surf(UiWidget hnd, UiColor fill, float rad, UiColor brd = {}, UiColor lip = {}) {
    ui::Widget& w = *ui::GetContext().handles.LookupRaw(hnd);
    w.bgColor = d2d(fill);
    w.css.borderRadius = rad;
    w.css.hasBorderColor = brd.a > 0.0f;
    w.css.borderColor = d2d(brd);
    w.boxShadow = {0.0f, 1.0f, 0.0f, 0.0f, d2d(lip), lip.a > 0.0f};
    return w;
}

// 注册派生控件到句柄表并返回公共句柄。
UiWidget regw(ui::WidgetPtr ptr) {
    return ui::GetContext().handles.Insert(std::move(ptr));
}

// Render-thread uploads borrow the decoded pixels, rather than copying the whole image again.
ui::ResourceKey ownImagePixels(ui::ResourceKind kind,uint64_t generation,int w,int h,int stride,
                               std::vector<uint8_t>&& pixels) {
    if(pixels.empty())return {};
    auto owner=std::make_shared<const std::vector<uint8_t>>(std::move(pixels));
    return ui::GlobalResourceStore().AddImageShared(kind,generation,w,h,stride,
                      ui::PixelFormat::BgraPremul,owner->data(),owner,true);
}

// 用 MingCute SVG 解析缓存按指定区域着色绘制矢量图标。
struct SvgCache {
    std::string xml;
    ui::SvgIcon icon{};
    bool parsed = false;

    void Draw(ui::Renderer& r, const D2D1_RECT_F& rc, const D2D1_COLOR_F& clr) {
        if (xml.empty()) return;
        if (!parsed) {
            icon = r.ParseSvgIcon(xml);
            parsed = true;
        }
        r.DrawSvgIcon(icon, rc, clr);
    }
};

// 生成 12 DIP 间隔的圆角点画线路径并绘制。
void drwdash(ui::Renderer& r, const D2D1_RECT_F& rc, float rad, const D2D1_COLOR_F& clr) {
    const float x0 = rc.left + 1.0f;
    const float y0 = rc.top + 1.0f;
    const float x1 = rc.right - 1.0f;
    const float y1 = rc.bottom - 1.0f;
    const float rr = std::max(2.0f, std::min(rad, std::min(x1 - x0, y1 - y0) * 0.45f));
    const float k = rr * 0.45f;
    const D2D1_POINT_2F pts[] = {
        {x0 + rr, y0},
        {x1 - rr, y0},
        {x1 - k, y0 + k * 0.25f},
        {x1, y0 + rr},
        {x1, y1 - rr},
        {x1 - k * 0.25f, y1 - k},
        {x1 - rr, y1},
        {x0 + rr, y1},
        {x0 + k, y1 - k * 0.25f},
        {x0, y1 - rr},
        {x0, y0 + rr},
        {x0 + k * 0.25f, y0 + k},
    };
    r.DrawPolyline(pts, sizeof(pts) / sizeof(pts[0]), clr, 1.2f, true, 1);
}

// 透明无边框标题栏，左侧绘制圆角应用图标、右侧保留原生按钮命中区。
class MrgTtl final : public ui::TitleBarWidget {
public:
    MrgTtl(const std::wstring& app, const char* logoSvg)
        : ui::TitleBarWidget(L""), app_(app) {
        fixedH = 48.0f;
        SetShowIcon(false);
        SetCustomBgColor({0.0f, 0.0f, 0.0f, 0.0f});
        logo_.xml = logoSvg ? logoSvg : "";
    }

    void OnDraw(ui::Renderer& r) override {
        ui::TitleBarWidget::OnDraw(r);
        const float cy = (rect.top + rect.bottom) * 0.5f;
        const D2D1_RECT_F badge{rect.left + 16.0f, cy - 12.0f, rect.left + 40.0f, cy + 12.0f};

        if (!drawAppIcon(r, badge)) {
            r.FillRoundedRect(badge, 6.0f, 6.0f, d2d(pal::primary, 0.20f));
            r.DrawRoundedRect(badge, 6.0f, 6.0f, d2d(pal::primary, 0.55f), 1.0f);
            logo_.Draw(r, {badge.left + 4.0f, badge.top + 4.0f, badge.right - 4.0f, badge.bottom - 4.0f},
                       d2d(pal::orangeHi));
        }

        r.DrawText(app_, {rect.left + 48.0f, rect.top, rect.left + 220.0f, rect.bottom},
                   d2d(pal::txtPri, 0.95f), 13.5f, DWRITE_TEXT_ALIGNMENT_LEADING,
                   DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false,
                   uiFont());

        if (auto* minb = MinBtn(); minb && minb->visible) {
            const float x = minb->rect.left - 1.0f;
            r.DrawLine(x, cy - 8.0f, x, cy + 8.0f, d2d(pal::txtPri, 0.14f), 1.0f);
        }
    }

private:
    std::wstring app_;
    SvgCache logo_;
};

// 右侧工作区磨砂容器：仅左上角做 12 DIP 圆角过渡并带高光细线。
class MrgPane final : public ui::VBoxWidget {
public:
    void OnDraw(ui::Renderer& r) override {
        const float rad = 12.0f;
        const D2D1_RECT_F clipRc{rect.left, rect.top, rect.right + rad, rect.bottom + rad};
        r.PushRoundedClip(clipRc, rad, rad);
        r.FillRect(rect, d2d(pal::surface, 0.40f));
        r.PopRoundedClip();

        r.PushClip(rect);
        r.DrawRoundedRect({rect.left + 0.5f, rect.top + 0.5f, rect.right + rad, rect.bottom + rad},
                          rad, rad, d2d(pal::rim, 0.42f), 1.0f);
        r.PopClip();
        ui::Widget::OnDraw(r);
    }
};

// 侧栏可折叠分组头。
class NavGrp final : public ui::Widget {
public:
    NavGrp(const char* svg, const wchar_t* title, bool expanded)
        : title_(title ? title : L""), expanded_(expanded) {
        ico_.xml = svg ? svg : "";
        up_.xml = ico::kUpSm;
        dn_.xml = ico::kDownSm;
        fixedH = 36.0f;
        cursor = ui::CursorKind::Pointer;
        focusable = true;
    }

    void SetExpanded(bool e) {
        expanded_ = e;
        ui::GetContext().InvalidateAllWindows();
    }

    void OnDraw(ui::Renderer& r) override {
        if (hovered) {
            r.FillRoundedRect(rect, 8.0f, 8.0f, {1.0f, 1.0f, 1.0f, 0.05f});
        }
        const float cy = (rect.top + rect.bottom) * 0.5f;
        const D2D1_COLOR_F grpCol{0.72f, 0.78f, 0.86f, 0.92f};
        ico_.Draw(r, {rect.left + 12.0f, cy - 8.0f, rect.left + 28.0f, cy + 8.0f}, grpCol);
        r.DrawText(title_, {rect.left + 36.0f, rect.top, rect.right - 34.0f, rect.bottom},
                   grpCol, 13.0f, DWRITE_TEXT_ALIGNMENT_LEADING,
                   DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false,
                   uiFont());
        const D2D1_RECT_F chv{rect.right - 28.0f, cy - 8.0f, rect.right - 12.0f, cy + 8.0f};
        (expanded_ ? up_ : dn_).Draw(r, chv, d2d(pal::txtPri, 0.68f));
    }

    bool OnMouseMove(const ui::MouseEvent& e) override {
        hovered = Contains(e.x, e.y);
        return hovered;
    }

    bool OnMouseDown(const ui::MouseEvent& e) override {
        if (!Contains(e.x, e.y)) return false;
        pressed = true;
        return true;
    }

    bool OnMouseUp(const ui::MouseEvent& e) override {
        const bool was = pressed;
        pressed = false;
        if (was && Contains(e.x, e.y) && onClick) {
            onClick();
            return true;
        }
        return false;
    }

    D2D1_SIZE_F SizeHint() const override { return {220.0f, 36.0f}; }

private:
    std::wstring title_;
    bool expanded_ = true;
    SvgCache ico_;
    SvgCache up_;
    SvgCache dn_;
};

// 侧栏导航图标随选中状态变色。
class NavRow final : public ui::Widget {
public:
    NavRow(const char* svg, const wchar_t* title, bool hasdot, int state, bool sel)
        : title_(title ? title : L""), hasdot_(hasdot), state_(state), sel_(sel) {
        ico_.xml = svg ? svg : "";
        fixedH = 38.0f;
        cursor = ui::CursorKind::Pointer;
        focusable = true;
    }

    // 0 待探测、1 在线、2 离线；初次建档也保留状态指示。
    void UpdateState(bool sel, int state) {
        if (sel_ == sel && state_ == state) return;
        sel_ = sel;
        state_ = state;
        ui::GetContext().InvalidateAllWindows();
    }

    void OnDraw(ui::Renderer& r) override {
        if (sel_) {
            r.FillRoundedRect(rect, 8.0f, 8.0f, {1.0f, 1.0f, 1.0f, 0.11f});
            r.DrawRoundedRect(rect, 8.0f, 8.0f, d2d(pal::rim, 0.30f), 0.75f);
            const float cy = (rect.top + rect.bottom) * 0.5f;
            r.FillRoundedRect({rect.left + 1.0f, cy - 8.0f, rect.left + 4.0f, cy + 8.0f},
                              1.5f, 1.5f, d2d(pal::primary));
        } else if (hovered) {
            r.FillRoundedRect(rect, 8.0f, 8.0f, {1.0f, 1.0f, 1.0f, 0.06f});
        }

        const float cy = (rect.top + rect.bottom) * 0.5f;
        float x = rect.left + 14.0f;
        if (hasdot_) {
            // 中性小点表示探测中，不把未知标作离线。
            if (state_ == 1) {
                r.FillEllipse({x, cy - 3.0f, x + 6.0f, cy + 3.0f}, d2d(pal::success));
            } else if (state_ == 2) {
                r.DrawEllipse({x, cy - 3.0f, x + 6.0f, cy + 3.0f}, d2d(pal::txtSec, 0.75f), 1.2f);
            } else {
                r.FillEllipse({x+1.0f,cy-2.0f,x+5.0f,cy+2.0f},d2d(pal::txtSec,0.55f));
            }
            x += 12.0f;
        }
        ico_.Draw(r, {x, cy - 10.0f, x + 20.0f, cy + 10.0f},
                  d2d(sel_ ? pal::primary : pal::txtSec));
        x += 30.0f;

        r.DrawText(title_, {x, rect.top, rect.right - 8.0f, rect.bottom},
                   d2d(pal::txtPri, sel_ ? 1.0f : 0.90f), 13.5f,
                   DWRITE_TEXT_ALIGNMENT_LEADING,
                   sel_ ? DWRITE_FONT_WEIGHT_SEMI_BOLD : DWRITE_FONT_WEIGHT_NORMAL,
                   DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false, uiFont());
    }

    bool OnMouseMove(const ui::MouseEvent& e) override {
        hovered = Contains(e.x, e.y);
        return hovered;
    }

    bool OnMouseDown(const ui::MouseEvent& e) override {
        if (!Contains(e.x, e.y)) return false;
        pressed = true;
        return true;
    }

    bool OnMouseUp(const ui::MouseEvent& e) override {
        const bool was = pressed;
        pressed = false;
        if (was && Contains(e.x, e.y) && onClick) {
            onClick();
            return true;
        }
        return false;
    }

    D2D1_SIZE_F SizeHint() const override { return {220.0f, 38.0f}; }

private:
    std::wstring title_;
    bool hasdot_ = false;
    int state_ = 0;
    bool sel_ = false;
    SvgCache ico_;
};

// 绘制预处理后的壁纸并给预览上的文字保留对比度。
class HeroStg final : public ui::VBoxWidget {
public:
    HeroStg() {
        fixedH = 236.0f;
        wallpaper_.SetFit(ui::ImageWidget::Fit::Cover);
    }

    // 按主机协议选择系统壁纸。
    void SetProtocol(int protocol) {
        moon_ = protocol == 2;
        if (moon_) { wallpaper_.SetSrc(""); return; }
        wallpaper_.SetSrc(protocol == 1 ? "wallpaper-windows.jpg" : "wallpaper-macos.jpg");
    }

    void OnDraw(ui::Renderer& r) override {
        constexpr float rad = 12.0f;
        r.PushRoundedClip({rect.left, rect.top, rect.right, rect.bottom + rad}, rad, rad);
        if (moon_) {
            const D2D1_COLOR_F night{0.067f,0.086f,0.125f,1.0f};
            r.FillRect(rect, night);
            const float cx = (rect.left+rect.right)*0.5f, cy=rect.top+91.0f;
            for (float orbit : {80.0f,116.0f,152.0f}) {
                r.DrawEllipse({cx-orbit,cy-orbit,cx+orbit,cy+orbit}, {0.32f,0.47f,0.64f,0.18f},1.0f);
            }
            r.FillEllipse({cx-33,cy-33,cx+33,cy+33},{0.98f,0.75f,0.48f,1.0f});
            r.FillEllipse({cx-19,cy-44,cx+46,cy+21},night);
            r.DrawText(L"MOONLIGHT", {cx-92,cy+43,cx+92,cy+69},
                        {0.73f,0.79f,0.88f,1.0f},12.0f,DWRITE_TEXT_ALIGNMENT_CENTER,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,DWRITE_PARAGRAPH_ALIGNMENT_CENTER,false,L"Segoe UI");
        } else {
            wallpaper_.rect = rect;
            wallpaper_.OnDraw(r);
            r.FillRect(rect, {0.0f, 0.0f, 0.0f, 0.24f});
        }
        r.PopRoundedClip();
        ui::Widget::OnDraw(r);
    }

private:
    bool moon_ = false;
    ui::ImageWidget wallpaper_{"wallpaper-macos.jpg"};
};

// 主预览卡底部 4+1 工具条格位按钮（MingCute SVG + 可选短文案）。
class ToolCell final : public ui::Widget {
public:
    ToolCell(const char* svg, const wchar_t* text, bool sq)
        : text_(text ? text : L""), sq_(sq) {
        ico_.xml = svg ? svg : "";
        fixedH = 52.0f;
        if (sq_) {
            fixedW = 52.0f;
        } else {
            expanding = true;
            flex = 1.0f;
        }
        cursor = ui::CursorKind::Pointer;
        focusable = true;
    }

    void OnDraw(ui::Renderer& r) override {
        if (pressed) {
            r.FillRect(rect, {1.0f, 1.0f, 1.0f, 0.12f});
        } else if (hovered) {
            r.FillRect(rect, {1.0f, 1.0f, 1.0f, 0.06f});
        }
        const float dy = pressed ? 1.0f : 0.0f;
        const float cy = (rect.top + rect.bottom) * 0.5f + dy;
        const D2D1_COLOR_F fg = hovered ? d2d(pal::primary) : d2d(pal::txtPri, 0.92f);

        if (sq_ || text_.empty()) {
            const float cx = (rect.left + rect.right) * 0.5f;
            ico_.Draw(r, {cx - 9.0f, cy - 9.0f, cx + 9.0f, cy + 9.0f}, fg);
            return;
        }

        const float tw = r.MeasureTextWidth(text_, 13.0f, uiFont(), DWRITE_FONT_WEIGHT_NORMAL);
        const float tot = 18.0f + 7.0f + tw;
        const float sx = (rect.left + rect.right - tot) * 0.5f;
        ico_.Draw(r, {sx, cy - 9.0f, sx + 18.0f, cy + 9.0f}, fg);
        r.DrawText(text_, {sx + 25.0f, rect.top + dy, rect.right - 4.0f, rect.bottom + dy},
                   fg, 13.0f, DWRITE_TEXT_ALIGNMENT_LEADING,
                   DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false,
                   uiFont());
    }

    bool OnMouseMove(const ui::MouseEvent& e) override {
        hovered = Contains(e.x, e.y);
        return hovered;
    }

    bool OnMouseDown(const ui::MouseEvent& e) override {
        if (!Contains(e.x, e.y)) return false;
        pressed = true;
        return true;
    }

    bool OnMouseUp(const ui::MouseEvent& e) override {
        const bool was = pressed;
        pressed = false;
        if (was && Contains(e.x, e.y) && onClick) {
            onClick();
            return true;
        }
        return false;
    }

    D2D1_SIZE_F SizeHint() const override { return {sq_ ? 52.0f : 120.0f, 52.0f}; }

private:
    std::wstring text_;
    bool sq_ = false;
    SvgCache ico_;
};

// 下部虚线半透「快速启动」容器。
class DashZone final : public ui::HBoxWidget {
public:
    void OnDraw(ui::Renderer& r) override {
        r.FillRoundedRect(rect, 12.0f, 12.0f, d2d(pal::well, 0.34f));
        drwdash(r, rect, 12.0f, d2d(pal::rim, 0.42f));
        ui::Widget::OnDraw(r);
    }
};

// Hero 底栏 4+1 工具条容器，仅裁剪底部 12 DIP 圆角与顶部 1px 分隔线。
class ToolStrip final : public ui::HBoxWidget {
public:
    ToolStrip() {
        fixedH = 52.0f;
        crossAlign_ = ui::LayoutAlign::Center;
    }

    void OnDraw(ui::Renderer& r) override {
        const float rad = 12.0f;
        r.PushRoundedClip({rect.left, rect.top - rad, rect.right, rect.bottom}, rad, rad);
        r.FillRect(rect, d2d(pal::elev, 0.88f));
        r.DrawLine(rect.left, rect.top + 0.5f, rect.right, rect.top + 0.5f,
                   {1.0f, 1.0f, 1.0f, 0.10f}, 1.0f);
        r.PopRoundedClip();
        ui::Widget::OnDraw(r);
    }
};

// 极简下划线子页签按钮。
class SubTab final : public ui::Widget {
public:
    SubTab(const wchar_t* text, bool active)
        : text_(text ? text : L""), active_(active) {
        fixedH = 34.0f;
        // English uses proportional Latin glyphs, not one full CJK em per character.
        float labelWidth=0;
        for(wchar_t c:text_)labelWidth+=c<128?8.0f:14.0f;
        fixedW=std::max(56.0f,labelWidth+16.0f);
        cursor = ui::CursorKind::Pointer;
        focusable = true;
    }

    void SetActive(bool a) {
        active_ = a;
        ui::GetContext().InvalidateAllWindows();
    }

    void OnDraw(ui::Renderer& r) override {
        const D2D1_COLOR_F fg = active_ ? d2d(pal::primary)
                                        : d2d(pal::txtSec, hovered ? 0.95f : 0.78f);
        r.DrawText(text_, {rect.left, rect.top, rect.right, rect.bottom - 4.0f},
                   fg, 14.0f, DWRITE_TEXT_ALIGNMENT_CENTER,
                   active_ ? DWRITE_FONT_WEIGHT_SEMI_BOLD : DWRITE_FONT_WEIGHT_NORMAL,
                   DWRITE_PARAGRAPH_ALIGNMENT_CENTER, false, uiFont());
        if (active_) {
            const float cx = (rect.left + rect.right) * 0.5f;
            r.FillRoundedRect({cx - 12.0f, rect.bottom - 3.0f, cx + 12.0f, rect.bottom - 0.5f},
                              1.2f, 1.2f, d2d(pal::primary));
        }
    }

    bool OnMouseMove(const ui::MouseEvent& e) override {
        hovered = Contains(e.x, e.y);
        return hovered;
    }

    bool OnMouseDown(const ui::MouseEvent& e) override {
        if (!Contains(e.x, e.y)) return false;
        pressed = true;
        return true;
    }

    bool OnMouseUp(const ui::MouseEvent& e) override {
        const bool was = pressed;
        pressed = false;
        if (was && Contains(e.x, e.y) && onClick) {
            onClick();
            return true;
        }
        return false;
    }

    D2D1_SIZE_F SizeHint() const override { return {fixedW, 34.0f}; }

private:
    std::wstring text_;
    bool active_ = false;
};

// MingCute 只读 20x20 装饰图标槽（用于设置行与设备条目左图标）。
class SvgSlot final : public ui::Widget {
public:
    SvgSlot(const char* svg, UiColor clr, float size = 20.0f, UiColor badgebg = {})
        : clr_(clr), sz_(size), badgebg_(badgebg) {
        ico_.xml = svg ? svg : "";
        const float box = badgebg.a > 0.0f ? (size + 14.0f) : (size + 4.0f);
        fixedW = box;
        fixedH = box;
    }

    void OnDraw(ui::Renderer& r) override {
        const float cx = (rect.left + rect.right) * 0.5f;
        const float cy = (rect.top + rect.bottom) * 0.5f;
        if (badgebg_.a > 0.0f) {
            r.FillRoundedRect(rect, 8.0f, 8.0f, d2d(badgebg_));
        }
        const float h = sz_ * 0.5f;
        ico_.Draw(r, {cx - h, cy - h, cx + h, cy + h}, d2d(clr_));
    }

    D2D1_SIZE_F SizeHint() const override { return {fixedW, fixedH}; }

private:
    SvgCache ico_;
    UiColor clr_{};
    float sz_ = 20.0f;
    UiColor badgebg_{};
};

// 带圆角细边的快速启动图标卡片按钮。
class AddCircle final : public ui::Widget {
public:
    AddCircle(const char* svg, const wchar_t* label)
        : label_(label ? label : L"") {
        ico_.xml = svg ? svg : "";
        fixedW = 92.0f;
        fixedH = 96.0f;
        cursor = ui::CursorKind::Pointer;
        focusable = true;
    }

    void OnDraw(ui::Renderer& r) override {
        const float cx = (rect.left + rect.right) * 0.5f;
        const float dy = pressed ? 1.0f : 0.0f;
        const D2D1_RECT_F circ{cx - 22.0f, rect.top + 8.0f + dy, cx + 22.0f, rect.top + 52.0f + dy};
        r.FillEllipse(circ, d2d(hovered ? pal::primary : pal::elev, hovered ? 0.25f : 0.90f));
        r.DrawEllipse(circ, d2d(hovered ? pal::primary : pal::rim, 0.55f), 1.0f);
        ico_.Draw(r, {cx - 10.0f, rect.top + 20.0f + dy, cx + 10.0f, rect.top + 40.0f + dy},
                  hovered ? d2d(pal::primary) : d2d(pal::txtPri));
        r.DrawText(label_, {rect.left, circ.bottom + 8.0f, rect.right, rect.bottom},
                   hovered ? d2d(pal::primary) : d2d(pal::txtSec), 13.0f,
                   DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_FONT_WEIGHT_NORMAL,
                   DWRITE_PARAGRAPH_ALIGNMENT_NEAR, false, uiFont());
    }

    bool OnMouseMove(const ui::MouseEvent& e) override {
        hovered = Contains(e.x, e.y);
        return hovered;
    }

    bool OnMouseDown(const ui::MouseEvent& e) override {
        if (!Contains(e.x, e.y)) return false;
        pressed = true;
        return true;
    }

    bool OnMouseUp(const ui::MouseEvent& e) override {
        const bool was = pressed;
        pressed = false;
        if (was && Contains(e.x, e.y) && onClick) {
            onClick();
            return true;
        }
        return false;
    }

    D2D1_SIZE_F SizeHint() const override { return {92.0f, 96.0f}; }

private:
    std::wstring label_;
    SvgCache ico_;
};

// 保存等宽自绘控件动态文本。
struct MonoEntry {
    UiWidget hnd = 0;
    std::wstring text;
    UiColor color{};
    float size = 11.0f;
    bool well = false;
};

MonoEntry& mnslot(UiWidget hnd) {
    static std::vector<MonoEntry> entries;
    auto& handles = ui::GetContext().handles;
    entries.erase(std::remove_if(entries.begin(), entries.end(), [&](const MonoEntry& e) {
        return e.hnd != hnd && !handles.LookupRaw(e.hnd);
    }), entries.end());
    for (auto& e : entries) {
        if (e.hnd == hnd) return e;
    }
    entries.push_back({hnd, {}, pal::txtPri, 11.0f, false});
    return entries.back();
}

void drwmono(UiDrawCtx ctx, const std::wstring& text, UiRect rc, UiColor clr, float size, bool centerv) {
    auto* dctx = static_cast<ui::DrawApiContext*>(ctx);
    if (!dctx || dctx->magic != ui::DrawApiContext::kMagic) return;
    const D2D1_RECT_F dr{rc.left, rc.top, rc.right, rc.bottom};
    const auto va = centerv ? DWRITE_PARAGRAPH_ALIGNMENT_CENTER : DWRITE_PARAGRAPH_ALIGNMENT_NEAR;
    if (dctx->recorder) {
        ui::TextStyle st;
        st.color = d2d(clr);
        st.font_size = size;
        st.font_family = L"Consolas";
        st.alignment = DWRITE_TEXT_ALIGNMENT_LEADING;
        st.paragraph_alignment = static_cast<int>(va);
        st.weight = DWRITE_FONT_WEIGHT_NORMAL;
        st.word_wrap = false;
        dctx->recorder->DrawText(text, dr, st);
        return;
    }
    if (dctx->renderer) {
        dctx->renderer->DrawText(text, dr, d2d(clr), size, DWRITE_TEXT_ALIGNMENT_LEADING,
                                 DWRITE_FONT_WEIGHT_NORMAL, va, false, L"Consolas");
    }
}

void drwwell(UiWidget w, UiDrawCtx ctx, UiRect rc, void*) {
    const auto& entry = mnslot(w);
    if (entry.well) {
        ui_draw_fill_rounded_rect(ctx, rc, 8.0f, 8.0f, pal::well);
        ui_draw_rounded_rect(ctx, rc, 8.0f, 8.0f, pal::line, 1.0f);
        UiRect inner{rc.left + 12.0f, rc.top + 2.0f, rc.right - 12.0f, rc.bottom - 2.0f};
        drwmono(ctx, entry.text, inner, entry.color, entry.size, true);
    } else {
        drwmono(ctx, entry.text, rc, entry.color, entry.size, true);
    }
}

float txtspan(const wchar_t* text) {
    if (!text) return 0.0f;
    float sum = 0.0f;
    for (const wchar_t* p = text; *p; ++p) {
        sum += (*p < 0x80) ? 9.0f : 15.0f;
    }
    return sum;
}

}  // namespace

// The title bar and both About pictures use exactly one embedded icon resource.
bool drawAppIcon(ui::Renderer& r,const D2D1_RECT_F& dest) {
    constexpr uint64_t generation=(std::numeric_limits<uint64_t>::max)()-2;
    static ui::ResourceKey key{};
    static bool attempted=false;
    if(key.IsValid()&&!ui::GlobalResourceStore().Acquire(key)){key={};attempted=false;}
    if(!key.IsValid()&&!attempted){
        attempted=true;
        if(auto icon=static_cast<HICON>(LoadImageW(GetModuleHandleW(nullptr),MAKEINTRESOURCEW(1),
                                                   IMAGE_ICON,128,128,LR_DEFAULTCOLOR))){
            std::vector<uint8_t> pixels;int w=0,h=0,stride=0;
            const bool decoded=r.DecodeHICONToBgraPremul(icon,pixels,w,h,stride);
            DestroyIcon(icon);
            if(decoded)key=ownImagePixels(ui::ResourceKind::Icon,generation,w,h,stride,std::move(pixels));
        }
    }
    if(!key.IsValid())return false;
    r.DrawImageResource(key,dest,ui::ImageSampling::HighQualityCubic);
    return true;
}

// 将主线程挂接到物理交互桌面 WinSta0\Default。
void atcdsk() {
    if (const HDESK hdesk = OpenDesktopW(L"Default", 0, FALSE, 0x01FF)) {
        SetThreadDesktop(hdesk);
    }
}

// 为窗口启用或刷新 Windows 11 深色 Acrylic 亚克力系统毛玻璃效果并屏蔽强调色标题栏条带。
void aplacr(HWND hwnd, bool enabled) {
    if (!hwnd) return;
    const BOOL dark = enabled ? TRUE : FALSE;
    DwmSetWindowAttribute(hwnd, 20, &dark, sizeof(dark));
    const DWORD capNone = enabled ? 0xFFFFFFFEu : 0xFFFFFFFFu;
    DwmSetWindowAttribute(hwnd, 35, &capNone, sizeof(capNone));
    const COLORREF brdClr = enabled ? RGB(0x3B, 0x33, 0x2E) : 0xFFFFFFFFu;
    DwmSetWindowAttribute(hwnd, 34, &brdClr, sizeof(brdClr));
    const int backdrop = enabled ? 3 : 1;
    DwmSetWindowAttribute(hwnd, 38, &backdrop, sizeof(backdrop));
    const MARGINS margins = enabled ? MARGINS{-1, -1, -1, -1} : MARGINS{0, 0, 1, 0};
    DwmExtendFrameIntoClientArea(hwnd, &margins);
}

// 将宿主窗口渲染目标切换为 DirectComposition 预乘透明交换链，并关闭四角直角描边。
void setcomp(UiWindow win) {
    iwmeiui::tooltipTheme(win, pal::elev, pal::rim, pal::txtPri);
    ::theme::Current().windowBorder = {0.0f, 0.0f, 0.0f, 0.0f};
    ::theme::Current().titleBarBg = {0.0f, 0.0f, 0.0f, 0.0f};
    auto* native = ui::GetContext().GetWindow(win);
    if (!native || !native->Handle()) return;
    ui::RenderThread::Instance().RegisterWindow(
        ui::RenderWindowId{win, 1}, native->Handle(), ui::RenderSurfaceKind::LayeredComposition);
}

// 注册内嵌壁纸，图片控件在首次绘制时解码。
bool regwalls() {
    const HMODULE exe = GetModuleHandleW(nullptr);
    const auto regwall = [exe](const wchar_t* id, const char* name) {
        const HRSRC resource = FindResourceW(exe, id, RT_RCDATA);
        if (!resource) return false;
        const HGLOBAL data = LoadResource(exe, resource);
        const void* bytes = data ? LockResource(data) : nullptr;
        const DWORD size = SizeofResource(exe, resource);
        if (!bytes || !size) return false;
        ui_asset_register_blob(name, bytes, size);
        return true;
    };
    const bool mac = regwall(L"MACOS_WALLPAPER", "wallpaper-macos.jpg");
    const bool win = regwall(L"WINDOWS_WALLPAPER", "wallpaper-windows.jpg");
    return mac && win;
}

// 启用宿主窗口键盘 Tab 焦点导航。
void settabnav(UiWindow win) {
    if (auto* native = ui::GetContext().GetWindow(win)) {
        native->tabNavigationEnabled_ = true;
    }
}

// 后台停绘时刷新 GPU 缓冲并裁剪进程工作集内存。
void trmbg(UiWindow win, bool trimws) {
    if (win) {
        if (auto* native = ui::GetContext().GetWindow(win)) {
            native->GetRenderer().FlushAndTrimGpu();
        }
    }
    if (trimws) {
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), static_cast<SIZE_T>(-1),
                                   static_cast<SIZE_T>(-1), 0);
    }
}

// 创建透明无边框 48 DIP MingCute 标题栏。
UiWidget mktitle(const wchar_t* appname) {
    auto ptr = std::make_shared<MrgTtl>(appname ? appname : L"Mirrorage", ico::kLogo);
    const UiWidget hnd = regw(ptr);
    if (const UiWidget minb = ui_widget_find_by_id(hnd, "_caption_min")) {
        ui_titlebar_caption_button_set_svg(minb, ico::kMin);
        ui_widget_set_tooltip(minb, tr(L"最小化",L"Minimize"));
    }
    if (const UiWidget maxb = ui_widget_find_by_id(hnd, "_caption_max")) {
        ui_titlebar_caption_button_set_svg(maxb, ico::kMax);
        ui_widget_set_tooltip(maxb, tr(L"最大化或还原",L"Maximize or restore"));
    }
    if (const UiWidget clsb = ui_widget_find_by_id(hnd, "_caption_close")) {
        ui_titlebar_caption_button_set_svg(clsb, ico::kClose);
        ui_widget_set_tooltip(clsb, tr(L"关闭",L"Close"));
    }
    return hnd;
}

// 创建右侧左上角 12 DIP 圆角的半透工作区底板。
UiWidget mkpane() {
    auto ptr = std::make_shared<MrgPane>();
    const UiWidget hnd = regw(ptr);
    ui_widget_set_expand(hnd, 1);
    ui_widget_set_padding(hnd, 20.0f, 36.0f, 20.0f, 36.0f);
    ui_widget_set_gap(hnd, 0.0f);
    return hnd;
}

// 创建垂直居中对齐的横向布局容器。
UiWidget mkhbox(float gap) {
    const UiWidget hnd = ui_hbox();
    ui_widget_set_gap(hnd, gap);
    static_cast<ui::HBoxWidget*>(ui::GetContext().handles.LookupRaw(hnd))->crossAlign_ = ui::LayoutAlign::Center;
    return hnd;
}

// 创建带双层阴影与亮顶缘的深色玻璃单层卡片。
UiWidget crdgls(bool elevated) {
    const UiWidget hnd = ui_vbox();
    auto& w = surf(hnd, {pal::elev.r, pal::elev.g, pal::elev.b, elevated ? 0.62f : 0.52f},
                   12.0f, {pal::rim.r, pal::rim.g, pal::rim.b, 0.30f});
    w.css.borderWidth = 1.0f;
    w.boxShadows = {
        {0.0f, 6.0f, 14.0f, 0.0f, {0.0f, 0.0f, 0.0f, elevated ? 0.30f : 0.22f}, false},
        {0.0f, 1.5f, 0.0f, 0.0f, d2d(pal::rim, 0.30f), true},
    };
    ui_widget_set_padding_uniform(hnd, 18.0f);
    ui_widget_set_gap(hnd, 12.0f);
    return hnd;
}

// 创建对齐 UU远程设置页风格的 60 DIP 单层设置行卡片。
UiWidget setrow(const char* svg, const wchar_t* title, UiWidget ctrl, const wchar_t* tip, UiColor badgebg, UiWidget leading) {
    const UiWidget row = mkhbox(4.0f);
    auto& w = surf(row, {pal::elev.r, pal::elev.g, pal::elev.b, 0.52f},
                   12.0f, {pal::rim.r, pal::rim.g, pal::rim.b, 0.26f});
    w.css.borderWidth = 1.0f;
    w.boxShadows = {
        {0.0f, 1.5f, 0.0f, 0.0f, d2d(pal::rim, 0.22f), true},
    };
    ui_widget_set_height(row, 60.0f);
    ui_widget_set_padding(row, 16.0f, 0.0f, 16.0f, 0.0f);

    if(leading) ui_widget_add_child(row,leading);
    else if (svg && *svg) {
        const UiColor fg = (badgebg.a > 0.0f) ? UiColor{1.0f, 1.0f, 1.0f, 0.96f} : pal::txtSec;
        const float sz = (badgebg.a > 0.0f) ? 18.0f : 20.0f;
        ui_widget_add_child(row, regw(std::make_shared<SvgSlot>(svg, fg, sz, badgebg)));
    }
    if(title){
        const UiWidget ttl = lbl(row, title, 14.0f, pal::txtPri, false);
        ui_widget_set_expand(ttl, 1);
    }
    if (ctrl) ui_widget_add_child(row, ctrl);
    // 说明放行级 tooltip，避免覆盖控件自身的操作提示。
    if (tip && *tip) iwmeiui::tooltip(row, tip);
    return row;
}

// 创建侧栏可折叠分组头。
UiWidget navgrp(const char* svg, const wchar_t* title, bool expanded) {
    return regw(std::make_shared<NavGrp>(svg, title, expanded));
}

// 切换侧栏分组头折叠方向图标。
void navgrpset(UiWidget hdr, bool expanded) {
    if (auto* g = dynamic_cast<NavGrp*>(ui::GetContext().handles.LookupRaw(hdr))) {
        g->SetExpanded(expanded);
    }
}

// 创建侧栏条目行。
UiWidget navitem(const char* svg, const wchar_t* title, bool hasdot, int state, bool sel) {
    return regw(std::make_shared<NavRow>(svg, title, hasdot, state, sel));
}

// 更新侧栏条目的选中与在线指示态。
void navsel(UiWidget row, bool sel, int state) {
    if (auto* r = dynamic_cast<NavRow*>(ui::GetContext().handles.LookupRaw(row))) {
        r->UpdateState(sel, state);
    }
}

// 创建顶部在线状态深色胶囊。
UiWidget sttspill(const wchar_t* text, int level) {
    const UiWidget box = ui_hbox();
    ui_widget_set_height(box, 26.0f);
    ui_widget_set_padding(box, 10.0f, 0.0f, 12.0f, 0.0f);
    ui_widget_set_gap(box, 6.0f);
    static_cast<ui::HBoxWidget*>(ui::GetContext().handles.LookupRaw(box))->crossAlign_ = ui::LayoutAlign::Center;

    const UiWidget dot = ui_vbox();
    ui_widget_set_size(dot, 7.0f, 7.0f);
    ui_widget_add_child(box, dot);
    lbl(box, text, 12.0f, pal::txtPri, true);
    pillupd(box, text, level);
    return box;
}

// 更新状态胶囊的语义色与文本。
void pillupd(UiWidget pill, const wchar_t* text, int level) {
    auto& w = surf(pill, {pal::night.r, pal::night.g, pal::night.b, 0.88f}, 13.0f,
                   {pal::rim.r, pal::rim.g, pal::rim.b, 0.35f});
    w.css.borderWidth = 1.0f;
    UiColor dotclr = pal::txtSec;
    if (level == 1) dotclr = pal::success;
    else if (level == 2) dotclr = pal::primary;
    else if (level == 3) dotclr = pal::error;
    if (w.Children().size() >= 2) {
        w.Children()[0]->bgColor = d2d(dotclr);
        w.Children()[0]->css.borderRadius = 3.5f;
        if (auto* l = dynamic_cast<ui::LabelWidget*>(w.Children()[1].get())) {
            l->SetText(text ? text : L"");
        }
    }
    ui::GetContext().InvalidateAllWindows();
}

namespace {
// A server-supplied cover is a thumbnail, not a full-resolution viewer. Scale in WIC
// before copying any pixels into the CPU/display-list resource. Premultiply before
// downsampling so translucent PNG edges retain their original appearance.
bool coverThumbnail(ui::Renderer& r,const std::wstring& path,UINT maxW,UINT maxH,
                    std::vector<uint8_t>& pixels,int& width,int& height,float& ratio) {
    auto* wic=r.WIC();if(!wic||!maxW||!maxH)return false;
    using Microsoft::WRL::ComPtr;
    ComPtr<IWICBitmapDecoder> decoder;ComPtr<IWICBitmapFrameDecode> frame;
    ComPtr<IWICFormatConverter> converter;ComPtr<IWICBitmapScaler> scaler;
    if(FAILED(wic->CreateDecoderFromFilename(path.c_str(),nullptr,GENERIC_READ,
             WICDecodeMetadataCacheOnDemand,&decoder))||FAILED(decoder->GetFrame(0,&frame)))return false;
    UINT sw=0,sh=0;
    if(FAILED(frame->GetSize(&sw,&sh))||!sw||!sh||
       static_cast<uint64_t>(sw)*sh>16ULL*1024*1024)return false;
    ratio=static_cast<float>(sw)/sh;
    if(FAILED(wic->CreateFormatConverter(&converter))||
       FAILED(converter->Initialize(frame.Get(),GUID_WICPixelFormat32bppPBGRA,
                                    WICBitmapDitherTypeNone,nullptr,0,WICBitmapPaletteTypeCustom)))return false;
    const auto scale=std::min({1.0,static_cast<double>(maxW)/sw,static_cast<double>(maxH)/sh});
    const UINT w=std::max(1u,static_cast<UINT>(std::lround(sw*scale)));
    const UINT h=std::max(1u,static_cast<UINT>(std::lround(sh*scale)));
    IWICBitmapSource* source=converter.Get();
    if(w!=sw||h!=sh){
        if(FAILED(wic->CreateBitmapScaler(&scaler))||
           FAILED(scaler->Initialize(source,w,h,WICBitmapInterpolationModeFant)))return false;
        source=scaler.Get();
    }
    pixels.resize(static_cast<size_t>(w)*h*4);
    if(FAILED(source->CopyPixels(nullptr,w*4,static_cast<UINT>(pixels.size()),pixels.data())))return false;
    width=static_cast<int>(w);height=static_cast<int>(h);return true;
}

// Different Sunshine app IDs can point to precisely the same cover. Intern only
// the already-small premultiplied pixels, checking dimensions and bytes even on
// a hash collision. The weak table never keeps a deleted/off-host cover alive.
struct PosterImage {
    explicit PosterImage(ui::ResourceKey resource):key(resource){}
    ~PosterImage(){ui::GlobalResourceStore().Remove(key);}
    ui::ResourceKey key;
    Microsoft::WRL::ComPtr<ID2D1Bitmap> directBitmap;
    ID2D1DeviceContext* directContext=nullptr;
};
std::shared_ptr<PosterImage> sharedCoverImage(int w,int h,std::vector<uint8_t>&& pixels){
    if(w<=0||h<=0||pixels.size()!=static_cast<size_t>(w)*h*4)return {};
    static std::unordered_multimap<size_t,std::weak_ptr<PosterImage>> images;
    static unsigned calls=0;
    if((++calls&31)==0)for(auto it=images.begin();it!=images.end();){
        if(it->second.expired())it=images.erase(it);else ++it;
    }
    const auto hash=std::hash<std::string_view>{}({reinterpret_cast<const char*>(pixels.data()),pixels.size()});
    const auto range=images.equal_range(hash);
    for(auto it=range.first;it!=range.second;++it)if(auto image=it->second.lock()){
        const auto res=ui::GlobalResourceStore().Acquire(image->key);
        if(res&&res->width==w&&res->height==h&&res->bytes&&res->bytes->size()==pixels.size()&&
           std::memcmp(res->bytes->data(),pixels.data(),pixels.size())==0)return image;
    }
    const auto key=ownImagePixels(ui::ResourceKind::Bitmap,1,w,h,w*4,std::move(pixels));
    if(!key.IsValid())return {};
    auto image=std::make_shared<PosterImage>(key);images.emplace(hash,image);return image;
}
}

// The picture and its caption are one focusable button, including the fallback.
class MoonPoster final : public ui::ButtonWidget {
public:
    MoonPoster(const std::wstring& title,const std::wstring& path,bool running,HWND hwnd):
        ui::ButtonWidget(title),path_(path),hwnd_(hwnd),running_(running) { fixedW=132; fixedH=204; }
    D2D1_SIZE_F SizeHint() const override { return {132,204}; }
    bool HasArt() const {return image_&&image_->key.IsValid();}
    void SetRunning(bool running){if(running_!=running){running_=running;ui::GetContext().InvalidateAllWindows();}}
    bool OnKeyDown(int key) override {
        if ((key==VK_RETURN || key==VK_SPACE) && onClick) {onClick();return true;}
        return ui::ButtonWidget::OnKeyDown(key);
    }
    void OnDraw(ui::Renderer& r) override {
        const D2D1_RECT_F art{rect.left+2,rect.top+2,rect.right-2,rect.bottom-31};
        if(art.right<=art.left||art.bottom<=art.top)return;
        const UINT dpi=std::max(96u,GetDpiForWindow(hwnd_));
        if(HasArt()&&!ui::GlobalResourceStore().Acquire(image_->key)){
            image_.reset();attemptedDpi_=0;
        }
        if(attemptedDpi_!=dpi&&!path_.empty()){
            attemptedDpi_=dpi;
            const UINT maxW=static_cast<UINT>(std::ceil((art.right-art.left)*dpi/96.0));
            const UINT maxH=static_cast<UINT>(std::ceil((art.bottom-art.top)*dpi/96.0));
            std::vector<uint8_t> pixels;int w=0,h=0;float ratio=1;
            if(coverThumbnail(r,path_,maxW,maxH,pixels,w,h,ratio)){
                auto next=sharedCoverImage(w,h,std::move(pixels));
                if(next){image_=std::move(next);ratio_=ratio;}
            }
        }
        constexpr float radius=10.0f;
        // 和主机 Hero 的 box-shadow 一样，只对圆角轮廓执行原生 D2D 投影；
        // 不模糊、不复制封面像素，不增加逐卡位图、动画或缓存失效。
        auto shadow=art;
        shadow.top+=kHeroElevation.offsetY;shadow.bottom+=kHeroElevation.offsetY;
        r.DrawBlurredRoundedRect(shadow,radius,radius,kHeroElevation.blur,kHeroElevation.color);
        r.FillRoundedRect(art,radius,radius,d2d(pal::well));
        r.PushRoundedClip(art,radius,radius);
        if (HasArt()) {
            const float h=std::min(art.bottom-art.top,(art.right-art.left)/ratio_);
            const float w=h*ratio_, x=(art.right+art.left-w)*.5f,y=(art.bottom+art.top-h)*.5f;
            const D2D1_RECT_F dest{x,y,x+w,y+h};
            if(r.IsRecordingDisplayList()){
                // The present thread already owns the one GPU texture for this key.
                image_->directBitmap.Reset();image_->directContext=nullptr;
                r.RecordImage(image_->key,dest,ui::ImageSampling::HighQualityCubic);
            }else if(r.RT()){
                // Synchronous fallback uses the same CPU thumbnail and one device bitmap.
                if(image_->directContext!=r.RT()){image_->directBitmap.Reset();image_->directContext=r.RT();}
                if(!image_->directBitmap)if(auto res=ui::GlobalResourceStore().Acquire(image_->key))
                    image_->directBitmap=r.CreateBitmapFromPixels(res->bytes->data(),res->width,res->height,res->stride);
                if(image_->directBitmap)r.DrawBitmapHQ(image_->directBitmap.Get(),dest);
            }
        } else {
            r.DrawText(Text(),{art.left+7,art.top,art.right-7,art.bottom},d2d(pal::txtSec),
                       16,DWRITE_TEXT_ALIGNMENT_CENTER,DWRITE_FONT_WEIGHT_SEMI_BOLD,DWRITE_PARAGRAPH_ALIGNMENT_CENTER,true,uiFont());
        }
        if(running_) {
            const D2D1_RECT_F tag{art.left+6,art.top+6,art.left+58,art.top+27};
            r.FillRoundedRect(tag,5,5,{0.06f,0.18f,0.20f,0.92f});
            r.DrawText(tr(L"继续",L"Resume"),{tag.left,tag.top,tag.right,tag.bottom},d2d(pal::txtPri),12,
                  DWRITE_TEXT_ALIGNMENT_CENTER,DWRITE_FONT_WEIGHT_SEMI_BOLD,DWRITE_PARAGRAPH_ALIGNMENT_CENTER,false,uiFont());
        }
        r.PopRoundedClip();
        r.DrawRoundedRect(art,radius,radius,d2d(hovered||focused_?pal::orangeHi:pal::line),hovered||focused_?2.0f:1.0f);
        r.DrawText(Text(),{rect.left+2,art.bottom+2,rect.right-2,rect.bottom},d2d(pal::txtPri),13,
                   DWRITE_TEXT_ALIGNMENT_CENTER,DWRITE_FONT_WEIGHT_SEMI_BOLD,DWRITE_PARAGRAPH_ALIGNMENT_CENTER,false,uiFont());
    }
private:
    std::wstring path_;HWND hwnd_{};bool running_=false;UINT attemptedDpi_=0;float ratio_=1;
    std::shared_ptr<PosterImage> image_;
};
UiWidget moonPoster(const std::wstring& title,const std::wstring& path,bool running,HWND hwnd) {
    return regw(std::make_shared<MoonPoster>(title,path,running,hwnd));
}
bool moonPosterHasArt(UiWidget card) {
    auto* poster=dynamic_cast<MoonPoster*>(ui::GetContext().handles.LookupRaw(card));
    return poster && poster->HasArt();
}
void moonPosterSetRunning(UiWidget card,bool running){
    if(auto* poster=dynamic_cast<MoonPoster*>(ui::GetContext().handles.LookupRaw(card)))poster->SetRunning(running);
}
bool testMoonPosterResources(){
    // Same content under different app IDs shares storage; refresh with different
    // pixels or dimensions must never alias. The last card owns the lifetime.
    auto a=sharedCoverImage(2,2,std::vector<uint8_t>(16,37));
    auto b=sharedCoverImage(2,2,std::vector<uint8_t>(16,37));
    auto changed=sharedCoverImage(2,2,std::vector<uint8_t>(16,38));
    auto reshaped=sharedCoverImage(1,4,std::vector<uint8_t>(16,37));
    if(!a||!b||!changed||!reshaped||a!=b||a==changed||a==reshaped)return false;
    auto key=a->key;a.reset();
    if(!ui::GlobalResourceStore().Acquire(key))return false;
    b.reset();
    return !ui::GlobalResourceStore().Acquire(key)&&
            ui::GlobalResourceStore().Acquire(changed->key)&&ui::GlobalResourceStore().Acquire(reshaped->key);
}

// 构建单层 Hero 预览卡及其上舞台、主进入桌面按钮。
UiWidget mkhero(UiWidget& cta) {
    const UiWidget card = ui_vbox();
    auto& cw = surf(card, {pal::ink.r, pal::ink.g, pal::ink.b, 0.86f}, 12.0f,
                    {pal::rim.r, pal::rim.g, pal::rim.b, 0.34f});
    cw.css.borderWidth = 1.0f;
    cw.boxShadows = {
        kHeroElevation,
        {0.0f, 1.5f, 0.0f, 0.0f, d2d(pal::rim, 0.36f), true},
    };
    ui_widget_set_height(card, 288.0f);
    ui_widget_set_gap(card, 0.0f);

    auto stagePtr = std::make_shared<HeroStg>();
    const UiWidget stage = regw(stagePtr);
    ui_widget_set_padding(stage, 0.0f, 0.0f, 18.0f, 0.0f);
    static_cast<ui::VBoxWidget*>(stagePtr.get())->crossAlign_ = ui::LayoutAlign::Center;
    ui_widget_add_child(stage, ui_spacer(0));

    // 桌面入口保持文字样式与键盘焦点。
    cta = lbl(stage, tr(L"进入桌面",L"Open desktop"), 16.0f, pal::txtPri, true);
    auto* entry = static_cast<ui::LabelWidget*>(ui::GetContext().handles.LookupRaw(cta));
    entry->cursor = ui::CursorKind::Pointer;
    entry->focusable = true;
    entry->SetTextColorFn([entry] {
        return d2d(entry->hovered || entry->focused_ ? pal::orangeHi : pal::txtPri);
    });
    ui_widget_set_size(cta, 144.0f, 38.0f);
    ui_label_set_align(cta, 2);
    ui_widget_add_child(card, stage);
    return card;
}

// 更新主机预览的系统壁纸。
void herowall(UiWidget hero, int protocol) {
    auto* card = ui::GetContext().handles.LookupRaw(hero);
    if (card && !card->Children().empty()) {
        static_cast<HeroStg*>(card->Children().front().get())->SetProtocol(protocol);
    }
}

// 创建贴合 Hero 卡片底缘的 4+1 工具条容器。
UiWidget mktools() {
    const UiWidget hnd = regw(std::make_shared<ToolStrip>());
    ui_widget_set_gap(hnd, 0.0f);
    return hnd;
}

// 创建 Hero 底部 4+1 工具条动作单元。
UiWidget mktlbtn(const char* svg, const wchar_t* text, const wchar_t* tip) {
    const bool sq = (!text || !*text);
    const UiWidget hnd = regw(std::make_shared<ToolCell>(svg, text, sq));
    if (tip && *tip) ui_widget_set_tooltip(hnd, tip);
    return hnd;
}

// 创建虚线「快速启动」容器并返回内容行与加号触发器。
UiWidget mkdash(UiWidget& inner, UiWidget& addbtn) {
    auto zonePtr = std::make_shared<DashZone>();
    const UiWidget zone = regw(zonePtr);
    ui_widget_set_height(zone, 152.0f);
    ui_widget_set_padding(zone, 16.0f, 20.0f, 16.0f, 20.0f);
    ui_widget_set_gap(zone, 14.0f);
    zonePtr->crossAlign_ = ui::LayoutAlign::Center;
    ui_widget_add_child(zone, ui_spacer(0));

    inner = ui_hbox();
    ui_widget_set_gap(inner, 12.0f);
    static_cast<ui::HBoxWidget*>(ui::GetContext().handles.LookupRaw(inner))->crossAlign_ = ui::LayoutAlign::Center;
    ui_widget_add_child(zone, inner);

    addbtn = regw(std::make_shared<AddCircle>(ico::kAdd, tr(L"添加",L"Add")));
    ui_widget_set_tooltip(addbtn, tr(L"添加一键启动预设方案",L"Add a quick-launch preset"));
    ui_widget_add_child(zone, addbtn);
    ui_widget_add_child(zone, ui_spacer(0));
    return zone;
}

// 创建极简下划线分段页签。
UiWidget mksubtab(const wchar_t* text, bool active) {
    return regw(std::make_shared<SubTab>(text, active));
}

// 切换下划线分段页签激活状态。
void subsel(UiWidget tab, bool active) {
    if (auto* t = dynamic_cast<SubTab*>(ui::GetContext().handles.LookupRaw(tab))) {
        t->SetActive(active);
    }
}

// 创建 MingCute SVG 透明/玻璃图标按钮。
UiWidget icoact(const char* svg, const wchar_t* tip, bool accent) {
    const UiWidget btn = ui_icon_button(svg ? svg : ico::kInfo, 1);
    ui_widget_set_size(btn, 32.0f, 32.0f);
    ui_icon_button_set_icon_padding(btn, 7.0f);
    ui_icon_button_set_icon_color(btn, accent ? pal::primary : pal::txtSec);
    if (tip && *tip) ui_widget_set_tooltip(btn, tip);
    return btn;
}

// 创建主次胶囊按钮（遵循深色玻璃与机械下缘触感）。
UiWidget bttn(const wchar_t* text, bool primary) {
    const UiWidget hnd = ui_button(text);
    const UiColor bg = primary ? pal::primary : UiColor{pal::elev.r, pal::elev.g, pal::elev.b, 0.92f};
    const UiColor edge = primary ? pal::orangeInk : UiColor{pal::rim.r, pal::rim.g, pal::rim.b, 0.40f};
    auto* button = &surf(hnd, bg, 18.0f, edge, edge);
    ui_widget_set_height(hnd, 36.0f);
    button->minW = 92.0f;
    button->boxShadow.offsetY = 1.5f;
    button->recomputeStyle = [button](uint32_t) {
        button->boxShadow.set = !button->pressed;
        button->transformY = button->pressed ? 1.0f : 0.0f;
    };
    ui_button_set_font_size(hnd, 13.5f);
    ui_button_set_text_color(hnd, primary ? pal::night : pal::txtPri);
    return hnd;
}

// 创建暗夜凹槽单行输入框。
UiWidget txtin(const wchar_t* placeholder) {
    const UiWidget hnd = ui_text_input(placeholder);
    auto& w = surf(hnd, {pal::well.r, pal::well.g, pal::well.b, 0.78f}, 8.0f, pal::line);
    w.css.borderWidth = 1.0f;
    ui_widget_set_height(hnd, 38.0f);
    ui_widget_set_font_size(hnd, 13.5f);
    ui_widget_set_text_color(hnd, pal::txtPri);
    w.css.hasPlaceholderColor = w.css.hasCaretColor = true;
    w.css.placeholderColor = d2d(pal::txtSec, 0.72f);
    w.css.caretColor = d2d(pal::orangeHi);
    w.css.hasSelTextBg = w.css.hasSelTextFg = true;
    w.css.selTextBg = d2d(pal::orangeMist);
    w.css.selTextFg = d2d(pal::txtPri);
    auto* ptr = &w;
    w.recomputeStyle = [ptr](uint32_t) {
        ptr->css.borderWidth = ptr->focused_ ? 1.5f : 1.0f;
        ptr->css.borderColor = d2d(ptr->focused_ ? pal::primary : pal::line);
    };
    return hnd;
}

// 创建带掩码与防复制的密码输入框。
UiWidget pswdin(const wchar_t* placeholder) {
    const UiWidget hnd = txtin(placeholder);
    ui_text_input_set_password(hnd, 1);
    return hnd;
}

// 创建内凹暗夜只读日志多行区。
UiWidget txtarea(const wchar_t* placeholder, bool readonly) {
    const UiWidget hnd = ui_text_area(placeholder);
    surf(hnd, {pal::well.r, pal::well.g, pal::well.b, 0.88f}, 10.0f, pal::line);
    ui_widget_set_font_size(hnd, 12.0f);
    ui_widget_set_text_color(hnd, pal::txtPri);
    ui_text_area_set_read_only(hnd, readonly ? 1 : 0);
    return hnd;
}

// 创建暗夜磨砂下拉选择器。
UiWidget cmbbx(const wchar_t* const* items, int count) {
    const UiWidget hnd = ui_combobox(nullptr, 0);
    if (items && count > 0) {
        std::vector<std::wstring> vec;
        vec.reserve(static_cast<size_t>(count));
        for (int i = 0; i < count; ++i) vec.emplace_back(items[i] ? items[i] : L"");
        cmbitms(hnd, vec, 0);
    }
    auto& w = surf(hnd, {pal::well.r, pal::well.g, pal::well.b, 0.78f}, 8.0f, pal::line);
    ui_widget_set_height(hnd, 34.0f);
    ui_widget_set_font_size(hnd, 13.0f);
    ui_widget_set_text_color(hnd, pal::txtPri);
    w.css.hasAccent = true;
    w.css.accent = d2d(pal::primary);
    w.css.hasSelectedBg = true;
    w.css.selectedBg = d2d(pal::orangeMist);
    w.css.hasSelectedColor = true;
    w.css.selectedColor = d2d(pal::txtPri);
    w.css.borderWidth = 1.0f;
    auto* ptr = &w;
    w.recomputeStyle = [ptr](uint32_t) {
        ptr->css.borderWidth = ptr->focused_ ? 1.5f : 1.0f;
        ptr->css.borderColor = d2d(ptr->focused_ ? pal::primary : pal::line);
    };
    return hnd;
}

// 替换下拉选择器选项列表与选中索引。
void cmbitms(UiWidget box, const std::vector<std::wstring>& items, int sel) {
    if (auto* combo = dynamic_cast<ui::ComboBoxWidget*>(ui::GetContext().handles.LookupRaw(box))) {
        combo->SetItems(items);
        if (!items.empty()) {
            const int clamped = (sel >= 0 && sel < static_cast<int>(items.size())) ? sel : 0;
            combo->SetSelectedIndex(clamped);
        }
        ui::GetContext().InvalidateAllWindows();
    }
}

// 创建带自适配宽度与高亮青滑道的开关。
UiWidget tgglw(const wchar_t* text) {
    const UiWidget hnd = ui_toggle(text);
    ui_widget_set_height(hnd, 34.0f);
    ui_widget_set_font_size(hnd, 13.5f);
    ui_widget_set_text_color(hnd, pal::txtPri);
    auto& w = *ui::GetContext().handles.LookupRaw(hnd);
    w.css.hasAccent = true;
    w.css.accent = d2d(pal::primary);
    w.minW = (text && *text) ? (42.0f + txtspan(text) + 12.0f) : 46.0f;
    w.fixedW = w.minW;
    return hnd;
}

// 创建进度条。
UiWidget prgss() {
    const UiWidget hnd = ui_progress_bar(0.0f, 100.0f, 0.0f);
    auto& w = surf(hnd, pal::well, 4.0f);
    w.css.hasAccent = true;
    w.css.accent = d2d(pal::primary);
    ui_widget_set_height(hnd, 6.0f);
    return hnd;
}

// 创建带视口裁剪的滚动容器。
UiWidget scrlv() {
    const UiWidget hnd = ui_scroll_view();
    ui_widget_set_expand(hnd, 1);
    return hnd;
}

// Extend only the gallery's scroll clip to leave room for the soft shadow.
// Equal padding keeps the original card alignment, available width and row positions.
UiWidget moonGalleryScroll() {
    const UiWidget hnd=scrlv();
    auto& scroll=*ui::GetContext().handles.LookupRaw(hnd);
    constexpr float side=18.0f,top=12.0f;
    scroll.marginL=-side;scroll.marginR=-side;scroll.marginT=-top;
    ui_widget_set_padding(hnd,side,top,side,0.0f);
    return hnd;
}

// 向容器添加文本标签。
UiWidget lbl(UiWidget parent, const wchar_t* text, float size, UiColor color, bool bold) {
    const UiWidget hnd = ui_label(text ? text : L"");
    ui_label_set_font_size(hnd, size);
    ui_label_set_text_color(hnd, color);
    ui_label_set_bold(hnd, bold);
    if (parent) ui_widget_add_child(parent, hnd);
    return hnd;
}

// 向容器添加 Consolas 等宽指标标签。
UiWidget lblmono(UiWidget parent, const wchar_t* text, float size, UiColor color) {
    const UiWidget hnd = ui_custom();
    auto& entry = mnslot(hnd);
    entry.text = text ? text : L"";
    entry.color = color;
    entry.size = size;
    entry.well = false;
    ui_widget_set_height(hnd, size + 6.0f);
    ui_custom_on_draw(hnd, drwwell, nullptr);
    if (parent) ui_widget_add_child(parent, hnd);
    return hnd;
}

// 更新等宽指标标签内容。
void mnlbltxt(UiWidget label, const std::wstring& text) {
    mnslot(label).text = text;
    ui::GetContext().InvalidateAllWindows();
}

// 创建下凹等宽指标显示槽。
UiWidget wellbox(const wchar_t* text) {
    const UiWidget hnd = ui_custom();
    auto& entry = mnslot(hnd);
    entry.text = text ? text : L"";
    entry.color = pal::txtPri;
    entry.size = 11.5f;
    entry.well = true;
    ui_widget_set_height(hnd, 34.0f);
    ui_custom_on_draw(hnd, drwwell, nullptr);
    return hnd;
}

// 更新下凹等宽指标槽内容。
void welltxt(UiWidget box, const std::wstring& text) {
    mnslot(box).text = text;
    ui::GetContext().InvalidateAllWindows();
}

// 创建「快速启动」区内的快捷预设磁贴（带移除图标）。
UiWidget qcktile(const char* svg, const wchar_t* title, const wchar_t* tip, UiWidget& rmbtn) {
    const UiWidget card = ui_vbox();
    auto& w = surf(card, {pal::elev.r, pal::elev.g, pal::elev.b, 0.84f},
                   10.0f, {pal::rim.r, pal::rim.g, pal::rim.b, 0.30f});
    w.css.borderWidth = 1.0f;
    w.cursor = ui::CursorKind::Pointer;
    w.focusable = true;
    ui_widget_set_size(card, 128.0f, 96.0f);
    ui_widget_set_padding(card, 10.0f, 10.0f, 10.0f, 10.0f);
    ui_widget_set_gap(card, 6.0f);

    const UiWidget top = ui_hbox();
    ui_widget_set_height(top, 26.0f);
    static_cast<ui::HBoxWidget*>(ui::GetContext().handles.LookupRaw(top))->crossAlign_ = ui::LayoutAlign::Center;
    ui_widget_add_child(top, regw(std::make_shared<SvgSlot>(svg ? svg : ico::kFlash, pal::primary, 18.0f)));
    ui_widget_add_child(top, ui_spacer(0));
    rmbtn = icoact(ico::kClose, tr(L"移除此快捷启动项",L"Remove this quick launch"));
    ui_widget_set_size(rmbtn, 22.0f, 22.0f);
    ui_icon_button_set_icon_padding(rmbtn, 4.0f);
    ui_widget_add_child(top, rmbtn);
    ui_widget_add_child(card, top);

    lbl(card, title, 13.0f, pal::txtPri, true);
    if (tip && *tip) ui_widget_set_tooltip(card, tip);
    return card;
}

namespace {

constexpr UINT_PTR kTchTmr = 0x4D52u;
constexpr uintptr_t kTouchSigMask = 0xFFFFFF00ull;
constexpr uintptr_t kTouchSigVal = 0xFF515700ull;

struct TchCtx {
    bool active = false;
    bool panning = false;
    bool mouseTouch = false;
    bool fwdClk = false;
    UINT32 pid = 0;
    POINT downPt{};
    POINT lastPt{};
    ULONGLONG lastMs = 0;
    float velY = 0.0f;
    float lastDipX = 0.0f;
    float lastDipY = 0.0f;
    ui::Widget* target = nullptr;
    POINT gestLast{};
    ui::Widget* gestTarget = nullptr;
};

TchCtx g_tch{};

// 递归查找落点最深层可垂直滚动的视图（ScrollViewWidget 或带滚动条 TextAreaWidget）。
ui::Widget* findscr(ui::Widget* w, float dx, float dy) {
    if (!w || !w->visible || !w->Contains(dx, dy)) return nullptr;
    for (auto it = w->Children().rbegin(); it != w->Children().rend(); ++it) {
        if (ui::Widget* hit = findscr(it->get(), dx, dy)) return hit;
    }
    if (auto* sv = dynamic_cast<ui::ScrollViewWidget*>(w)) {
        if (sv->NeedsScrollbar()) return sv;
    }
    if (auto* ta = dynamic_cast<ui::TextAreaWidget*>(w)) {
        if (ta->NeedsScrollbar()) return ta;
    }
    return nullptr;
}

// 校验目标滚动控件指针仍在当前可见树中，防止切页后悬空。
bool vldwid(ui::Widget* w, const ui::Widget* target) {
    if (!w || !w->visible || !target) return false;
    if (w == target) return true;
    for (const auto& c : w->Children()) {
        if (vldwid(c.get(), target)) return true;
    }
    return false;
}

// 检测当前树是否存在已展开的下拉选择器浮层。
bool haspop(ui::Widget* w) {
    if (!w || !w->visible) return false;
    if (auto* cb = dynamic_cast<ui::ComboBoxWidget*>(w)) {
        if (cb->IsOpen()) return true;
    }
    for (const auto& c : w->Children()) {
        if (haspop(c.get())) return true;
    }
    return false;
}

// 对目标滚动容器施加纯垂直 DIP 滚动增量并立即触发重绘。
float scrlby(ui::UiWindowImpl* native, ui::Widget* target, float deltaDip, float dx, float dy) {
    if (!native || !target || deltaDip == 0.0f) return 0.0f;
    if (auto* sv = dynamic_cast<ui::ScrollViewWidget*>(target)) {
        const float oldY = sv->ScrollY();
        sv->SetScrollY(oldY + deltaDip);
        const float moved = sv->ScrollY() - oldY;
        if (moved != 0.0f) native->InvalidateNow();
        return moved;
    }
    if (auto* ta = dynamic_cast<ui::TextAreaWidget*>(target)) {
        const ui::MouseEvent ev{dx, dy, -deltaDip * 2.0f};
        if (ta->OnMouseWheel(ev)) {
            native->InvalidateNow();
            return deltaDip;
        }
    }
    return 0.0f;
}

// 释放触控未滑动时透传一次标准左键点击，保证开关/下拉/按钮正常触发。
void fwdclk(HWND hwnd, POINT pt) {
    g_tch.fwdClk = true;
    const LPARAM lp = MAKELPARAM(pt.x, pt.y);
    SendMessageW(hwnd, WM_MOUSEMOVE, 0, lp);
    SendMessageW(hwnd, WM_LBUTTONDOWN, MK_LBUTTON, lp);
    SendMessageW(hwnd, WM_LBUTTONUP, 0, lp);
    g_tch.fwdClk = false;
}

// 驱动离手后 16ms 惯性减速滚动直至静止或触底。
void tchstep(UiWindow win, HWND hwnd) {
    auto* native = ui::GetContext().GetWindow(win);
    ui::Widget* root = native ? native->Root().get() : nullptr;
    if (!native || !root || !vldwid(root, g_tch.target) || std::abs(g_tch.velY) < 18.0f) {
        KillTimer(hwnd, kTchTmr);
        g_tch.velY = 0.0f;
        return;
    }
    const float moved = scrlby(native, g_tch.target, g_tch.velY * 0.016f, g_tch.lastDipX, g_tch.lastDipY);
    g_tch.velY *= 0.90f;
    if (moved == 0.0f || std::abs(g_tch.velY) < 18.0f) {
        KillTimer(hwnd, kTchTmr);
        g_tch.velY = 0.0f;
    }
}

// 配置 Windows 传统手势识别开启单指垂直平移与惯性。
void cfgpan(HWND hwnd) {
    GESTURECONFIG gc{GID_PAN,
                     GC_PAN | GC_PAN_WITH_SINGLE_FINGER_VERTICALLY | GC_PAN_WITH_INERTIA,
                     GC_PAN_WITH_GUTTER | GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY};
    SetGestureConfig(hwnd, 0, 1, &gc, sizeof(gc));
}

}  // namespace

// 处理 WM_POINTER 触控、WM_GESTURE 平移及触摸转译拖拽，实现滚动容器 1:1 滑动与惯性。
bool hndtch(UiWindow win, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, LRESULT& out) {
    if (msg == WM_NCDESTROY) {
        KillTimer(hwnd, kTchTmr);
        g_tch = {};
        return false;
    }
    if (msg == WM_TIMER && wp == kTchTmr) {
        tchstep(win, hwnd);
        out = 0;
        return true;
    }
    auto* native = ui::GetContext().GetWindow(win);
    ui::Widget* root = native ? native->Root().get() : nullptr;
    if (!native || !root) return false;
    const UINT dpi = GetDpiForWindow(hwnd);
    const float scale = dpi > 0 ? static_cast<float>(dpi) / 96.0f : 1.0f;

    if (msg == WM_GESTURENOTIFY) {
        cfgpan(hwnd);
        return false;
    }
    if (msg == WM_GESTURE) {
        GESTUREINFO gi{};
        gi.cbSize = sizeof(gi);
        if (GetGestureInfo(reinterpret_cast<HGESTUREINFO>(lp), &gi) && gi.dwID == GID_PAN) {
            POINT pt{gi.ptsLocation.x, gi.ptsLocation.y};
            ScreenToClient(hwnd, &pt);
            const float dx = static_cast<float>(pt.x) / scale;
            const float dy = static_cast<float>(pt.y) / scale;
            if (gi.dwFlags & GF_BEGIN) {
                KillTimer(hwnd, kTchTmr);
                g_tch.gestTarget = haspop(root) ? nullptr : findscr(root, dx, dy);
                g_tch.gestLast = pt;
            }
            if (g_tch.gestTarget && vldwid(root, g_tch.gestTarget)) {
                if (!(gi.dwFlags & GF_BEGIN)) {
                    const float dyDip = static_cast<float>(pt.y - g_tch.gestLast.y) / scale;
                    scrlby(native, g_tch.gestTarget, -dyDip, dx, dy);
                    g_tch.gestLast = pt;
                }
                if (gi.dwFlags & GF_END) g_tch.gestTarget = nullptr;
                CloseGestureInfoHandle(reinterpret_cast<HGESTUREINFO>(lp));
                out = 0;
                return true;
            }
            if (gi.dwFlags & GF_END) g_tch.gestTarget = nullptr;
        }
        return false;
    }

    auto beginTouch = [&](UINT32 pid, POINT clientPt, bool isMouseFallback) -> bool {
        const float dx = static_cast<float>(clientPt.x) / scale;
        const float dy = static_cast<float>(clientPt.y) / scale;
        if (haspop(root)) return false;
        ui::Widget* scr = findscr(root, dx, dy);
        if (!scr) return false;
        KillTimer(hwnd, kTchTmr);
        g_tch.active = true;
        g_tch.panning = false;
        g_tch.mouseTouch = isMouseFallback;
        g_tch.pid = pid;
        g_tch.downPt = clientPt;
        g_tch.lastPt = clientPt;
        g_tch.lastMs = GetTickCount64();
        g_tch.velY = 0.0f;
        g_tch.lastDipX = dx;
        g_tch.lastDipY = dy;
        g_tch.target = scr;
        if (isMouseFallback) SetCapture(hwnd);
        return true;
    };

    auto moveTouch = [&](POINT clientPt) {
        if (!vldwid(root, g_tch.target)) {
            g_tch.active = false;
            g_tch.panning = false;
            return;
        }
        if (!g_tch.panning && std::abs(clientPt.y - g_tch.downPt.y) >= static_cast<LONG>(6.0f * scale)) {
            g_tch.panning = true;
        }
        if (g_tch.panning) {
            const float dx = static_cast<float>(clientPt.x) / scale;
            const float dy = static_cast<float>(clientPt.y) / scale;
            const float dyDip = static_cast<float>(clientPt.y - g_tch.lastPt.y) / scale;
            scrlby(native, g_tch.target, -dyDip, dx, dy);
            const ULONGLONG now = GetTickCount64();
            const float dt = static_cast<float>(std::max<ULONGLONG>(1, now - g_tch.lastMs)) / 1000.0f;
            const float inst = std::clamp((-dyDip) / dt, -3600.0f, 3600.0f);
            g_tch.velY = g_tch.velY * 0.45f + inst * 0.55f;
            g_tch.lastPt = clientPt;
            g_tch.lastMs = now;
            g_tch.lastDipX = dx;
            g_tch.lastDipY = dy;
        }
    };

    auto endTouch = [&](bool canceled) {
        const bool wasPan = g_tch.panning;
        const bool wasMouse = g_tch.mouseTouch;
        const POINT downPt = g_tch.downPt;
        const float vel = g_tch.velY;
        ui::Widget* target = g_tch.target;
        g_tch.active = false;
        g_tch.panning = false;
        g_tch.mouseTouch = false;
        g_tch.pid = 0;
        if (wasMouse && GetCapture() == hwnd) ReleaseCapture();
        if (canceled) return;
        if (!wasPan) {
            fwdclk(hwnd, downPt);
        } else if (vldwid(root, target) && std::abs(vel) > 120.0f) {
            g_tch.target = target;
            g_tch.velY = vel;
            SetTimer(hwnd, kTchTmr, 16, nullptr);
        }
    };

    if (msg == WM_POINTERDOWN) {
        POINTER_INFO pi{};
        if (!GetPointerInfo(GET_POINTERID_WPARAM(wp), &pi) ||
            (pi.pointerType != PT_TOUCH && pi.pointerType != PT_PEN)) {
            return false;
        }
        POINT pt = pi.ptPixelLocation;
        ScreenToClient(hwnd, &pt);
        if (beginTouch(pi.pointerId, pt, false)) {
            out = 0;
            return true;
        }
        return false;
    }
    if (msg == WM_POINTERUPDATE && g_tch.active && !g_tch.mouseTouch &&
        GET_POINTERID_WPARAM(wp) == g_tch.pid) {
        POINTER_INFO pi{};
        if (!GetPointerInfo(g_tch.pid, &pi)) {
            endTouch(true);
            return false;
        }
        POINT pt = pi.ptPixelLocation;
        ScreenToClient(hwnd, &pt);
        moveTouch(pt);
        out = 0;
        return true;
    }
    if (msg == WM_POINTERUP && g_tch.active && !g_tch.mouseTouch &&
        GET_POINTERID_WPARAM(wp) == g_tch.pid) {
        endTouch(IS_POINTER_CANCELED_WPARAM(wp));
        out = 0;
        return true;
    }
    if (msg == WM_POINTERCAPTURECHANGED && g_tch.active && !g_tch.mouseTouch &&
        GET_POINTERID_WPARAM(wp) == g_tch.pid) {
        endTouch(true);
        out = 0;
        return true;
    }

    const bool isTouchMouse =
        !g_tch.fwdClk && ((static_cast<uintptr_t>(GetMessageExtraInfo()) & kTouchSigMask) == kTouchSigVal);
    if (isTouchMouse && msg == WM_LBUTTONDOWN) {
        const POINT pt{static_cast<int>(static_cast<short>(LOWORD(lp))),
                       static_cast<int>(static_cast<short>(HIWORD(lp)))};
        if (beginTouch(0, pt, true)) {
            out = 0;
            return true;
        }
    } else if (g_tch.active && g_tch.mouseTouch && msg == WM_MOUSEMOVE) {
        const POINT pt{static_cast<int>(static_cast<short>(LOWORD(lp))),
                       static_cast<int>(static_cast<short>(HIWORD(lp)))};
        moveTouch(pt);
        out = 0;
        return true;
    } else if (g_tch.active && g_tch.mouseTouch && msg == WM_LBUTTONUP) {
        endTouch(false);
        out = 0;
        return true;
    }
    return false;
}

// 测试与诊断用：按客户端 DIP 坐标查找最内层可滚动区并施加触控等效偏移。
float scrltst(UiWindow win, float dx, float dy, float deltaDip) {
    auto* native = ui::GetContext().GetWindow(win);
    ui::Widget* root = native ? native->Root().get() : nullptr;
    if (!native || !root) return -1.0f;
    ui::Widget* target = findscr(root, dx, dy);
    if (!target) return -2.0f;
    scrlby(native, target, deltaDip, dx, dy);
    if (auto* sv = dynamic_cast<ui::ScrollViewWidget*>(target)) return sv->ScrollY();
    return 0.0f;
}

}  // namespace mrg
