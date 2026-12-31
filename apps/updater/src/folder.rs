//! Windows' own window to choose a folder.

use std::{path::PathBuf, ptr::null};

use windows_sys::{
    Win32::{
        Foundation::MAX_PATH,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{
            Shell::{
                BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
                SHGetPathFromIDListW,
            },
            WindowsAndMessaging::GetForegroundWindow,
        },
    },
    core::w,
};

/// Nothing when the user cancels. This program ends right after, and Windows then frees what it opened here.
pub fn choose() -> Option<PathBuf> {
    let mut path = [0u16; MAX_PATH as usize];
    let chosen = unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let list = SHBrowseForFolderW(&BROWSEINFOW {
            // WoB Manager, where the user just clicked.
            hwndOwner: GetForegroundWindow(),
            lpszTitle: w!("Choose the folder with db.key and db.pem"),
            ulFlags: BIF_NEWDIALOGSTYLE | BIF_RETURNONLYFSDIRS,
            ..Default::default()
        });
        !list.is_null() && SHGetPathFromIDListW(list, path.as_mut_ptr()) != 0
    };
    let end = path.iter().position(|c| *c == 0)?;
    chosen.then(|| String::from_utf16_lossy(&path[..end]).into())
}
