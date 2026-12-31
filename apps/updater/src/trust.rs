//! What Windows says about the signature of a driver, and about which ones it starts.

use std::{path::Path, ptr::null_mut};

use anyhow::{Result, ensure};
use windows_sys::{
    Wdk::System::SystemInformation::NtQuerySystemInformation,
    Win32::{
        Foundation::{CERT_E_CHAINING, CERT_E_EXPIRED, CERT_E_UNTRUSTEDROOT},
        Security::WinTrust::*,
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    },
};
use wob_disk::windows::wide;

/// Whether the signature belongs to this very file. The certificate alone also comes out of a file that changed later.
pub fn signature_is_whole(file: &Path) -> Result<()> {
    let path = wide(&file.display().to_string());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut ask = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let said = unsafe { WinVerifyTrust(null_mut(), &mut action, (&raw mut ask).cast()) };
    // Programs don't trust our own certificate. That is right, and `can_start` looks at who signed.
    ensure!(
        [0, CERT_E_UNTRUSTEDROOT, CERT_E_CHAINING, CERT_E_EXPIRED].contains(&said),
        "the signature of the new driver is damaged ({said:#010x}), so nothing is installed"
    );
    Ok(())
}

/// None when Windows does not say.
pub fn secure_boot() -> Option<bool> {
    let state = r"SYSTEM\CurrentControlSet\Control\SecureBoot\State";
    number(state, "UEFISecureBootEnabled").map(|on| on != 0)
}

/// A number in the registry of the computer.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (error == 0).then_some(value)
}

/// A text in the registry of the computer.
pub fn text(key: &str, name: &str) -> Result<String> {
    let mut text = [0u16; 260];
    let mut size = size_of_val(&text) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    ensure!(
        error == 0,
        "Windows does not say its {name} (error {error})"
    );
    Ok(wob_disk::windows::text(&text))
}

/// What the Windows that runs does, not what its settings say. None when it does not say.
pub fn test_mode() -> Option<bool> {
    // SystemCodeIntegrityInformation: its own size, then its options. CODEINTEGRITY_OPTION_TESTSIGN is 2.
    let mut info = [8u32, 0];
    let status = unsafe { NtQuerySystemInformation(103, info.as_mut_ptr().cast(), 8, null_mut()) };
    (status >= 0).then_some(info[1] & 2 != 0)
}
