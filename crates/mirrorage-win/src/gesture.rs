//! Win32 触屏手势。

use std::ffi::c_void;
use std::mem::size_of;

use mirrorage_protocol::input::{Gesture, GesturePhase};
use mirrorage_protocol::touch::{Touch, TouchPhase};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::Touch::{
    CloseGestureInfoHandle, CloseTouchInputHandle, GESTURECONFIG, GESTUREINFO, GID_PAN, GID_ROTATE,
    GID_ZOOM, GetGestureInfo, GetTouchInputInfo, HGESTUREINFO, HTOUCHINPUT,
    REGISTER_TOUCH_WINDOW_FLAGS, RegisterTouchWindow, SetGestureConfig, TOUCHEVENTF_DOWN,
    TOUCHEVENTF_MOVE, TOUCHEVENTF_UP, TOUCHINPUT, UnregisterTouchWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{GF_BEGIN, GF_END};

use crate::error::Result;

const GC_PAN: u32 = 1;
const GC_PAN_WITH_SINGLE_FINGER_VERTICALLY: u32 = 2;
const GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY: u32 = 4;
const GC_PAN_WITH_INERTIA: u32 = 16;
const GC_ROTATE: u32 = 1;
const GC_ZOOM: u32 = 1;

/// 配置原生触控事件。
pub(crate) fn tch_mode(hwnd: HWND, enabled: bool) -> Result<()> {
    // SAFETY: 窗口由调用线程拥有。
    unsafe {
        if enabled {
            RegisterTouchWindow(hwnd, REGISTER_TOUCH_WINDOW_FLAGS(0))?;
        } else {
            UnregisterTouchWindow(hwnd)?;
        }
    }
    Ok(())
}

/// 读取系统触点。
pub(crate) fn rd_touch(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<Vec<Touch>> {
    let count = usize::from(wparam.0 as u16);
    if !(1..=256).contains(&count) {
        return None;
    }
    let handle = HTOUCHINPUT(lparam.0 as *mut c_void);
    let mut buffer = [TOUCHINPUT::default(); 16];
    let mut larger;
    let contacts = if count <= buffer.len() {
        &mut buffer[..count]
    } else {
        larger = vec![TOUCHINPUT::default(); count];
        &mut larger
    };
    // SAFETY: 缓冲可写，句柄来自 WM_TOUCH。
    unsafe { GetTouchInputInfo(handle, contacts, size_of::<TOUCHINPUT>() as i32).ok()? };
    // SAFETY: 当前消息已消费，窗口接管句柄。
    let _ = unsafe { CloseTouchInputHandle(handle) };
    Some(
        contacts
            .iter()
            .filter_map(|contact| {
                let phase = if contact.dwFlags.contains(TOUCHEVENTF_DOWN) {
                    TouchPhase::Began
                } else if contact.dwFlags.contains(TOUCHEVENTF_UP) {
                    TouchPhase::Ended
                } else if contact.dwFlags.contains(TOUCHEVENTF_MOVE) {
                    TouchPhase::Moved
                } else {
                    return None;
                };
                let mut point = POINT {
                    x: contact.x / 100,
                    y: contact.y / 100,
                };
                // SAFETY: point 可写，hwnd 为当前窗口。
                unsafe { ScreenToClient(hwnd, &mut point) }
                    .as_bool()
                    .then_some(Touch {
                        id: contact.dwID,
                        point: (point.x, point.y),
                        phase,
                    })
            })
            .collect(),
    )
}

/// Win32 手势累计量。
#[derive(Default)]
pub(crate) struct Gestures {
    distance: Option<u64>,
    rotation: Option<Option<f64>>,
    pan: Option<(i32, i32)>,
}

impl Gestures {
    /// 开启双指手势。
    pub(crate) fn enbl(hwnd: HWND) -> Result<()> {
        let config = [
            GESTURECONFIG {
                dwID: GID_ZOOM,
                dwWant: GC_ZOOM,
                dwBlock: 0,
            },
            GESTURECONFIG {
                dwID: GID_ROTATE,
                dwWant: GC_ROTATE,
                dwBlock: 0,
            },
            GESTURECONFIG {
                dwID: GID_PAN,
                dwWant: GC_PAN,
                dwBlock: GC_PAN_WITH_INERTIA
                    | GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY
                    | GC_PAN_WITH_SINGLE_FINGER_VERTICALLY,
            },
        ];
        // SAFETY: 窗口由调用线程拥有，配置数组在调用期间有效。
        unsafe { SetGestureConfig(hwnd, 0, &config, size_of::<GESTURECONFIG>() as u32)? };
        Ok(())
    }

    /// 读取并转换系统手势。
    pub(crate) fn rd_gst(
        &mut self,
        hwnd: HWND,
        lparam: LPARAM,
    ) -> Option<((i32, i32), Gesture, GesturePhase)> {
        let handle = HGESTUREINFO(lparam.0 as *mut c_void);
        let mut info = GESTUREINFO {
            cbSize: size_of::<GESTUREINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: 句柄来自 WM_GESTURE，未处理的消息由 DefWindowProcW 释放。
        unsafe { GetGestureInfo(handle, &mut info).ok()? };
        let mut client = POINT {
            x: i32::from(info.ptsLocation.x),
            y: i32::from(info.ptsLocation.y),
        };
        // SAFETY: client 可写，hwnd 为当前窗口。
        if !unsafe { ScreenToClient(hwnd, &mut client) }.as_bool() {
            return None;
        }
        let point = (client.x, client.y);
        let phase = if info.dwFlags & GF_END != 0 {
            GesturePhase::Ended
        } else if info.dwFlags & GF_BEGIN != 0 {
            GesturePhase::Began
        } else {
            GesturePhase::Changed
        };
        let ending = phase == GesturePhase::Ended;
        let beginning = phase == GesturePhase::Began;
        let gesture = match info.dwID {
            id if id == GID_ZOOM.0 => {
                let distance = info.ullArguments;
                let delta = self
                    .distance
                    .take()
                    .filter(|old| *old > 0 && !beginning)
                    .map_or(0.0, |old| distance as f64 / old as f64 - 1.0);
                self.distance = (!ending).then_some(distance);
                Gesture::Magnify(delta)
            }
            id if id == GID_ROTATE.0 => self.rd_rot(info.ullArguments as u16, phase),
            id if id == GID_PAN.0 => {
                let (dx, dy) = self
                    .pan
                    .take()
                    .filter(|_| !beginning)
                    .map_or((0.0, 0.0), |old| {
                        (f64::from(point.0 - old.0), f64::from(point.1 - old.1))
                    });
                self.pan = (!ending).then_some(point);
                Gesture::Pan(dx, dy)
            }
            _ => return None,
        };
        // SAFETY: 当前消息已消费，窗口接管句柄。
        let _ = unsafe { CloseGestureInfoHandle(handle) };
        Some((point, gesture, phase))
    }

    /// 计算旋转增量。
    fn rd_rot(&mut self, argument: u16, phase: GesturePhase) -> Gesture {
        if phase == GesturePhase::Began {
            self.rotation = Some(None);
            return Gesture::Rotate(0.0);
        }
        let angle = f64::from(argument) * 720.0 / 65_535.0 - 360.0;
        let delta = self
            .rotation
            .take()
            .flatten()
            .map_or(0.0, |old| (angle - old + 180.0).rem_euclid(360.0) - 180.0);
        self.rotation = (phase != GesturePhase::Ended).then_some(Some(angle));
        Gesture::Rotate(delta)
    }

    /// 取消仍在进行的手势。
    pub(crate) fn cncl(&mut self) -> [Option<Gesture>; 3] {
        [
            self.distance.take().map(|_| Gesture::Magnify(0.0)),
            self.rotation.take().map(|_| Gesture::Rotate(0.0)),
            self.pan.take().map(|_| Gesture::Pan(0.0, 0.0)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证旋转起点与角度增量。
    #[test]
    fn rot_dlt() {
        let mut gestures = Gestures::default();
        assert_eq!(
            gestures.rd_rot(0, GesturePhase::Began),
            Gesture::Rotate(0.0)
        );
        assert_eq!(
            gestures.rd_rot(47_322, GesturePhase::Changed),
            Gesture::Rotate(0.0)
        );
        let Gesture::Rotate(delta) = gestures.rd_rot(46_867, GesturePhase::Changed) else {
            panic!("expected rotation");
        };
        assert!((delta + 5.0).abs() < 0.01);
        assert_eq!(
            gestures.rd_rot(46_867, GesturePhase::Ended),
            Gesture::Rotate(0.0)
        );
        assert_eq!(gestures.cncl()[1], None);
        gestures.rd_rot(0, GesturePhase::Began);
        assert_eq!(gestures.cncl()[1], Some(Gesture::Rotate(0.0)));
    }
}
