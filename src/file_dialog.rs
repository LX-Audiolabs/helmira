//! UI-thread-only native file chooser for preset import/export.
//!
//! shortcut: Windows only via `GetOpen/SaveFileNameW`. Non-Windows returns
//! `None` (cancel and unsupported look the same); add zenity/kdialog or `rfd`
//! when Linux/macOS preset I/O ships.

use std::path::PathBuf;

#[cfg(windows)]
fn choose(save: bool, extension: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let mut file = [0u16; 1024];
    let filter: Vec<u16> = format!("{extension} preset\0*.{extension}\0Alle Dateien\0*.*\0\0")
        .encode_utf16()
        .collect();
    let default_extension: Vec<u16> = format!("{extension}\0").encode_utf16().collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: unsafe { GetForegroundWindow() },
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        lpstrDefExt: default_extension.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let selected = unsafe {
        if save {
            GetSaveFileNameW(&raw mut dialog)
        } else {
            GetOpenFileNameW(&raw mut dialog)
        }
    };
    if selected == 0 {
        return None;
    }
    let len = file.iter().position(|ch| *ch == 0)?;
    Some(OsString::from_wide(&file[..len]).into())
}

#[cfg(not(windows))]
fn choose(_save: bool, _extension: &str) -> Option<PathBuf> {
    None
}

pub(crate) fn open_helmira() -> Option<PathBuf> {
    choose(false, "helmira")
}
pub(crate) fn import_helm() -> Option<PathBuf> {
    choose(false, "helm")
}
pub(crate) fn export_helmira() -> Option<PathBuf> {
    choose(true, "helmira")
}
