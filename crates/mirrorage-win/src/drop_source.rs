//! Windows OLE 文件拖放源。

use std::cell::RefCell;
use std::mem::{ManuallyDrop, size_of};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_FAIL,
    E_NOTIMPL, E_OUTOFMEMORY, GlobalFree, LPARAM, POINT, S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize,
    OleUninitialize,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{DROPFILES, SHCreateStdEnumFmtEtc};
use windows::Win32::UI::WindowsAndMessaging::{
    MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_QUIT,
};
use windows::core::{BOOL, ComObject, Error, HRESULT, Ref, Result as WinResult, implement};

use crate::drop_target::CF_HDROP;
use crate::error::Result;

const E_PENDING: HRESULT = HRESULT(0x8000_000a_u32 as i32);

/// OLE 线程初始化。
struct OleThread;

impl Drop for OleThread {
    /// 结束 OLE 线程。
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

/// 拖放线程输入绑定。
struct InputLink {
    thread: u32,
    owner: u32,
}

impl Drop for InputLink {
    /// 解除线程输入绑定。
    fn drop(&mut self) {
        let _ = unsafe { AttachThreadInput(self.thread, self.owner, false) };
    }
}

/// 本地拖放状态。
#[derive(Default)]
pub struct DragCancel {
    requested: AtomicBool,
    released: AtomicBool,
    thread: Mutex<Option<u32>>,
}

impl DragCancel {
    /// 请求终止本地拖放。
    pub fn cncl(&self) {
        self.requested.store(true, Ordering::Release);
        if let Ok(thread) = self.thread.lock()
            && let Some(id) = *thread
        {
            let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// 执行原生文件拖放。
pub fn drg_out(
    owner: u32,
    cancelled: Arc<DragCancel>,
    load: impl FnOnce() -> std::result::Result<Vec<PathBuf>, String> + 'static,
) -> Result<bool> {
    if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
        return Ok(false);
    }
    unsafe { OleInitialize(None)? };
    let _ole = OleThread;
    let state = ComObject::new(FileData {
        load: RefCell::new(Some(Box::new(load))),
        paths: RefCell::new(None),
        drag: Arc::clone(&cancelled),
    });
    let data: IDataObject = state.to_interface();
    let source: IDropSource = DragSource {
        cancelled: Arc::clone(&cancelled),
    }
    .into();
    let mut effect = DROPEFFECT::default();
    let thread = unsafe { GetCurrentThreadId() };
    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    if !unsafe { AttachThreadInput(thread, owner, true) }.as_bool() {
        return Err(Error::from_thread().into());
    }
    let link = InputLink { thread, owner };
    {
        let mut active = cancelled.thread.lock().map_err(|_| Error::from(E_FAIL))?;
        if cancelled.requested.load(Ordering::Acquire) {
            return Ok(false);
        }
        *active = Some(thread);
    }
    let result = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    *cancelled.thread.lock().map_err(|_| Error::from(E_FAIL))? = None;
    drop(link);
    if cancelled.requested.load(Ordering::Acquire) && result != DRAGDROP_S_DROP {
        return Ok(false);
    }
    result.ok()?;
    if result != DRAGDROP_S_DROP || effect.0 & DROPEFFECT_COPY.0 == 0 {
        return Ok(false);
    }
    Ok(state.paths.borrow().is_some())
}

/// OLE 拖放鼠标状态。
#[implement(IDropSource)]
struct DragSource {
    cancelled: Arc<DragCancel>,
}

impl IDropSource_Impl for DragSource_Impl {
    /// 更新拖放状态。
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        let held = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0;
        if escape.as_bool() || self.cancelled.requested.load(Ordering::Acquire) {
            DRAGDROP_S_CANCEL
        } else if !held && !keys.contains(MK_LBUTTON) {
            self.cancelled.released.store(true, Ordering::Release);
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    /// 使用系统拖放光标。
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

type LoadFiles = Box<dyn FnOnce() -> std::result::Result<Vec<PathBuf>, String>>;

/// 按需提供拖放文件。
#[implement(IDataObject, Agile = false)]
struct FileData {
    load: RefCell<Option<LoadFiles>>,
    paths: RefCell<Option<Vec<PathBuf>>>,
    drag: Arc<DragCancel>,
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl IDataObject_Impl for FileData_Impl {
    /// 提取文件路径。
    fn GetData(&self, format: *const FORMATETC) -> WinResult<STGMEDIUM> {
        self.QueryGetData(format).ok()?;
        if !self.drag.released.load(Ordering::Acquire) {
            return Err(E_PENDING.into());
        }
        let mut paths = self
            .paths
            .try_borrow_mut()
            .map_err(|_| Error::from(E_FAIL))?;
        if paths.is_none() {
            let load = self.load.borrow_mut().take().ok_or(E_FAIL)?;
            *paths = Some(load().map_err(|error| Error::new(E_FAIL, error))?);
        }
        hdrop(paths.as_deref().ok_or(E_FAIL)?)
    }

    /// 拒绝外部存储。
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    /// 检查文件拖放格式。
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        if unsafe { format.as_ref() }.is_some_and(|value| {
            value.cfFormat == CF_HDROP
                && value.dwAspect == DVASPECT_CONTENT.0
                && value.tymed & TYMED_HGLOBAL.0 as u32 != 0
        }) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    /// 拒绝格式重写。
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        if let Some(out) = unsafe { out.as_mut() } {
            out.ptd = null_mut();
        }
        E_NOTIMPL
    }

    /// 拒绝外部数据。
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    /// 枚举文件拖放格式。
    fn EnumFormatEtc(&self, direction: u32) -> WinResult<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        unsafe {
            SHCreateStdEnumFmtEtc(&[FORMATETC {
                cfFormat: CF_HDROP,
                ptd: null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            }])
        }
    }

    /// 拒绝数据订阅。
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> WinResult<u32> {
        Err(E_NOTIMPL.into())
    }

    /// 拒绝取消订阅。
    fn DUnadvise(&self, _: u32) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    /// 拒绝枚举订阅。
    fn EnumDAdvise(&self) -> WinResult<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

/// 编码拖放路径。
fn hdrop(paths: &[PathBuf]) -> WinResult<STGMEDIUM> {
    let mut names = Vec::new();
    for path in paths {
        let native = path.as_os_str().encode_wide().collect::<Vec<_>>();
        let slash = u16::from(b'\\');
        let prefix = [slash, slash, u16::from(b'?'), slash];
        let unc = [u16::from(b'U'), u16::from(b'N'), u16::from(b'C'), slash];
        let path = native.strip_prefix(&prefix).unwrap_or(&native);
        if let Some(host) = path.strip_prefix(&unc) {
            names.extend([slash, slash]);
            names.extend(host);
        } else {
            names.extend(path);
        }
        names.push(0);
    }
    if names.is_empty() {
        return Err(DV_E_FORMATETC.into());
    }
    names.push(0);
    let head = size_of::<DROPFILES>();
    let bytes = head + names.len() * size_of::<u16>();
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes)? };
    let target = unsafe { GlobalLock(handle) }.cast::<u8>();
    if target.is_null() {
        let _ = unsafe { GlobalFree(Some(handle)) };
        return Err(E_OUTOFMEMORY.into());
    }
    unsafe {
        target.cast::<DROPFILES>().write_unaligned(DROPFILES {
            pFiles: head as u32,
            pt: POINT::default(),
            fNC: false.into(),
            fWide: true.into(),
        });
        copy_nonoverlapping(names.as_ptr(), target.add(head).cast(), names.len());
        let _ = GlobalUnlock(handle);
    }
    Ok(STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: handle },
        pUnkForRelease: ManuallyDrop::new(None),
    })
}

#[cfg(test)]
mod tests {
    use super::hdrop;
    use std::path::PathBuf;
    use windows::Win32::System::Ole::ReleaseStgMedium;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    /// 验证资源管理器拖放路径。
    #[test]
    fn shl_hdrop() {
        let mut medium = hdrop(&[
            PathBuf::from(r"\\?\D:\Temp\中文 +#.txt"),
            PathBuf::from(r"\\?\UNC\server\share\folder"),
        ])
        .expect("文件拖放");
        let drop = HDROP(unsafe { medium.u.hGlobal.0 });
        let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
        let paths = (0..count)
            .map(|index| {
                let mut wide = [0_u16; 128];
                let size = unsafe { DragQueryFileW(drop, index, Some(&mut wide)) };
                String::from_utf16(&wide[..size as usize]).expect("拖放路径")
            })
            .collect::<Vec<_>>();
        unsafe { ReleaseStgMedium(&mut medium) };
        assert_eq!(paths, [r"D:\Temp\中文 +#.txt", r"\\server\share\folder"]);
    }
}
