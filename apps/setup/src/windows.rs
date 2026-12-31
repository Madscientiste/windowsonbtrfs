//! What the setup asks of Windows.

use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        Storage::FileSystem::{MOVE_FILE_FLAGS, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, IPersistFile,
            },
            LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
            Registry::*,
            SystemInformation::GetSystemWindowsDirectoryW,
        },
        UI::{
            Shell::{IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink},
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, w},
};

/// The line in Windows' list of installed apps.
pub const ENTRY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WindowsOnBtrfsManager";
const TITLE: PCWSTR = w!("WoB Manager");

/// Windows reads this before it starts the program: take the libraries that it names from System32. The two numbers are the
/// size and DependentLoadFlags of IMAGE_LOAD_CONFIG_DIRECTORY64.
#[unsafe(no_mangle)]
#[used]
static _load_config_used: [u64; 40] = {
    let mut all = [0; 40];
    all[0] = 320;
    // LOAD_LIBRARY_SEARCH_SYSTEM32, in the high half of the 16 bits at 0x4e
    all[0x48 / 8] = 0x800 << 48;
    all
};

/// The same for the libraries that Windows loads later.
pub fn libraries_from_system32() -> Result<()> {
    Ok(unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }?)
}

pub fn tell(text: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            TITLE,
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
        )
    };
}

pub fn try_again(text: &str) -> bool {
    let box_ = MB_RETRYCANCEL | MB_ICONWARNING | MB_SETFOREGROUND;
    unsafe { MessageBoxW(None, &HSTRING::from(text), TITLE, box_) == IDRETRY }
}

pub fn ask(text: &str) -> bool {
    let box_ = MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND;
    unsafe { MessageBoxW(None, &HSTRING::from(text), TITLE, box_) == IDYES }
}

/// Asks Windows, because a user can change what %ProgramFiles% says.
pub fn known_folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let path = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        Ok(path.into())
    }
}

pub fn has_btrfs() -> Result<bool> {
    Ok(read(r"SYSTEM\CurrentControlSet\Services\btrfs", "ImagePath").is_some())
}

pub fn read(key: &str, name: &str) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let kind = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let found = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            &name,
            kind,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    found
        .is_ok()
        .then(|| String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]))
}

pub fn write(key: &str, name: &str, text: &str) -> Result<()> {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    set(key, name, REG_SZ, &bytes)
}

pub fn write_number(key: &str, name: &str, number: u32) -> Result<()> {
    set(key, name, REG_DWORD, &number.to_le_bytes())
}

fn set(key: &str, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<()> {
    let (key, wide) = (HSTRING::from(key), HSTRING::from(name));
    let data = Some(bytes.as_ptr().cast());
    unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            &wide,
            kind.0,
            data,
            bytes.len() as u32,
        )
    }
    .ok()
    .with_context(|| format!("Windows did not save {name}"))
}

pub fn delete_key(key: &str) -> Result<()> {
    match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(key)) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        done => done
            .ok()
            .with_context(|| format!("Windows did not delete {key}")),
    }
}

pub fn make_link(at: &Path, program: &Path, about: &str) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program))?;
        link.SetDescription(&HSTRING::from(about))?;
        Ok(link
            .cast::<IPersistFile>()?
            .Save(&HSTRING::from(at), true)?)
    }
}

/// Moves a program that still runs out of its folder. Windows deletes it at its next start.
pub fn delete_later(program: &Path) -> Result<()> {
    let mut text = [0u16; 260];
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut text)) } as usize;
    let windows = PathBuf::from(OsString::from_wide(&text[..length]));
    let away = HSTRING::from(
        windows
            .join(format!(r"Temp\wob-setup-{}.exe", std::process::id()))
            .as_path(),
    );
    unsafe {
        MoveFileExW(&HSTRING::from(program), &away, MOVE_FILE_FLAGS(0))?;
        Ok(MoveFileExW(&away, None, MOVEFILE_DELAY_UNTIL_REBOOT)?)
    }
}
