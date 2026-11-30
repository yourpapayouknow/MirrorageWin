//! OLE 拖放目标：接收 `CF_HDROP` 文件列表。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize,
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, Result as WinResult, implement};

use crate::error::Result;

/// `CF_HDROP` 剪贴板格式。
pub(crate) const CF_HDROP: u16 = 15;

/// 文件拖拽事件。
#[derive(Debug, Clone, PartialEq)]
pub enum FileDrag {
    Files(Vec<PathBuf>),
    Enter(Vec<PathBuf>, (i32, i32)),
    Move((i32, i32)),
    Drop((i32, i32)),
    Leave,
}

/// 拖放事件队列。
#[derive(Default)]
pub struct DropQueue {
    pub(crate) events: Vec<FileDrag>,
    pub(crate) preview: bool,
    pub(crate) sourcing: bool,
    active: bool,
}

pub type DroppedPaths = Arc<Mutex<DropQueue>>;

/// 拖放目标；收集文件路径供窗口线程取出。
#[implement(IDropTarget)]
pub struct DropTarget {
    dropped: DroppedPaths,
    hwnd: usize,
}

impl DropTarget {
    /// 创建拖放目标。
    pub fn new(dropped: DroppedPaths, hwnd: HWND) -> Self {
        Self {
            dropped,
            hwnd: hwnd.0 as usize,
        }
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let Ok(queue) = self.dropped.lock() else {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        };
        if queue.sourcing {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        }
        unsafe { *effect = DROPEFFECT_COPY };
        let preview = queue.preview;
        drop(queue);
        if preview {
            let paths = file_paths(data);
            if !paths.is_empty()
                && let Some(point) = client_pt(self.hwnd, point)
                && let Ok(mut queue) = self.dropped.lock()
            {
                queue.active = true;
                queue.events.push(FileDrag::Enter(paths, point));
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let Ok(mut queue) = self.dropped.lock() else {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        };
        if queue.sourcing {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        }
        unsafe { *effect = DROPEFFECT_COPY };
        if queue.active
            && let Some(point) = client_pt(self.hwnd, point)
        {
            if let Some(FileDrag::Move(previous)) = queue.events.last_mut() {
                *previous = point;
            } else {
                queue.events.push(FileDrag::Move(point));
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> WinResult<()> {
        if let Ok(mut queue) = self.dropped.lock()
            && std::mem::take(&mut queue.active)
        {
            queue.events.push(FileDrag::Leave);
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let Ok(mut queue) = self.dropped.lock() else {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        };
        if queue.sourcing {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        }
        unsafe { *effect = DROPEFFECT_COPY };
        if std::mem::take(&mut queue.active) {
            queue
                .events
                .push(client_pt(self.hwnd, point).map_or(FileDrag::Leave, FileDrag::Drop));
            return Ok(());
        }
        drop(queue);
        let paths = file_paths(data);
        if !paths.is_empty()
            && let Ok(mut queue) = self.dropped.lock()
        {
            queue.events.push(FileDrag::Files(paths));
        }
        Ok(())
    }
}

/// 转换拖放坐标。
fn client_pt(hwnd: usize, point: &POINTL) -> Option<(i32, i32)> {
    let mut point = POINT {
        x: point.x,
        y: point.y,
    };
    // SAFETY: HWND 来自仍注册拖放的窗口。
    unsafe { ScreenToClient(HWND(hwnd as *mut _), &mut point) }
        .as_bool()
        .then_some((point.x, point.y))
}

/// 提取文件拖放路径。
fn file_paths(data: Ref<IDataObject>) -> Vec<PathBuf> {
    let Some(data) = data.as_ref() else {
        return Vec::new();
    };
    let format = FORMATETC {
        cfFormat: CF_HDROP,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut medium: STGMEDIUM = match unsafe { data.GetData(&format) } {
        Ok(medium) => medium,
        Err(_) => return Vec::new(),
    };
    let handle = unsafe { medium.u.hGlobal };
    let pointer = unsafe { GlobalLock(handle) };
    let mut paths = Vec::new();
    if !pointer.is_null() {
        let drop = HDROP(pointer);
        let count = unsafe { DragQueryFileW(drop, 0xffff_ffff, None) };
        for index in 0..count {
            let length = unsafe { DragQueryFileW(drop, index, None) } as usize;
            let mut buffer = vec![0_u16; length + 1];
            let written = unsafe { DragQueryFileW(drop, index, Some(&mut buffer)) } as usize;
            buffer.truncate(written);
            paths.push(PathBuf::from(String::from_utf16_lossy(&buffer)));
        }
        let _ = unsafe { GlobalUnlock(handle) };
    }
    unsafe { ReleaseStgMedium(&mut medium) };
    paths
}

/// 为窗口注册 OLE 拖放目标。
pub fn register(hwnd: windows::Win32::Foundation::HWND) -> Result<(IDropTarget, DroppedPaths)> {
    let dropped = Arc::new(Mutex::new(DropQueue::default()));
    unsafe {
        let _ = OleInitialize(None);
    }
    let target: IDropTarget = DropTarget::new(Arc::clone(&dropped), hwnd).into();
    unsafe { RegisterDragDrop(hwnd, &target) }?;
    Ok((target, dropped))
}

/// 注销窗口拖放目标。
pub fn unregister(hwnd: windows::Win32::Foundation::HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}
