//! 点击穿透性能监控叠加层窗口。

use std::ptr::null_mut;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CLEARTYPE_QUALITY, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreateSolidBrush, DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DeleteDC,
    DeleteObject, DrawTextW, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FW_NORMAL,
    FW_SEMIBOLD, FillRect, HFONT, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowRect, IsIconic,
    IsWindowVisible, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::error::Result;

/// 指标告警等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudTone {
    /// 正常。
    Normal,
    /// 良好（绿色）。
    Good,
    /// 警告（橙色）。
    Warn,
    /// 严重（红色）。
    Severe,
}

impl HudTone {
    const fn colorref(self) -> u32 {
        match self {
            Self::Normal => 0x00F2F4F8,
            Self::Good => 0x0072D572,
            Self::Warn => 0x004AA8FF,
            Self::Severe => 0x005C5CFF,
        }
    }
}

/// 叠加层单行指标。
#[derive(Debug, Clone)]
pub struct HudRow {
    pub label: String,
    pub value: String,
    pub tone: HudTone,
}

/// 叠加层渲染快照。
#[derive(Debug, Clone)]
pub struct PerfHudSnapshot {
    pub protocol: String,
    pub protocol_tone: HudTone,
    pub codec: String,
    pub resolution: String,
    pub fps_text: String,
    pub fps_tone: HudTone,
    pub rows: Vec<HudRow>,
    /// 最近 60 个采样窗口的最大卡顿延迟（秒），`None` 表示无数据。
    pub timeline: Vec<Option<f32>>,
    /// 卡顿阈值（秒）。
    pub stutter_threshold: f32,
}

/// 性能监控叠加层窗口。
pub struct PerfHud {
    hwnd: HWND,
    owner: HWND,
    width: i32,
    height: i32,
    visible: bool,
}

impl PerfHud {
    /// 创建绑定到宿主窗口右上角的点击穿透叠加层。
    pub fn create(owner: HWND) -> Result<Self> {
        register_class();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("MirroragePerfHud"),
                w!("MirroragePerfHud"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                None,
                None,
            )
        }?;
        Ok(Self {
            hwnd,
            owner,
            width: 0,
            height: 0,
            visible: false,
        })
    }

    /// 同步叠加层位置到宿主客户区右上角；宿主最小化或不可见时自动隐藏。
    pub fn sync_bounds(&mut self) {
        if self.hwnd.0.is_null() || self.owner.0.is_null() {
            return;
        }
        unsafe {
            let owner_visible =
                IsWindowVisible(self.owner).as_bool() && !IsIconic(self.owner).as_bool();
            if !owner_visible || self.width <= 0 || self.height <= 0 {
                if self.visible {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                    self.visible = false;
                }
                return;
            }
            let mut client = RECT::default();
            if GetClientRect(self.owner, &mut client).is_err() {
                return;
            }
            let dpi = GetDpiForWindow(self.owner).max(96) as i32;
            let margin = 12 * dpi / 96;
            let mut top_right = POINT {
                x: client.right - margin - self.width,
                y: client.top + margin,
            };
            if top_right.x < client.left + margin {
                top_right.x = client.left + margin;
            }
            let _ = ClientToScreen(self.owner, &mut top_right);
            let mut cur = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut cur);
            if cur.left != top_right.x || cur.top != top_right.y || !self.visible {
                let flags = SWP_NOSIZE
                    | SWP_NOACTIVATE
                    | if self.visible {
                        Default::default()
                    } else {
                        SWP_SHOWWINDOW
                    };
                let _ = SetWindowPos(self.hwnd, None, top_right.x, top_right.y, 0, 0, flags);
                if !self.visible {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.visible = true;
                }
            }
        }
    }

    /// 更新叠加层内容与尺寸。
    pub fn update(&mut self, snapshot: &PerfHudSnapshot) {
        if self.hwnd.0.is_null() || self.owner.0.is_null() {
            return;
        }
        let dpi = unsafe { GetDpiForWindow(self.owner).max(96) } as i32;
        let scale = |v: i32| (v * dpi + 48) / 96;

        let pad_x = scale(10);
        let pad_y = scale(8);
        let line_h = scale(16);
        let gap = scale(4);
        let chart_h = scale(28);
        let width = scale(236);
        let row_count = 2 + snapshot.rows.len() as i32;
        let height = pad_y * 2 + row_count * line_h + gap * 2 + chart_h;

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height; // 自顶向下
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.is_invalid() {
                return;
            }
            let mut bits: *mut std::ffi::c_void = null_mut();
            let dib = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bmp) => bmp,
                Err(_) => {
                    let _ = DeleteDC(mem_dc);
                    return;
                }
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return;
            }
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(dib.0));

            // 填充特定背景色键，GDI 绘制完成后统一修复 Alpha 通道。
            const BG_BGR: u32 = 0x00161210;
            let bg_brush = CreateSolidBrush(COLORREF(BG_BGR));
            let full_rect = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            FillRect(mem_dc, &full_rect, bg_brush);
            let _ = DeleteObject(HGDIOBJ(bg_brush.0));

            let font = create_mono_font(-scale(12), false);
            let bold_font = create_mono_font(-scale(12), true);
            let old_font = SelectObject(mem_dc, HGDIOBJ(bold_font.0));
            SetBkMode(mem_dc, TRANSPARENT);

            let mut y = pad_y;
            draw_pair(
                mem_dc,
                RECT {
                    left: pad_x,
                    top: y,
                    right: width - pad_x,
                    bottom: y + line_h,
                },
                (&snapshot.protocol, snapshot.protocol_tone.colorref()),
                (&snapshot.codec, HudTone::Normal.colorref()),
            );
            y += line_h;
            draw_pair(
                mem_dc,
                RECT {
                    left: pad_x,
                    top: y,
                    right: width - pad_x,
                    bottom: y + line_h,
                },
                (&snapshot.resolution, HudTone::Normal.colorref()),
                (&snapshot.fps_text, snapshot.fps_tone.colorref()),
            );
            y += line_h + gap;

            SelectObject(mem_dc, HGDIOBJ(font.0));
            for row in &snapshot.rows {
                draw_pair(
                    mem_dc,
                    RECT {
                        left: pad_x,
                        top: y,
                        right: width - pad_x,
                        bottom: y + line_h,
                    },
                    (&row.label, 0x00B8BEC8),
                    (&row.value, row.tone.colorref()),
                );
                y += line_h;
            }
            y += gap;

            // 绘制 60 格卡顿时间线。
            let chart_left = pad_x;
            let chart_right = width - pad_x;
            let chart_w = (chart_right - chart_left).max(1);
            let axis_brush = CreateSolidBrush(COLORREF(0x003B4252));
            let baseline = RECT {
                left: chart_left,
                top: y + chart_h - 1,
                right: chart_right,
                bottom: y + chart_h,
            };
            FillRect(mem_dc, &baseline, axis_brush);
            let _ = DeleteObject(HGDIOBJ(axis_brush.0));

            let threshold = snapshot.stutter_threshold.max(0.001);
            let top_val = threshold * 4.0;
            let stutter_y = y + ((chart_h - 1) as f32 * (1.0 - threshold / top_val)) as i32;
            let thresh_brush = CreateSolidBrush(COLORREF(0x00464D5E));
            let thresh_rect = RECT {
                left: chart_left,
                top: stutter_y,
                right: chart_right,
                bottom: stutter_y + 1,
            };
            FillRect(mem_dc, &thresh_rect, thresh_brush);
            let _ = DeleteObject(HGDIOBJ(thresh_brush.0));

            let spans = snapshot.timeline.len().min(60);
            let bar_w = (chart_w / 60).max(2);
            let green_brush = CreateSolidBrush(COLORREF(HudTone::Good.colorref()));
            let warn_brush = CreateSolidBrush(COLORREF(HudTone::Warn.colorref()));
            for (idx, item) in snapshot.timeline.iter().take(spans).enumerate() {
                if let Some(lateness) = item {
                    let ratio = (*lateness / top_val).clamp(0.08, 1.0);
                    let bar_h = ((chart_h - 2) as f32 * ratio).round() as i32;
                    let x0 = chart_left + (idx as i32 * chart_w) / 60;
                    let x1 = (x0 + bar_w - 1).min(chart_right);
                    let rect = RECT {
                        left: x0,
                        top: (y + chart_h - 1 - bar_h).max(y),
                        right: x1.max(x0 + 1),
                        bottom: y + chart_h - 1,
                    };
                    let brush = if *lateness >= threshold {
                        warn_brush
                    } else {
                        green_brush
                    };
                    FillRect(mem_dc, &rect, brush);
                }
            }
            let _ = DeleteObject(HGDIOBJ(green_brush.0));
            let _ = DeleteObject(HGDIOBJ(warn_brush.0));

            // 预乘 Alpha 修复：非背景像素设为不透明，背景像素设为半透明暗底。
            let pixel_count = (width * height) as usize;
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), pixel_count);
            const BG_ALPHA: u32 = 208;
            let bg_premul = premul_bgr(BG_BGR, BG_ALPHA);
            for px in pixels.iter_mut() {
                let rgb = *px & 0x00FF_FFFF;
                if rgb == BG_BGR {
                    *px = bg_premul;
                } else {
                    *px = 0xFF00_0000 | rgb;
                }
            }

            // 圆角裁剪四个角 3px。
            let r = scale(6).min(10);
            for cy in 0..r {
                for cx in 0..r {
                    let dx = r - cx;
                    let dy = r - cy;
                    if dx * dx + dy * dy > r * r {
                        let rows_top = cy as usize * width as usize;
                        let rows_bot = (height - 1 - cy) as usize * width as usize;
                        pixels[rows_top + cx as usize] = 0;
                        pixels[rows_top + (width - 1 - cx) as usize] = 0;
                        pixels[rows_bot + cx as usize] = 0;
                        pixels[rows_bot + (width - 1 - cx) as usize] = 0;
                    }
                }
            }

            self.width = width;
            self.height = height;
            self.sync_bounds();
            let mut wrect = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut wrect);
            let dst = POINT {
                x: wrect.left,
                y: wrect.top,
            };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&dst),
                Some(&size),
                Some(mem_dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            SelectObject(mem_dc, old_font);
            let _ = DeleteObject(HGDIOBJ(font.0));
            let _ = DeleteObject(HGDIOBJ(bold_font.0));
            SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(mem_dc);
        }
    }
}

impl Drop for PerfHud {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

unsafe fn draw_pair(
    dc: windows::Win32::Graphics::Gdi::HDC,
    rect: RECT,
    left: (&str, u32),
    right: (&str, u32),
) {
    let mut lrect = rect;
    let mut rrect = rect;
    let mut lwide: Vec<u16> = left.0.encode_utf16().collect();
    let mut rwide: Vec<u16> = right.0.encode_utf16().collect();
    unsafe {
        SetTextColor(dc, COLORREF(left.1));
        DrawTextW(
            dc,
            &mut lwide,
            &mut lrect,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        SetTextColor(dc, COLORREF(right.1));
        DrawTextW(
            dc,
            &mut rwide,
            &mut rrect,
            DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

const fn premul_bgr(bgr: u32, alpha: u32) -> u32 {
    let b = ((bgr >> 16) & 0xFF) * alpha / 255;
    let g = ((bgr >> 8) & 0xFF) * alpha / 255;
    let r = (bgr & 0xFF) * alpha / 255;
    (alpha << 24) | (b << 16) | (g << 8) | r
}

unsafe fn create_mono_font(height: i32, bold: bool) -> HFONT {
    let weight = if bold { FW_SEMIBOLD.0 } else { FW_NORMAL.0 } as i32;
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            CLEARTYPE_QUALITY,
            0,
            w!("Consolas"),
        )
    }
}

unsafe extern "system" fn hud_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn register_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(hud_wndproc),
            lpszClassName: w!("MirroragePerfHud"),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}
