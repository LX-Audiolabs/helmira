//! UI-thread-only native file chooser for opening `.helmira` presets.
//!
//! shortcut: Windows only via `GetOpenFileNameW`. Non-Windows returns
//! `None` (cancel and unsupported look the same); add zenity/kdialog or `rfd`
//! when Linux/macOS preset I/O ships.

use std::path::PathBuf;

#[cfg(windows)]
fn open_with_extension(extension: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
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
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    let selected = unsafe { GetOpenFileNameW(&raw mut dialog) };
    if selected == 0 {
        return None;
    }
    let len = file.iter().position(|ch| *ch == 0)?;
    Some(OsString::from_wide(&file[..len]).into())
}

#[cfg(not(windows))]
fn open_with_extension(_extension: &str) -> Option<PathBuf> {
    None
}

pub(crate) fn open_helmira() -> Option<PathBuf> {
    open_with_extension("helmira")
}
