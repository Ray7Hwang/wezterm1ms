//! Dragging files out of a window, the way Explorer does, and showing a
//! file selected in Explorer. Both go through the shell's own objects:
//! SHCreateDataObject builds the data object that Explorer would offer
//! for the files (CF_HDROP, shell ID lists, file names) and SHDoDragDrop
//! runs the drag with the shell's default drop source and drag image, so
//! the files can be dropped wherever files from Explorer can: a terminal
//! (this one too, through WM_DROPFILES), a browser, a chat window, a
//! folder.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use winapi::shared::guiddef::GUID;
use winapi::shared::windef::HWND;
use winapi::shared::winerror::HRESULT;
use winapi::um::unknwnbase::IUnknown;

type Pidl = *mut c_void;

#[link(name = "shell32")]
extern "system" {
    fn ILCreateFromPathW(path: *const u16) -> Pidl;
    fn ILFree(pidl: Pidl);
    fn ILFindLastID(pidl: *const c_void) -> Pidl;
    fn SHCreateDataObject(
        pidl_folder: *const c_void,
        cidl: u32,
        apidl: *const *const c_void,
        inner: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
    fn SHDoDragDrop(
        hwnd: HWND,
        data: *mut c_void,
        source: *mut c_void,
        allowed: u32,
        effect: *mut u32,
    ) -> HRESULT;
    fn SHOpenFolderAndSelectItems(
        pidl_folder: *const c_void,
        cidl: u32,
        apidl: *const *const c_void,
        flags: u32,
    ) -> HRESULT;
}

#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(reserved: *mut c_void) -> HRESULT;
}

const IID_IDATAOBJECT: GUID = GUID {
    Data1: 0x0000010e,
    Data2: 0,
    Data3: 0,
    Data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_LINK: u32 = 4;
const RPC_E_CHANGED_MODE: HRESULT = 0x80010106u32 as HRESULT;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// An absolute ID list, freed when dropped
struct IdList(Pidl);

impl IdList {
    fn from_path(path: &Path) -> anyhow::Result<Self> {
        let pidl = unsafe { ILCreateFromPathW(wide(path).as_ptr()) };
        anyhow::ensure!(!pidl.is_null(), "no shell item for {}", path.display());
        Ok(Self(pidl))
    }
}

impl Drop for IdList {
    fn drop(&mut self) {
        unsafe { ILFree(self.0) }
    }
}

/// OLE has to be set up on a thread before it can drag; doing it again is
/// harmless. A thread already in the multithreaded apartment can't, and
/// then dragging fails with an error rather than taking the thread over.
fn ensure_ole() -> anyhow::Result<()> {
    let hr = unsafe { OleInitialize(std::ptr::null_mut()) };
    anyhow::ensure!(
        hr >= 0,
        "OleInitialize failed: 0x{:08x}{}",
        hr as u32,
        if hr == RPC_E_CHANGED_MODE {
            " (the thread is in the multithreaded apartment)"
        } else {
            ""
        }
    );
    Ok(())
}

/// Drags the files, which must all be in the same folder, out of `hwnd`.
/// Returns when they are dropped or the drag is cancelled; meanwhile the
/// drag loop keeps dispatching the thread's messages, so the caller must
/// not be in the middle of handling one for the same window.
pub fn drag_files(hwnd: HWND, paths: &[PathBuf]) -> anyhow::Result<()> {
    anyhow::ensure!(!paths.is_empty(), "nothing to drag");
    let folder_path = paths[0]
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no folder", paths[0].display()))?;
    ensure_ole()?;

    let folder = IdList::from_path(folder_path)?;
    let items = paths
        .iter()
        .map(|p| IdList::from_path(p))
        .collect::<anyhow::Result<Vec<_>>>()?;
    // Relative to the folder: the last ID of each absolute list
    let children: Vec<*const c_void> = items
        .iter()
        .map(|item| unsafe { ILFindLastID(item.0) as *const c_void })
        .collect();

    unsafe {
        let mut data: *mut c_void = std::ptr::null_mut();
        let hr = SHCreateDataObject(
            folder.0,
            children.len() as u32,
            children.as_ptr(),
            std::ptr::null_mut(),
            &IID_IDATAOBJECT,
            &mut data,
        );
        anyhow::ensure!(
            hr >= 0 && !data.is_null(),
            "SHCreateDataObject failed: 0x{:08x}",
            hr as u32
        );

        let mut effect = 0u32;
        // Copy or link only: a drop on a folder of the same drive must not
        // move the file away from under the terminal
        let hr = SHDoDragDrop(
            hwnd,
            data,
            std::ptr::null_mut(),
            DROPEFFECT_COPY | DROPEFFECT_LINK,
            &mut effect,
        );
        (*(data as *mut IUnknown)).Release();
        // DRAGDROP_S_DROP and DRAGDROP_S_CANCEL are successes too
        anyhow::ensure!(hr >= 0, "SHDoDragDrop failed: 0x{:08x}", hr as u32);
        log::trace!("dragged {paths:?}: effect {effect}, hr 0x{:08x}", hr as u32);
    }
    Ok(())
}

/// Opens the folder of `path` in Explorer with `path` selected, reusing a
/// window that already shows that folder. Runs on a thread of its own: the
/// shell can take a while, and wants COM set up its own way.
pub fn reveal_in_explorer(path: PathBuf) {
    std::thread::spawn(move || {
        let result = (|| -> anyhow::Result<()> {
            ensure_ole()?;
            let item = IdList::from_path(&path)?;
            let hr = unsafe { SHOpenFolderAndSelectItems(item.0, 0, std::ptr::null(), 0) };
            anyhow::ensure!(
                hr >= 0,
                "SHOpenFolderAndSelectItems failed: 0x{:08x}",
                hr as u32
            );
            Ok(())
        })();
        if let Err(err) = result {
            log::error!("showing {} in Explorer: {err:#}", path.display());
        }
    });
}

