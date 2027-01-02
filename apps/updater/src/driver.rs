//! The btrfs driver: which one runs, who signed it, and which one starts next time.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, ensure};
use windows_sys::{
    Wdk::System::SystemInformation::NtQuerySystemInformation,
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        Security::Cryptography::*,
        System::Registry::{
            HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_EXPAND_SZ, REG_OPTION_VOLATILE, REG_SZ,
            RRF_NOEXPAND, RRF_RT_ANY, RRF_RT_REG_EXPAND_SZ, RegCloseKey, RegCreateKeyExW,
            RegDeleteKeyValueW, RegDeleteKeyW, RegFlushKey, RegGetValueW, RegOpenKeyW,
            RegSetKeyValueW,
        },
    },
};
use wob_disk::windows::{DRIVER_OBJECT, check, wide};

use crate::{
    release::{Version, accepted, sum},
    trust::{secure_boot, signature_is_whole, test_mode},
};

pub const FOLDER: &str = r"C:\Windows\System32\drivers";
const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\btrfs";
const AGAIN: &str = "-again";
/// The old driver and then the new one, with their checksums. tools/driver-update/back-from-linux.sh reads it.
const NOTE: &str = "btrfs-update.sha256";
const PREVIOUS: &str = "PreviousImagePath";
/// Windows forgets this key at a restart, but not when it hibernates. tools/driver-update/update.ps1 uses it too. While it is
/// there, the driver that starts next has never started, and can't be the way back.
const WAITS: &str = r"SOFTWARE\btrfs-driver-update";

/// The file of the driver that Windows has in memory. The registry only says which one starts next time.
pub fn running() -> Result<PathBuf> {
    // SystemModuleInformationEx: a list with the size of each part first, the path at 48 and the checksum at 304.
    let mut data = vec![0u8; 4 << 20];
    let status = unsafe {
        NtQuerySystemInformation(77, data.as_mut_ptr().cast(), data.len() as u32, null_mut())
    };
    ensure!(status >= 0, "Windows gave no list of its drivers");
    let mut at = 0;
    loop {
        let part = data.get(at..at + 312).context("read the list of drivers")?;
        let path = part[48..304].split(|b| *b == 0).next().unwrap_or_default();
        let path = String::from_utf8_lossy(path);
        let name = path.rsplit('\\').next().unwrap_or_default();
        if name.to_lowercase().starts_with("btrfs") {
            let file = Path::new(FOLDER).join(name);
            let loaded = u32::from_le_bytes(part[304..308].try_into()?);
            ensure!(
                checksum(&fs::read(&file)?) == Some(loaded),
                "{} changed after Windows started. Restart first",
                file.display()
            );
            return Ok(file);
        }
        let next = usize::from(u16::from_le_bytes(part[..2].try_into()?));
        ensure!(next != 0, "no btrfs driver runs");
        at += next;
    }
}

/// The one that is in the header of a program.
fn checksum(file: &[u8]) -> Option<u32> {
    let number = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    number(number(60)? as usize + 88)
}

/// The file for the driver of a release. When a driver was taken back from Linux, the old one runs under the name of the new
/// one, and Windows holds that file. Then this is another name.
pub fn new_file(version: Version, running: &Path) -> PathBuf {
    let file = Path::new(FOLDER).join(format!("btrfs-{version}.sys"));
    if file.as_os_str().eq_ignore_ascii_case(running.as_os_str()) {
        return Path::new(FOLDER).join(format!("btrfs-{version}{AGAIN}.sys"));
    }
    file
}

/// The version in the name of a driver's file. The installer's own is just `btrfs.sys`.
pub fn version(file: &Path) -> Option<Version> {
    let name = file.file_name()?.to_str()?.to_lowercase();
    name.strip_prefix("btrfs-")?
        .strip_suffix(".sys")?
        .trim_end_matches(AGAIN)
        .parse()
        .ok()
}

/// Stops when Windows may refuse the new driver at its next start.
pub fn can_start(new: &Path, running: &Path) -> Result<()> {
    signature_is_whole(new)?;
    let same = signer(new)? == signer(running)?;
    accepted(same, secure_boot(), test_mode())
}

/// The certificate of who signed a program, byte for byte.
pub fn signer(file: &Path) -> Result<Vec<u8>> {
    let (mut store, mut message) = (null_mut(), null_mut());
    let path = wide(&file.display().to_string());
    let found = check(
        unsafe {
            CryptQueryObject(
                CERT_QUERY_OBJECT_FILE,
                path.as_ptr().cast(),
                CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
                CERT_QUERY_FORMAT_FLAG_BINARY,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut store,
                &mut message,
                null_mut(),
            )
        },
        "read who signed the driver",
    )
    .and_then(|()| certificate(store, message));
    unsafe {
        CryptMsgClose(message);
        CertCloseStore(store, 0);
    }
    found
}

fn certificate(store: HCERTSTORE, message: *mut std::ffi::c_void) -> Result<Vec<u8>> {
    let what = "read the signature of the driver";
    let mut size = 0;
    let kind = CMSG_SIGNER_CERT_INFO_PARAM;
    check(
        unsafe { CryptMsgGetParam(message, kind, 0, null_mut(), &mut size) },
        what,
    )?;
    // As u64, so that the struct at its start is in the right place.
    let mut info = vec![0u64; size.div_ceil(8) as usize];
    check(
        unsafe { CryptMsgGetParam(message, kind, 0, info.as_mut_ptr().cast(), &mut size) },
        what,
    )?;
    let found = unsafe {
        CertFindCertificateInStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            0,
            CERT_FIND_SUBJECT_CERT,
            info.as_ptr().cast(),
            null(),
        )
    };
    check(i32::from(!found.is_null()), what)?;
    let bytes = unsafe {
        std::slice::from_raw_parts((*found).pbCertEncoded, (*found).cbCertEncoded as usize)
    }
    .to_vec();
    unsafe { CertFreeCertificateContext(found) };
    Ok(bytes)
}

/// The file that Windows takes at its next start, as the registry says it.
pub fn starts_next() -> Result<String> {
    let mut path = [0u16; 260];
    let mut size = size_of_val(&path) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(SERVICE).as_ptr(),
            wide("ImagePath").as_ptr(),
            RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            null_mut(),
            path.as_mut_ptr().cast(),
            &mut size,
        )
    };
    ensure!(
        error == 0,
        "Windows does not say which driver it starts (error {error})"
    );
    Ok(String::from_utf16(
        path.split(|c| *c == 0).next().unwrap_or_default(),
    )?)
}

/// It is one value, so a power cut leaves the old one or the new one.
pub fn start_next(path: &str) -> Result<()> {
    write_path("ImagePath", path)
}

/// Packaged apps need this name. An older driver must not get it: Defender then scans nothing. Windows reads it when it
/// starts the driver, so it waits for a restart. Any other value that is there stays.
pub fn add_name() -> Result<()> {
    let missing = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(SERVICE).as_ptr(),
            wide("ObjectName").as_ptr(),
            RRF_RT_ANY | RRF_NOEXPAND,
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    if missing != ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    note_until_restart(WAITS)?;
    write_text("ObjectName", REG_SZ, DRIVER_OBJECT)
}

/// For the way back from Linux. `old` is the driver that runs.
pub fn write_note(old: &Path, new: &Path) -> Result<()> {
    let line = |file: &Path| -> Result<String> {
        let name = file.file_name().context("a driver has no name")?;
        // Linux needs the name as the disk has it.
        let mut all = fs::read_dir(FOLDER)?.filter_map(|entry| Some(entry.ok()?.file_name()));
        let name = all
            .find(|n| n.eq_ignore_ascii_case(name))
            .with_context(|| format!("{} is gone", file.display()))?;
        Ok(format!("{}  {}\n", sum(&fs::read(file)?), name.display()))
    };
    let text = format!("{}{}", line(old)?, line(new)?);
    let mut note = fs::File::create(Path::new(FOLDER).join(NOTE))?;
    note.write_all(text.as_bytes())?;
    note.sync_all()
        .context("save the note about the old driver")
}

/// Makes a key that Windows forgets at a restart.
pub fn note_until_restart(name: &str) -> Result<()> {
    let mut key = null_mut();
    let error = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(name).as_ptr(),
            0,
            null(),
            REG_OPTION_VOLATILE,
            KEY_ALL_ACCESS,
            null(),
            &mut key,
            null_mut(),
        )
    };
    ensure!(
        error == 0,
        "Windows did not note that it needs a restart (error {error})"
    );
    unsafe { RegCloseKey(key) };
    Ok(())
}

pub fn is_noted(name: &str) -> bool {
    let mut key = null_mut();
    let there = unsafe { RegOpenKeyW(HKEY_LOCAL_MACHINE, wide(name).as_ptr(), &mut key) } == 0;
    if there {
        unsafe { RegCloseKey(key) };
    }
    there
}

pub fn remove_note(name: &str) {
    unsafe { RegDeleteKeyW(HKEY_LOCAL_MACHINE, wide(name).as_ptr()) };
}

/// A driver starts next that never started, and this one runs.
pub fn begin(old: &Path) -> Result<()> {
    note_until_restart(WAITS)?;
    let name = old.file_name().context("a driver has no name")?;
    write_path(PREVIOUS, &format!(r"system32\drivers\{}", name.display()))
}

pub fn waits() -> bool {
    is_noted(WAITS)
}

pub fn forget() -> Result<()> {
    remove_note(WAITS);
    unsafe {
        RegDeleteKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(SERVICE).as_ptr(),
            wide(PREVIOUS).as_ptr(),
        )
    };
    fs::remove_file(Path::new(FOLDER).join(NOTE)).context("remove the note about the old driver")
}

fn write_path(name: &str, path: &str) -> Result<()> {
    write_text(name, REG_EXPAND_SZ, path)
}

fn write_text(name: &str, kind: u32, text: &str) -> Result<()> {
    let text = wide(text);
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(SERVICE).as_ptr(),
            wide(name).as_ptr(),
            kind,
            text.as_ptr().cast(),
            size_of_val(&text[..]) as u32,
        )
    };
    ensure!(
        error == 0,
        "Windows did not take the new driver (error {error})"
    );
    Ok(())
}

/// Windows writes the registry to the disk some seconds later. This does it now.
pub fn save_registry() -> Result<()> {
    let mut key = null_mut();
    let error = unsafe {
        match RegOpenKeyW(HKEY_LOCAL_MACHINE, wide("SYSTEM").as_ptr(), &mut key) {
            0 => {
                let error = RegFlushKey(key);
                RegCloseKey(key);
                error
            }
            error => error,
        }
    };
    ensure!(
        error == 0,
        "Windows did not save its registry (error {error})"
    );
    Ok(())
}
