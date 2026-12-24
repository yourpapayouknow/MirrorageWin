//! 最小 Win32 窗口：创建、消息泵、输入事件与尺寸变化。

use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;

use mirrorage_protocol::input::{Gesture, GesturePhase};
use mirrorage_protocol::touch::Touch;
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT,
    POINT, RECT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, PAINTSTRUCT, ScreenToClient, UpdateWindow,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::IDropTarget;
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_CAPITAL, VK_CONTROL,
    VK_ESCAPE, VK_F11, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LWIN, VK_NUMLOCK, VK_RCONTROL,
    VK_RMENU, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CallNextHookEx, CreateWindowExW,
    DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos,
    GetForegroundWindow, GetMessageExtraInfo, GetMessageW, GetWindowLongPtrW,
    GetWindowThreadProcessId, HCURSOR, HHOOK, HICON, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP,
    IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT,
    KBDLLHOOKSTRUCT, LoadCursorW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT, RegisterClassExW, SW_SHOW, SetCursor,
    SetWindowLongPtrW, SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WINDOW_EX_STYLE, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DROPFILES,
    WM_GESTURE, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_QUIT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TOUCH,
    WM_XBUTTONDOWN, WM_XBUTTONUP, WNDCLASSEXW, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowPlacement, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SetWindowPlacement,
    WINDOWPLACEMENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetScrollInfo, SB_BOTTOM, SB_HORZ, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN,
    SB_PAGEUP, SB_THUMBPOSITION, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO, SIF_ALL, SIF_PAGE,
    SIF_POS, SIF_RANGE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WM_DPICHANGED, WM_HSCROLL,
    WM_VSCROLL,
};
use windows::core::{PCWSTR, w};

use crate::drop_target;
use crate::drop_target::{DropQueue, DroppedPaths, FileDrag};
use crate::error::{Result, WinError};
use crate::gesture::{Gestures, rd_touch, tch_mode};

/// 鼠标事件，坐标为客户区像素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    /// 客户区 X 坐标。
    pub x: i32,
    /// 客户区 Y 坐标。
    pub y: i32,
    /// 当前按下的按钮位：1 左、2 右、4 中、8 后退、16 前进。
    pub buttons: u32,
}

/// 窗口标准系统光标类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeCursor {
    Arrow,
    IBeam,
    Hand,
    Cross,
    NotAllowed,
    SizeNs,
    SizeWe,
    SizeNwse,
    SizeNesw,
    SizeAll,
    Help,
    Wait,
}

/// 窗口事件。
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEvent {
    /// 客户区尺寸变化。
    Resize {
        /// 宽度。
        width: u32,
        /// 高度。
        height: u32,
    },
    /// 窗口 DPI 已变化。
    Dpi,
    /// 原始大小视图的滚动位置发生变化。
    Pan,
    /// 窗口关闭。
    Close,
    /// 鼠标移动或按钮状态变化。
    Mouse(MouseEvent),
    /// 滚轮，单位为 120 的倍数。
    Scroll {
        /// 水平滚动量。
        dx: f32,
        /// 垂直滚动量。
        dy: f32,
        /// 滚轮消息记录的客户区位置。
        point: Option<(i32, i32)>,
    },
    /// 触屏手势。
    Gesture((i32, i32), Gesture, GesturePhase),
    /// 原生触点报告。
    Touch(Vec<Touch>),
    /// 取消活动触点。
    TouchCancel,
    /// 获得键盘焦点及 Scroll、Num、Caps Lock 的状态。
    Focus(u8),
    /// 键盘事件。
    Key {
        /// Win32 虚拟键码。
        virtual_key: u32,
        /// 是否按下。
        down: bool,
        /// 是否为扩展键。
        extended: bool,
        /// Win32 消息或钩子带来的扫描码。
        scan_code: u8,
    },
    /// 字符输入。
    Char(char),
    /// 切换显示器。
    NextDisplay,
    /// 需要重绘（`WM_PAINT`）。
    Paint,
    /// 拖入的文件路径。
    FilesDropped(Vec<PathBuf>),
    /// 文件拖放进程。
    FileDrag(FileDrag),
}

/// 窗口上下文，由 `GWLP_USERDATA` 持有。
struct WindowContext {
    events: Box<dyn FnMut(WindowEvent)>,
    width: u32,
    height: u32,
    buttons: u32,
    held_keys: Vec<(u32, bool, u8)>,
    display_key: bool,
    quit_armed: bool,
    quit_esc_down: bool,
    gestures: Option<Gestures>,
    raw_touch: bool,
    last_pointer: (i32, i32),
    cursor: HICON,
    dropped: DroppedPaths,
    drop_target: Option<IDropTarget>,
    closed: bool,
}

const WM_APP_SYSKEY: u32 = WM_APP + 1;
static CAPTURE_HWND: AtomicUsize = AtomicUsize::new(0);
static CAPTURE_ENABLED: AtomicBool = AtomicBool::new(false);

/// 单线程 Win32 窗口。
pub struct Window {
    hwnd: HWND,
    context: *mut WindowContext,
    owner: ThreadId,
    window_mode: WindowMode,
    restore_full: Option<(isize, WINDOWPLACEMENT)>,
    key_hook: Option<HHOOK>,
    _not_send: PhantomData<*mut ()>,
}

/// 显示窗口模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowMode {
    /// 窗口化，带边框。
    #[default]
    Windowed,
    /// 无边框窗口。
    Borderless,
    /// 全屏独占。
    Exclusive,
}

impl Window {
    /// 创建并显示窗口；必须与后续消息泵在同一线程。
    pub fn create<F>(title: &str, width: u32, height: u32, events: F) -> Result<Self>
    where
        F: FnMut(WindowEvent) + 'static,
    {
        Self::create_with(title, width, height, WindowMode::Windowed, events)
    }

    /// 按指定窗口模式创建窗口。
    pub fn create_with<F>(
        title: &str,
        width: u32,
        height: u32,
        mode: WindowMode,
        events: F,
    ) -> Result<Self>
    where
        F: FnMut(WindowEvent) + 'static,
    {
        let width = i32::try_from(width).map_err(|_| {
            WinError::InvalidArgument(mirrorage_core::locale::tr(
                "窗口宽度过大",
                "Window width too large",
            ))
        })?;
        let height = i32::try_from(height).map_err(|_| {
            WinError::InvalidArgument(mirrorage_core::locale::tr(
                "窗口高度过大",
                "Window height too large",
            ))
        })?;

        let instance = unsafe { GetModuleHandleW(None)? };
        register_class(instance)?;

        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let style = match mode {
            WindowMode::Windowed => WS_OVERLAPPEDWINDOW,
            WindowMode::Borderless | WindowMode::Exclusive => WS_POPUP,
        };
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        unsafe { AdjustWindowRect(&mut rect, style, false)? };

        let context = Box::into_raw(Box::new(WindowContext {
            events: Box::new(events),
            width: u32::try_from(width).map_err(|_| {
                WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "窗口宽度非法",
                    "Invalid window width",
                ))
            })?,
            height: u32::try_from(height).map_err(|_| {
                WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "窗口高度非法",
                    "Invalid window height",
                ))
            })?,
            buttons: 0,
            held_keys: Vec::new(),
            display_key: false,
            quit_armed: false,
            quit_esc_down: false,
            gestures: None,
            raw_touch: false,
            last_pointer: (0, 0),
            cursor: HICON(std::ptr::null_mut()),
            dropped: Arc::new(Mutex::new(DropQueue::default())),
            drop_target: None,
            closed: false,
        }));

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("MirrorageRustView"),
                PCWSTR(title.as_ptr()),
                style | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                rect.right - rect.left,
                rect.bottom - rect.top,
                None,
                None,
                Some(HINSTANCE(instance.0)),
                Some(context as *const c_void),
            )
        };

        let hwnd = match hwnd {
            Ok(hwnd) => hwnd,
            Err(error) => {
                unsafe { drop(Box::from_raw(context)) };
                return Err(WinError::Windows(error));
            }
        };

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, context as isize);
            let _ = ImmAssociateContext(hwnd, HIMC::default());
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
            DragAcceptFiles(hwnd, true);
        }
        if let Ok((target, dropped)) = drop_target::register(hwnd) {
            let context = unsafe { &mut *context };
            context.dropped = dropped;
            context.drop_target = Some(target);
        }

        Ok(Self {
            hwnd,
            context,
            owner: thread::current().id(),
            window_mode: mode,
            restore_full: None,
            key_hook: None,
            _not_send: PhantomData,
        })
    }

    /// 返回窗口句柄。
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// 启用触屏手势事件。
    pub fn gst_on(&mut self) -> Result<()> {
        self.ensure_thread()?;
        Gestures::enbl(self.hwnd)?;
        // SAFETY: Window 持有线程内上下文。
        unsafe { (*self.context).gestures = Some(Gestures::default()) };
        Ok(())
    }

    /// 切换原生触点事件。
    pub fn touch_on(&mut self, enabled: bool) -> Result<()> {
        self.ensure_thread()?;
        // SAFETY: Window 持有线程内上下文。
        if unsafe { (*self.context).raw_touch } != enabled {
            tch_mode(self.hwnd, enabled)?;
            // SAFETY: 窗口注册完成，线程内上下文仍有效。
            unsafe { (*self.context).raw_touch = enabled };
        }
        Ok(())
    }

    /// 启用落点跟踪。
    pub fn drag_on(&self) {
        // SAFETY: Window 持有线程内上下文。
        let context = unsafe { &*self.context };
        if let Ok(mut queue) = context.dropped.lock() {
            queue.preview = true;
        }
    }

    /// 检查按住鼠标时是否拖出客户区。
    pub fn drg_xit(&self) -> bool {
        let mut point = POINT::default();
        let Ok((width, height)) = self.size() else {
            return false;
        };
        unsafe {
            GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0
                && GetCursorPos(&mut point).is_ok()
                && ScreenToClient(self.hwnd, &mut point).as_bool()
                && (point.x < 0
                    || point.y < 0
                    || point.x as u32 >= width
                    || point.y as u32 >= height)
        }
    }

    /// 切换本地拖放源状态。
    pub fn drg_src(&mut self, active: bool) {
        let context = unsafe { &mut *self.context };
        if active {
            context.buttons &= !1;
            unsafe {
                if GetCapture() == self.hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
        if let Ok(mut queue) = context.dropped.lock() {
            queue.sourcing = active;
        }
    }

    /// 返回可跨线程投递消息的句柄值。
    pub fn raw_handle(&self) -> usize {
        self.hwnd.0 as usize
    }

    /// 设置窗口光标；`None` 隐藏光标。
    pub fn set_cursor(&mut self, cursor: Option<HICON>) {
        let context = unsafe { &mut *self.context };
        context.cursor = cursor.unwrap_or(HICON(std::ptr::null_mut()));
        unsafe { SetCursor(cursor.map(|icon| HCURSOR(icon.0))) };
    }

    /// 恢复为系统默认箭头光标。
    pub fn set_default_cursor(&mut self) {
        self.set_native_cursor(NativeCursor::Arrow);
    }

    /// 设置为指定的 Windows 系统标准光标。
    pub fn set_native_cursor(&mut self, kind: NativeCursor) {
        let id = match kind {
            NativeCursor::Arrow => IDC_ARROW,
            NativeCursor::IBeam => IDC_IBEAM,
            NativeCursor::Hand => IDC_HAND,
            NativeCursor::Cross => IDC_CROSS,
            NativeCursor::NotAllowed => IDC_NO,
            NativeCursor::SizeNs => IDC_SIZENS,
            NativeCursor::SizeWe => IDC_SIZEWE,
            NativeCursor::SizeNwse => IDC_SIZENWSE,
            NativeCursor::SizeNesw => IDC_SIZENESW,
            NativeCursor::SizeAll => IDC_SIZEALL,
            NativeCursor::Help => IDC_HELP,
            NativeCursor::Wait => IDC_WAIT,
        };
        if let Ok(cursor) = unsafe { LoadCursorW(None, id) } {
            let context = unsafe { &mut *self.context };
            context.cursor = HICON(cursor.0);
            unsafe { SetCursor(Some(cursor)) };
        }
    }

    /// 返回窗口整数 DPI 缩放倍率（1、2、3...）。
    pub fn dpi_scale(&self) -> u32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            1
        } else {
            ((dpi + 48) / 96).max(1)
        }
    }

    /// 返回 Windows 实际 DPI 缩放百分比。
    pub fn dpi_pct(&self) -> u32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        ((dpi * 100 + 48) / 96).clamp(100, 500)
    }

    /// 更新原始大小模式的原生滚动条并读取两个轴的偏移。
    pub fn pan(&self, width: u32, height: u32) -> Result<(u32, u32)> {
        self.ensure_thread()?;
        let mut client = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut client)? };
        let mut offsets = [0; 2];
        for (index, (bar, extent, page)) in [
            (SB_HORZ, width, client.right),
            (SB_VERT, height, client.bottom),
        ]
        .into_iter()
        .enumerate()
        {
            let mut info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE,
                nMax: extent.saturating_sub(1) as i32,
                nPage: page.max(0) as u32,
                ..Default::default()
            };
            let offset = unsafe { SetScrollInfo(self.hwnd, bar, &info, true) };
            offsets[index] = offset.max(0) as u32;
            info.fMask = SIF_POS;
            if unsafe { GetScrollInfo(self.hwnd, bar, &mut info) }.is_ok() {
                offsets[index] = info.nPos.max(0) as u32;
            }
        }
        Ok((offsets[0], offsets[1]))
    }

    /// 启用或关闭系统快捷键捕获（仅非窗口化模式生效）。
    pub fn set_capture_system_keys(&mut self, enabled: bool) {
        if (self.window_mode == WindowMode::Windowed && self.restore_full.is_none()) || !enabled {
            CAPTURE_ENABLED.store(false, Ordering::Release);
            CAPTURE_HWND.store(0, Ordering::Release);
            if let Some(hook) = self.key_hook.take() {
                let _ = unsafe { UnhookWindowsHookEx(hook) };
            }
            return;
        }
        CAPTURE_HWND.store(self.hwnd.0 as usize, Ordering::Release);
        CAPTURE_ENABLED.store(true, Ordering::Release);
        if self.key_hook.is_none() {
            match unsafe { GetModuleHandleW(None) } {
                Ok(module) => {
                    match unsafe {
                        SetWindowsHookExW(
                            WH_KEYBOARD_LL,
                            Some(low_level_keyboard_proc),
                            Some(HINSTANCE(module.0)),
                            0,
                        )
                    } {
                        Ok(hook) => self.key_hook = Some(hook),
                        Err(error) => mirrorage_core::loc!(
                            eprintln,
                            "安装系统快捷键钩子失败: {error}",
                            "Failed to install system shortcut hook: {error}"
                        ),
                    }
                }
                Err(error) => mirrorage_core::loc!(
                    eprintln,
                    "获取当前模块句柄失败: {error}",
                    "Failed to obtain current module handle: {error}"
                ),
            }
        }
    }

    /// 在当前显示器全屏与上一次窗口位置之间切换。
    pub fn toggle_full(&mut self) -> Result<bool> {
        self.ensure_thread()?;
        let flags = SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER;
        unsafe {
            if let Some((style, placement)) = self.restore_full {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style);
                SetWindowPlacement(self.hwnd, &placement)?;
                SetWindowPos(self.hwnd, None, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE)?;
                self.restore_full = None;
                return Ok(false);
            }
            let mut placement = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            GetWindowPlacement(self.hwnd, &mut placement)?;
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
            let full = (style & !(WS_OVERLAPPEDWINDOW.0 as isize)) | (WS_POPUP.0 as isize);
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, full);
            let rect = info.rcMonitor;
            if let Err(error) = SetWindowPos(
                self.hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                flags,
            ) {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style);
                let _ = SetWindowPlacement(self.hwnd, &placement);
                return Err(error.into());
            }
            self.restore_full = Some((style, placement));
        }
        Ok(true)
    }

    /// 获取窗口输入线程。
    pub fn thrd_id(&self) -> u32 {
        unsafe { GetWindowThreadProcessId(self.hwnd, None) }
    }

    /// 查询当前 CapsLock 是否开启。
    pub fn caps_lock_on() -> bool {
        (unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1) != 0
    }

    /// 读取与 RDP 同步事件对应的 Scroll、Num 和 Caps Lock 状态。
    pub fn key_locks() -> u8 {
        [VK_SCROLL, VK_NUMLOCK, VK_CAPITAL]
            .into_iter()
            .enumerate()
            .fold(0, |bits, (index, key)| {
                let on = unsafe { GetKeyState(i32::from(key.0)) } & 1 != 0;
                bits | (u8::from(on) << index)
            })
    }

    /// 返回客户区尺寸。
    pub fn size(&self) -> Result<(u32, u32)> {
        self.ensure_thread()?;
        let context = unsafe { &*self.context };
        Ok((context.width, context.height))
    }

    /// 进入阻塞消息循环，直到窗口关闭。
    pub fn run(&self) -> Result<()> {
        self.ensure_thread()?;
        let mut message = MSG::default();
        loop {
            let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
            match result.0 {
                -1 => return Err(WinError::Windows(windows::core::Error::from_thread())),
                0 => return Ok(()),
                _ => unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                },
            }
        }
    }

    /// 非阻塞处理待处理消息，返回窗口是否仍然打开。
    pub fn pump(&self) -> bool {
        if self.ensure_thread().is_err() {
            return false;
        }
        let mut message = MSG::default();
        loop {
            let available = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) };
            if !available.as_bool() {
                break;
            }
            if message.message == WM_QUIT {
                return false;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        {
            let context = unsafe { &mut *self.context };
            let batches = context
                .dropped
                .lock()
                .map(|mut dropped| std::mem::take(&mut dropped.events))
                .unwrap_or_default();
            for batch in batches {
                let event = match batch {
                    FileDrag::Files(paths) => WindowEvent::FilesDropped(paths),
                    event => WindowEvent::FileDrag(event),
                };
                emit(context, event);
            }
        }
        !unsafe { &*self.context }.closed
    }

    /// 等待窗口消息或跨线程唤醒，最多 `timeout`。
    pub fn wait(&self, timeout: Duration) -> Result<()> {
        self.wait_on(timeout, None).map(|_| ())
    }

    /// 同时等待窗口消息与一个事件，返回是否由事件唤醒。
    pub fn wait_on(&self, timeout: Duration, signal: Option<HANDLE>) -> Result<bool> {
        self.ensure_thread()?;
        let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                signal.as_ref().map(std::slice::from_ref),
                milliseconds,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if result == WAIT_FAILED {
            return Err(WinError::Windows(windows::core::Error::from_thread()));
        }
        Ok(signal.is_some() && result == WAIT_OBJECT_0)
    }

    /// 返回可跨线程投递唤醒消息的句柄值。
    pub fn wake_handle(&self) -> usize {
        self.hwnd.0 as usize
    }

    /// 销毁窗口。
    pub fn close(&mut self) -> Result<()> {
        self.ensure_thread()?;
        if unsafe { &*self.context }.closed {
            return Ok(());
        }
        unsafe { DestroyWindow(self.hwnd)? };
        Ok(())
    }

    /// 校验当前线程。
    fn ensure_thread(&self) -> Result<()> {
        if thread::current().id() == self.owner {
            Ok(())
        } else {
            Err(WinError::WrongThread)
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        CAPTURE_ENABLED.store(false, Ordering::Release);
        CAPTURE_HWND.store(0, Ordering::Release);
        if let Some(hook) = self.key_hook.take() {
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
        if self.context.is_null() {
            return;
        }
        unsafe {
            let context = &*self.context;
            drop_target::unregister(self.hwnd);
            if !context.closed {
                (*self.context).closed = true;
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.context));
        }
        self.context = std::ptr::null_mut();
    }
}

/// 启用每显示器 DPI 感知。
pub fn enable_per_monitor_dpi() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .map_err(WinError::Windows)
    }
}

/// 跨线程投递媒体唤醒消息。
pub fn post_media_wake(handle: usize) {
    if handle == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(handle as *mut c_void)),
            WM_APP,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

/// 注册窗口类；已注册时视为成功。
fn register_class(instance: HMODULE) -> Result<()> {
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: HINSTANCE(instance.0),
        hCursor: cursor,
        lpszClassName: w!("MirrorageRustView"),
        ..Default::default()
    };
    let atom = unsafe { RegisterClassExW(&class) };
    if atom == 0 {
        let error = unsafe { GetLastError() };
        if error != ERROR_CLASS_ALREADY_EXISTS {
            return Err(WinError::Windows(windows::core::Error::from_thread()));
        }
    }
    Ok(())
}

/// 窗口过程，分发输入与生命周期事件。
unsafe extern "system" fn wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: 上下文指针由 CreateWindowExW 传入，并在 Window 析构时释放。
    unsafe {
        let context = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowContext;
        if !context.is_null() {
            let context = &mut *context;
            match message {
                WM_DESTROY => {
                    let notify_thread = !context.closed;
                    context.closed = true;
                    emit(context, WindowEvent::Close);
                    if notify_thread {
                        PostQuitMessage(0);
                    }
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                WM_SIZE => {
                    let width = lparam.0 as u32 & 0xffff;
                    let height = (lparam.0 as u32 >> 16) & 0xffff;
                    if width > 0 && height > 0 {
                        context.width = width;
                        context.height = height;
                        emit(context, WindowEvent::Resize { width, height });
                    }
                    return LRESULT(0);
                }
                WM_DPICHANGED if lparam.0 != 0 => {
                    let rect = *(lparam.0 as *const RECT);
                    emit(context, WindowEvent::Dpi);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    return LRESULT(0);
                }
                WM_HSCROLL | WM_VSCROLL if lparam.0 == 0 => {
                    let bar = if message == WM_HSCROLL {
                        SB_HORZ
                    } else {
                        SB_VERT
                    };
                    let mut info = SCROLLINFO {
                        cbSize: size_of::<SCROLLINFO>() as u32,
                        fMask: SIF_ALL,
                        ..Default::default()
                    };
                    if GetScrollInfo(hwnd, bar, &mut info).is_ok() {
                        let command = (wparam.0 & 0xffff) as i32;
                        info.nPos = match command {
                            x if x == SB_LINEUP.0 => info.nPos - 32,
                            x if x == SB_LINEDOWN.0 => info.nPos + 32,
                            x if x == SB_PAGEUP.0 => info.nPos - info.nPage as i32,
                            x if x == SB_PAGEDOWN.0 => info.nPos + info.nPage as i32,
                            x if x == SB_TOP.0 => info.nMin,
                            x if x == SB_BOTTOM.0 => info.nMax,
                            x if x == SB_THUMBTRACK.0 || x == SB_THUMBPOSITION.0 => info.nTrackPos,
                            _ => info.nPos,
                        };
                        info.fMask = SIF_POS;
                        SetScrollInfo(hwnd, bar, &info, true);
                        emit(context, WindowEvent::Pan);
                    }
                    return LRESULT(0);
                }
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
                | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP => {
                    if context.raw_touch
                        && GetMessageExtraInfo().0 as u32 & 0xffff_ff80 == 0xff51_5780
                    {
                        return LRESULT(0);
                    }
                    let before = context.buttons;
                    update_buttons(context, message, (wparam.0 >> 16) as u16);
                    let x = signed_low_word(lparam.0);
                    let y = signed_high_word(lparam.0);
                    context.last_pointer = (x, y);
                    emit(
                        context,
                        WindowEvent::Mouse(MouseEvent {
                            x,
                            y,
                            buttons: context.buttons,
                        }),
                    );
                    if before == 0 && context.buttons != 0 {
                        SetCapture(hwnd);
                    } else if before != 0 && context.buttons == 0 && GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                    return LRESULT(isize::from(matches!(
                        message,
                        WM_XBUTTONDOWN | WM_XBUTTONUP
                    )));
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let delta = ((wparam.0 as u32 >> 16) & 0xffff) as u16 as i16;
                    let steps = f32::from(delta) / 120.0;
                    let mut screen = POINT {
                        x: signed_low_word(lparam.0),
                        y: signed_high_word(lparam.0),
                    };
                    let point = ScreenToClient(hwnd, &mut screen)
                        .as_bool()
                        .then_some((screen.x, screen.y));
                    let (dx, dy) = if message == WM_MOUSEHWHEEL {
                        (steps, 0.0)
                    } else {
                        (0.0, steps)
                    };
                    let event = WindowEvent::Scroll { dx, dy, point };
                    emit(context, event);
                    return LRESULT(0);
                }
                WM_GESTURE => {
                    if let Some((point, gesture, phase)) = context
                        .gestures
                        .as_mut()
                        .and_then(|state| state.rd_gst(hwnd, lparam))
                    {
                        context.last_pointer = point;
                        emit(context, WindowEvent::Gesture(point, gesture, phase));
                        return LRESULT(0);
                    }
                }
                WM_TOUCH if context.raw_touch => {
                    if let Some(touches) = rd_touch(hwnd, wparam, lparam) {
                        if !touches.is_empty() {
                            emit(context, WindowEvent::Touch(touches));
                        }
                        return LRESULT(0);
                    }
                }
                WM_APP_SYSKEY => {
                    let down = (lparam.0 & 1) != 0;
                    let extended = (lparam.0 & 2) != 0;
                    let scan_code = (lparam.0 >> 8) as u8;
                    let _ = handle_key_event(context, wparam.0 as u32, down, extended, scan_code);
                    return LRESULT(0);
                }
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                    let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
                    let extended = (lparam.0 as usize & (1 << 24)) != 0;
                    let scan_code = (lparam.0 >> 16) as u8;
                    if handle_key_event(context, wparam.0 as u32, down, extended, scan_code) {
                        return LRESULT(0);
                    }
                    if matches!(message, WM_KEYDOWN | WM_KEYUP) {
                        return LRESULT(0);
                    }
                }
                WM_CHAR => {
                    if let Some(character) = char::from_u32(wparam.0 as u32) {
                        emit(context, WindowEvent::Char(character));
                    }
                    return LRESULT(0);
                }
                WM_DROPFILES => {
                    let drop = HDROP(wparam.0 as *mut std::ffi::c_void);
                    let count = DragQueryFileW(drop, 0xffff_ffff, None);
                    let mut paths = Vec::with_capacity(count as usize);
                    for index in 0..count {
                        let length = DragQueryFileW(drop, index, None) as usize;
                        let mut buffer = vec![0_u16; length + 1];
                        let written = DragQueryFileW(drop, index, Some(&mut buffer)) as usize;
                        buffer.truncate(written);
                        paths.push(PathBuf::from(String::from_utf16_lossy(&buffer)));
                    }
                    DragFinish(drop);
                    emit(context, WindowEvent::FilesDropped(paths));
                    return LRESULT(0);
                }
                WM_SETFOCUS => {
                    emit(context, WindowEvent::Focus(Window::key_locks()));
                    return LRESULT(0);
                }
                WM_KILLFOCUS => {
                    context.display_key = false;
                    context.quit_armed = false;
                    context.quit_esc_down = false;
                    if context.raw_touch {
                        emit(context, WindowEvent::TouchCancel);
                    }
                    if let Some(gestures) = context.gestures.as_mut() {
                        let cancelled = gestures.cncl();
                        let point = context.last_pointer;
                        for gesture in cancelled.into_iter().flatten() {
                            emit(
                                context,
                                WindowEvent::Gesture(point, gesture, GesturePhase::Cancelled),
                            );
                        }
                    }
                    let keys = std::mem::take(&mut context.held_keys);
                    for (virtual_key, extended, scan_code) in keys {
                        emit(
                            context,
                            WindowEvent::Key {
                                virtual_key,
                                down: false,
                                extended,
                                scan_code,
                            },
                        );
                    }
                    if context.buttons != 0 {
                        context.buttons = 0;
                        let (x, y) = context.last_pointer;
                        emit(context, WindowEvent::Mouse(MouseEvent { x, y, buttons: 0 }));
                    }
                    return LRESULT(0);
                }
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let _ = BeginPaint(hwnd, &mut paint);
                    let _ = EndPaint(hwnd, &paint);
                    emit(context, WindowEvent::Paint);
                    return LRESULT(0);
                }
                WM_SETCURSOR => {
                    if context.cursor.is_invalid() {
                        SetCursor(None);
                    } else {
                        SetCursor(Some(HCURSOR(context.cursor.0)));
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

/// 分发窗口事件；回调 panic 时结束消息泵。
fn emit(context: &mut WindowContext, event: WindowEvent) {
    let callback = &mut context.events;
    if catch_unwind(AssertUnwindSafe(|| callback(event))).is_err() {
        context.closed = true;
    }
}

/// 更新鼠标按钮状态。
fn update_buttons(context: &mut WindowContext, message: u32, extended: u16) {
    match message {
        WM_LBUTTONDOWN => context.buttons |= 1,
        WM_LBUTTONUP => context.buttons &= !1,
        WM_RBUTTONDOWN => context.buttons |= 2,
        WM_RBUTTONUP => context.buttons &= !2,
        WM_MBUTTONDOWN => context.buttons |= 4,
        WM_MBUTTONUP => context.buttons &= !4,
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let mask = match extended {
                1 => 8,
                2 => 16,
                _ => 0,
            };
            if message == WM_XBUTTONDOWN {
                context.buttons |= mask;
            } else {
                context.buttons &= !mask;
            }
        }
        _ => {}
    }
}

/// 取低 16 位并按有符号解释。
fn signed_low_word(value: isize) -> i32 {
    i32::from(value as u32 as u16 as i16)
}

/// 取高 16 位并按有符号解释。
fn signed_high_word(value: isize) -> i32 {
    i32::from((value as u32 >> 16) as u16 as i16)
}

/// 统一处理按键消息（含热键判断与状态记录）；返回真表示热键已内部消费。
fn handle_key_event(
    context: &mut WindowContext,
    virtual_key: u32,
    down: bool,
    extended: bool,
    scan_code: u8,
) -> bool {
    let key = (virtual_key, extended, scan_code);
    let shift_down = context
        .held_keys
        .iter()
        .any(|held| held.0 == u32::from(VK_SHIFT.0));
    let ctrl_down = context
        .held_keys
        .iter()
        .any(|held| held.0 == u32::from(VK_CONTROL.0));

    if key.0 == u32::from(VK_F11.0) {
        if context.display_key {
            context.display_key = down;
            return true;
        }
        if down && !context.held_keys.contains(&key) && ctrl_down && shift_down {
            context.display_key = true;
            emit(context, WindowEvent::NextDisplay);
            return true;
        }
    }
    if virtual_key == u32::from(VK_ESCAPE.0) {
        if context.quit_esc_down {
            context.quit_esc_down = down;
            return true;
        }
        // Shift 加两次独立的 Esc 按键退出串流。
        if down && shift_down && !context.held_keys.contains(&key) {
            context.quit_esc_down = true;
            context.quit_armed = !context.quit_armed;
            if !context.quit_armed {
                emit(context, WindowEvent::Close);
            }
            return true;
        }
    }
    if down {
        if !context.held_keys.contains(&key) {
            context.held_keys.push(key);
        }
    } else {
        context.held_keys.retain(|held| *held != key);
        if key.0 == u32::from(VK_SHIFT.0) {
            context.quit_armed = false;
        }
    }
    emit(
        context,
        WindowEvent::Key {
            virtual_key,
            down,
            extended,
            scan_code,
        },
    );
    false
}

/// 低级键盘钩子回调（参照 SDL2 `WIN_KeyboardHookProc`）。
unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == 0 && CAPTURE_ENABLED.load(Ordering::Acquire) {
        let target_hwnd = CAPTURE_HWND.load(Ordering::Acquire);
        let fg = unsafe { GetForegroundWindow() }.0 as usize;
        if target_hwnd != 0 && fg == target_hwnd {
            let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            // 跳过 AltGr 合成的假 Left Ctrl。
            if info.scanCode == 0x21d {
                return LRESULT(1);
            }
            let msg = wparam.0 as u32;
            let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
            if down || up {
                let mapped: Option<(u32, bool)> = match info.vkCode as u16 {
                    x if x == VK_LWIN.0 => Some((u32::from(VK_LWIN.0), true)),
                    x if x == VK_RWIN.0 => Some((u32::from(VK_RWIN.0), true)),
                    x if x == VK_LMENU.0 => Some((0x12, false)),
                    x if x == VK_RMENU.0 => Some((0x12, true)),
                    x if x == VK_LCONTROL.0 => Some((u32::from(VK_CONTROL.0), false)),
                    x if x == VK_RCONTROL.0 => Some((u32::from(VK_CONTROL.0), true)),
                    x if x == VK_TAB.0 => Some((u32::from(VK_TAB.0), false)),
                    x if x == VK_ESCAPE.0 => Some((u32::from(VK_ESCAPE.0), false)),
                    _ => None,
                };
                if let Some((vk, extended)) = mapped {
                    let packed = isize::from(down)
                        | (isize::from(extended) << 1)
                        | (isize::from(info.scanCode as u8) << 8);
                    let _ = unsafe {
                        PostMessageW(
                            Some(HWND(target_hwnd as *mut c_void)),
                            WM_APP_SYSKEY,
                            WPARAM(vk as usize),
                            LPARAM(packed),
                        )
                    };
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;
    use std::{cell::Cell, rc::Rc};

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{CreateEventW, SetEvent};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardState, SetKeyboardState, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    use super::*;

    /// 验证退出需要两次 Esc，长按和失焦都不会触发退出。
    #[test]
    fn quit_esc() {
        let exits = Rc::new(Cell::new(0));
        let sink = exits.clone();
        let window = Window::create("Mirrorage exit test", 160, 120, move |event| {
            if event == WindowEvent::Close {
                sink.set(sink.get() + 1);
            }
        })
        .expect("创建测试窗口");
        let key = |message, vk: VIRTUAL_KEY, scan: u8| unsafe {
            SendMessageW(
                window.hwnd(),
                message,
                Some(WPARAM(usize::from(vk.0))),
                Some(LPARAM(isize::from(scan) << 16)),
            );
        };
        key(WM_KEYDOWN, VK_SHIFT, 0x2a);
        key(WM_KEYDOWN, VK_ESCAPE, 1);
        key(WM_KEYDOWN, VK_ESCAPE, 1);
        key(WM_KEYUP, VK_ESCAPE, 1);
        assert_eq!(exits.get(), 0);

        unsafe { SendMessageW(window.hwnd(), WM_KILLFOCUS, None, None) };
        key(WM_KEYDOWN, VK_SHIFT, 0x2a);
        key(WM_KEYDOWN, VK_ESCAPE, 1);
        key(WM_KEYUP, VK_ESCAPE, 1);
        assert_eq!(exits.get(), 0);
        key(WM_KEYDOWN, VK_ESCAPE, 1);
        key(WM_KEYDOWN, VK_ESCAPE, 1);
        key(WM_KEYUP, VK_ESCAPE, 1);
        assert_eq!(exits.get(), 1);
    }

    /// 验证焦点消息携带当前锁定键位图。
    #[test]
    fn focus_locks() {
        let received = Rc::new(Cell::new(None));
        let sink = received.clone();
        let window = Window::create("Mirrorage focus test", 160, 120, move |event| {
            if let WindowEvent::Focus(locks) = event {
                sink.set(Some(locks));
            }
        })
        .expect("创建测试窗口");
        received.set(None);
        let mut saved = [0; 256];
        unsafe {
            GetKeyboardState(&mut saved).expect("保存键盘状态");
            let mut keys = saved;
            keys[usize::from(VK_SCROLL.0)] |= 1;
            keys[usize::from(VK_NUMLOCK.0)] &= !1;
            keys[usize::from(VK_CAPITAL.0)] |= 1;
            SetKeyboardState(&keys).expect("设置测试键盘状态");
            SendMessageW(window.hwnd(), WM_SETFOCUS, None, None);
            SetKeyboardState(&saved).expect("恢复键盘状态");
        }
        assert_eq!(received.get(), Some(0b101));
    }

    /// 验证窗口尺寸保持不变时仍上报 DPI 变化。
    #[test]
    fn dpi_event() {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

        let received = Rc::new(Cell::new(false));
        let sink = received.clone();
        let window = Window::create("Mirrorage DPI test", 160, 120, move |event| {
            if event == WindowEvent::Dpi {
                sink.set(true);
            }
        })
        .expect("创建测试窗口");
        let size = window.size().unwrap();
        let mut rect = RECT::default();
        received.set(false);
        unsafe {
            GetWindowRect(window.hwnd(), &mut rect).unwrap();
            SendMessageW(
                window.hwnd(),
                WM_DPICHANGED,
                Some(WPARAM(144 | (144 << 16))),
                Some(LPARAM(&rect as *const RECT as isize)),
            );
        }
        assert_eq!(window.size().unwrap(), size);
        assert!(received.get());
    }

    /// 验证没有先发送移动消息时也能得到滚轮位置和方向。
    #[test]
    fn wheel_point() {
        use windows::Win32::Graphics::Gdi::ClientToScreen;

        let received = Rc::new(Cell::new(None));
        let sink = received.clone();
        let window = Window::create("Mirrorage wheel test", 160, 120, move |event| {
            if let WindowEvent::Scroll { dx, dy, point } = event {
                sink.set(Some((dx, dy, point)));
            }
        })
        .expect("创建测试窗口");
        let mut point = POINT { x: 14, y: 21 };
        assert!(unsafe { ClientToScreen(window.hwnd(), &mut point) }.as_bool());
        let packed =
            (u32::from(point.x as i16 as u16) | (u32::from(point.y as i16 as u16) << 16)) as isize;
        for (message, expected) in [(WM_MOUSEWHEEL, (0.0, 1.0)), (WM_MOUSEHWHEEL, (1.0, 0.0))] {
            unsafe {
                SendMessageW(
                    window.hwnd(),
                    message,
                    Some(WPARAM(120 << 16)),
                    Some(LPARAM(packed)),
                )
            };
            assert_eq!(
                received.get(),
                Some((expected.0, expected.1, Some((14, 21))))
            );
        }
    }

    /// 验证消息唤醒和自动复位的帧事件可分别处理。
    #[test]
    fn wait_signal() {
        let window = Window::create("Mirrorage wait test", 160, 120, |_| {}).expect("创建窗口");
        assert!(window.pump());
        let event = unsafe { CreateEventW(None, false, false, windows::core::PCWSTR::null()) }
            .expect("创建帧事件");
        post_media_wake(window.wake_handle());
        let message = window.wait_on(Duration::from_secs(1), Some(event));
        assert!(window.pump());
        unsafe { SetEvent(event) }.expect("发出帧事件");
        let deadline = Instant::now() + Duration::from_secs(1);
        let ready = loop {
            let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
                break false;
            };
            if window.wait_on(wait, Some(event)).expect("等待帧事件") {
                break true;
            }
            assert!(window.pump());
        };
        let consumed = window.wait_on(Duration::ZERO, Some(event));
        unsafe { CloseHandle(event) }.expect("关闭帧事件");
        assert!(!message.expect("等待消息"));
        assert!(ready);
        assert!(!consumed.expect("读取已消费事件"));
    }
}
