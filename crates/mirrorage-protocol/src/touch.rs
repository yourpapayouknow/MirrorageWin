//! Apple HID 触屏报告。

use crate::display::{DisplayLayout, DisplayRect};

pub const HID_REPORT: u8 = 0x26;

/// 触点阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

/// 单个触点更新。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Touch {
    pub id: u32,
    pub point: (i32, i32),
    pub phase: TouchPhase,
}

/// 触点报告。
pub struct TouchReport {
    pub bytes: [u8; 78],
    pub motion: bool,
}

/// 触点槽位。
#[derive(Clone, Copy)]
struct Contact {
    id: u32,
    identity: u8,
    x: u16,
    y: u16,
    cancelled: bool,
}

/// 屏幕触点组。
#[derive(Default)]
pub struct TouchState {
    contacts: [Option<Contact>; 5],
    destination: Option<(u32, DisplayRect)>,
    identity: u8,
}

impl TouchState {
    /// 更新设备触点。
    pub fn upd(
        &mut self,
        layout: &DisplayLayout,
        touches: impl IntoIterator<Item = Touch>,
    ) -> [Option<TouchReport>; 2] {
        let mut changed = false;
        let mut motion = true;
        let mut leaving = 0_u8;
        for touch in touches {
            let slot = self
                .contacts
                .iter()
                .position(|contact| contact.is_some_and(|c| c.id == touch.id));
            let index = match (touch.phase, slot) {
                (TouchPhase::Began, None) => {
                    let Some(index) = self.contacts.iter().position(Option::is_none) else {
                        continue;
                    };
                    if self.destination.is_none() {
                        self.destination = touch_dst(layout, touch.point);
                    }
                    if self.destination.is_none() {
                        continue;
                    }
                    self.identity = self.identity % 255 + 1;
                    self.contacts[index] = Some(Contact {
                        id: touch.id,
                        identity: self.identity,
                        x: 0,
                        y: 0,
                        cancelled: false,
                    });
                    changed = true;
                    motion = false;
                    index
                }
                (TouchPhase::Began, Some(_)) | (_, None) => continue,
                (_, Some(index)) => index,
            };
            let (Some(contact), Some((_, area))) = (&mut self.contacts[index], self.destination)
            else {
                continue;
            };
            let x = axs(touch.point.0.saturating_sub(area.x), area.width);
            let y = axs(touch.point.1.saturating_sub(area.y), area.height);
            changed |= (x, y) != (contact.x, contact.y);
            (contact.x, contact.y) = (x, y);
            if matches!(touch.phase, TouchPhase::Cancelled | TouchPhase::Ended) {
                leaving |= 1 << index;
                motion = false;
                if touch.phase == TouchPhase::Cancelled {
                    contact.cancelled = true;
                    changed = true;
                }
            }
        }
        let update = changed.then(|| self.rprt(motion));
        let release = (leaving != 0).then(|| {
            for (index, contact) in self.contacts.iter_mut().enumerate() {
                if leaving & (1 << index) != 0 {
                    *contact = None;
                }
            }
            let report = self.rprt(false);
            if self.contacts.iter().all(Option::is_none) {
                self.destination = None;
            }
            report
        });
        [update, release]
    }

    /// 取消所有触点。
    pub fn cncl(&mut self) -> [Option<TouchReport>; 2] {
        if self.destination.is_none() {
            return [None, None];
        }
        for contact in self.contacts.iter_mut().flatten() {
            contact.cancelled = true;
        }
        let cancel = self.rprt(false);
        self.contacts = [None; 5];
        let release = self.rprt(false);
        self.destination = None;
        [Some(cancel), Some(release)]
    }

    /// 打包数字化仪报告。
    fn rprt(&self, motion: bool) -> TouchReport {
        let mut bytes = [0; 78];
        bytes[0] = HID_REPORT;
        bytes[2..4].copy_from_slice(&74_u16.to_le_bytes());
        bytes[4..6].copy_from_slice(&1_u16.to_le_bytes());
        let display = self.destination.map_or(0, |(display, _)| display);
        bytes[14..18].copy_from_slice(&display.to_le_bytes());
        bytes[18..20].copy_from_slice(&58_u16.to_le_bytes());
        let payload = &mut bytes[20..];
        payload[0] = 9;
        payload[2] = 5;
        let mut position = 0;
        for (index, contact) in self.contacts.iter().enumerate() {
            let Some(contact) = contact else { continue };
            let slot = 3 + position * 5;
            payload[slot] = index as u8;
            if contact.cancelled {
                let bit = 454 + position;
                payload[bit / 8] |= 1 << (bit % 8);
            } else {
                payload[slot] |= 0xc0;
            }
            payload[slot + 1..slot + 3].copy_from_slice(&contact.x.to_le_bytes());
            payload[slot + 3..slot + 5].copy_from_slice(&contact.y.to_le_bytes());
            payload[40 + index] = contact.identity;
            position += 1;
        }
        payload[1] = position as u8;
        TouchReport { bytes, motion }
    }
}

/// 选择触点所属的显示器。
fn touch_dst(layout: &DisplayLayout, point: (i32, i32)) -> Option<(u32, DisplayRect)> {
    let first = layout.displays.first()?;
    let frame = DisplayRect {
        x: 0,
        y: 0,
        width: i32::from(layout.framebuffer_width),
        height: i32::from(layout.framebuffer_height),
    };
    if layout.current != u32::MAX {
        return Some((layout.current, frame));
    }
    if layout.displays.len() == 1 {
        return Some((first.id, frame));
    }
    let display = layout.displays.iter().find(|display| {
        let rect = display.backing;
        (rect.x..rect.x.saturating_add(rect.width)).contains(&point.0)
            && (rect.y..rect.y.saturating_add(rect.height)).contains(&point.1)
    })?;
    Some((display.id, display.backing))
}

/// 转换 HID 轴坐标。
fn axs(position: i32, size: i32) -> u16 {
    if size <= 0 {
        return 0;
    }
    (i64::from(position.clamp(0, size)) * i64::from(u16::MAX) / i64::from(size)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::Display;

    /// 验证触点生命周期与 HID 字节。
    #[test]
    fn hid_cntct() {
        let bounds = DisplayRect {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        };
        let layout = DisplayLayout {
            version: 3,
            desktop_width: 200,
            desktop_height: 100,
            framebuffer_width: 200,
            framebuffer_height: 100,
            current: u32::MAX,
            session_state: 4,
            displays: vec![Display {
                id: 76,
                density: 1.0,
                scale: 1.0,
                logical: bounds,
                backing: bounds,
                flags: 1,
            }],
        };
        let mut state = TouchState::default();
        let mut contact = Touch {
            id: 3,
            point: (100, 50),
            phase: TouchPhase::Began,
        };
        let [Some(report), None] = state.upd(&layout, [contact]) else {
            panic!("缺少按下报告")
        };
        assert!(!report.motion);
        assert_eq!(&report.bytes[..6], &[0x26, 0, 74, 0, 1, 0]);
        assert_eq!(&report.bytes[14..20], &[76, 0, 0, 0, 58, 0]);
        assert_eq!(
            &report.bytes[20..28],
            &[9, 1, 5, 0xc0, 0xff, 0x7f, 0xff, 0x7f]
        );
        assert_eq!(report.bytes[60], 1);
        contact.phase = TouchPhase::Cancelled;
        let [Some(cancel), Some(release)] = state.upd(&layout, [contact]) else {
            panic!("缺少释放报告")
        };
        assert_eq!(cancel.bytes[23], 0);
        assert_eq!(cancel.bytes[76], 0x40);
        assert_eq!(release.bytes[21], 0);
    }
}
