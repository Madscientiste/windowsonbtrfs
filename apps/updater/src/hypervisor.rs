//! Lets Microsoft's loader start Windows with Secure Boot on. Only then does Windows start its hypervisor, which Docker,
//! WSL 2 and memory integrity need. Windows has to accept our driver first, with a policy on the boot partition and a value
//! in its registry. Until both are there, our own loader starts Windows as before.

use std::{
    ffi::c_void,
    fs::{self, OpenOptions},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use windows_sys::{
    Win32::{Security::Cryptography::*, System::Registry::*},
    core::w,
};
use wob_disk::{
    rights::{Descriptor, ONLY_ADMINISTRATORS_WRITE, make_folder},
    windows::{check, enable_privilege, registry_text, wide},
};

use crate::{
    check::{clear, own_folder, save, state as updates, turn_of_one},
    driver,
    firmware::{in_octets, loader_can},
    install::{CREATE_NO_WINDOW, take_snapshot},
    loader::{self, FIRMWARE, good},
    trust::number,
};

/// The boot loader starts a Windows with the value 0 by itself, instead of handing it to Microsoft's loader.
const READS_SIGNER_CHOICE: u32 = 2;
/// The same as in policy.ps1 and in the boot loader.
const POLICY: &str = "{6D0A7F15-2B43-4C9E-8F61-0E57B294D83C}";
const CONFIG: &str = r"C:\Windows\System32\config";
/// Both have this at the start of their name: the changed copy of the registry, and the one from before.
const COPY: &str = "SYSTEM.wob-";
const LOADED: &str = "SYSTEM-wob";
/// Windows forgets this key at a restart.
const WAITS: &str = r"SOFTWARE\btrfs-hypervisor-update";
/// Windows accepts drivers that the owner of the PC signed, and Smart App Control is off. That one refuses our driver, and
/// Windows then doesn't start. Windows protects the first and the last value while it uses them, but not in a copy.
const WANTED: [(&str, &str, u32); 3] = [
    ("Protected", "CustomKernelSignerLockedEnabled", 1),
    ("Policy", "VerifiedAndReputablePolicyState", 0),
    (
        "Protected",
        "VerifiedAndReputablePolicyStateMinValueSeen",
        0,
    ),
];

fn ci(set: &str, key: &str) -> String {
    format!(r"{set}\Control\CI\{key}")
}

/// What Windows uses now.
fn now(key: &str, name: &str) -> Option<u32> {
    number(&ci(r"SYSTEM\CurrentControlSet", key), name)
}

pub fn smart_app_control() -> bool {
    // 2 is its trial.
    matches!(now(WANTED[1].0, WANTED[1].1), Some(1 | 2))
}

/// "off", "restart", "on" or "no", and why this PC can't do it.
pub fn state() -> (&'static str, Option<String>) {
    let ask = || -> Result<_> {
        Ok(if driver::is_noted(WAITS) {
            ("restart", None)
        } else if policy_file()?.exists() && policy_counts()? {
            ("on", None)
        } else {
            refusal()?.map_or(("off", None), |why| ("no", Some(why.to_owned())))
        })
    };
    ask().unwrap_or_else(|error| ("no", Some(format!("{error:#}"))))
}

fn refusal() -> Result<Option<&'static str>> {
    let mark = loader::variable(
        w!("WindowsOnBtrfsLoader"),
        w!("{6d0a7f15-2b43-4c9e-8f61-0e57b294d83c}"),
    )?;
    Ok(if !loader::secure_boot()? {
        Some("Secure Boot is off, so Windows doesn't need this")
    } else if registry_text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "EditionID")?
        .starts_with("Core")
        || now("Protected", "Licensed") != Some(1)
    {
        Some("This edition of Windows can't do it. It needs Pro, Education or Enterprise")
    } else if !loader_can(&mark.unwrap_or_default(), READS_SIGNER_CHOICE) {
        Some(
            "The boot loader of this PC is too old for this. Install the newest version, and restart",
        )
    } else {
        None
    })
}

fn policy_file() -> Result<PathBuf> {
    let active = r"\EFI\Microsoft\Boot\CiPolicies\Active";
    Ok(PathBuf::from(loader::boot_partition()? + active).join(format!("{POLICY}.cip")))
}

/// Whether the Windows that runs was started with our policy.
fn policy_counts() -> Result<bool> {
    let said: Value = serde_json::from_str(&run("CiTool.exe", &["-lp", "-json"])?)?;
    let all = said["Policies"].as_array().context("read the policies")?;
    let id = POLICY.trim_matches(['{', '}']);
    Ok(all.iter().any(|policy| {
        let this = policy["PolicyID"].as_str().unwrap_or_default();
        this.eq_ignore_ascii_case(id) && policy["IsEnforced"] == true
    }))
}

/// Any error leaves a PC that starts as before. So does a power cut: the boot loader looks at the registry of the Windows
/// that starts, and that changes last.
pub fn on(folder: Option<&Path>) -> Result<()> {
    let _turn = turn_of_one()?;
    let now = updates()?;
    match now.hypervisor {
        "on" => return Ok(()),
        "no" => bail!(now.hypervisor_why.unwrap_or_default()),
        state => ensure!(
            state == "off" && !now.restart,
            "a change waits for a restart. Restart first"
        ),
    }
    let (key, certificate) = loader::find_key("PK", FIRMWARE, folder)?;
    take_snapshot("Before the hypervisor")?;
    let policy = sign(&make_policy(&certificate)?, &key, &certificate)?;
    let file = policy_file()?;
    let was_there = file.exists();
    let change = || {
        fs::create_dir_all(file.parent().context("the policy is in no folder")?)?;
        loader::replace(&[(file.clone(), policy)])?;
        driver::note_until_restart(WAITS)?;
        change_registry()
    };
    if let Err(error) = change() {
        driver::remove_note(WAITS);
        if !was_there {
            let _ = fs::remove_file(&file);
            let _ = loader::save_partition();
        }
        return Err(error);
    }
    save_c()
}

/// Our own loader starts Windows again. Smart App Control stays off.
pub fn off() -> Result<()> {
    let _turn = turn_of_one()?;
    let file = policy_file()?;
    if !file.exists() {
        return Ok(());
    }
    if policy_counts()? {
        driver::note_until_restart(WAITS)?;
    }
    fs::remove_file(file).context("remove the policy")?;
    loader::save_partition()
}

/// After the restart, Windows doesn't need these any more.
pub fn clean() -> Result<()> {
    for entry in fs::read_dir(CONFIG)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with(COPY) {
            fs::remove_file(&path).with_context(|| format!("delete {}", path.display()))?;
        }
    }
    Ok(())
}

/// Windows' own tools make it, in a folder where only an administrator can write.
fn make_policy(certificate: &[u8]) -> Result<Vec<u8>> {
    let folder = own_folder()?.join("policy");
    clear(&folder)?;
    make_folder(&folder, &Descriptor::new(ONLY_ADMINISTRATORS_WRITE)?)?;
    let make = || {
        let script = folder.join("policy.ps1");
        save(&script, include_bytes!("policy.ps1"))?;
        save(&folder.join("key.cer"), certificate)?;
        save(
            &folder.join("driver.cer"),
            &driver::signer(&driver::running()?)?,
        )?;
        let script = script.display().to_string();
        run(
            r"WindowsPowerShell\v1.0\powershell.exe",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &script],
        )?;
        fs::read(folder.join("policy.bin")).context("read the new policy")
    };
    let made = make();
    clear(&folder)?;
    made
}

/// Runs the text of a script. This way, no setting of Windows refuses it.
pub fn powershell(script: &str) -> Result<String> {
    run(
        r"WindowsPowerShell\v1.0\powershell.exe",
        &["-NoProfile", "-Command", script],
    )
}

/// Runs a program of Windows, and gives back what it said.
fn run(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(Path::new(r"C:\Windows\System32").join(program))
        .args(args)
        // PowerShell 7 puts its own modules there, and Windows' PowerShell can't load those.
        .env_remove("PSModulePath")
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .with_context(|| format!("start {program}"))?;
    ensure!(
        output.status.success(),
        "{program} failed. {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Windows only takes a policy in PKCS #7 of version 1. That is what this call makes of data with its own type.
fn sign(policy: &[u8], key: &[u8], certificate: &[u8]) -> Result<Vec<u8>> {
    let what = "sign the policy";
    let (key, context) = loader::in_memory(key, certificate)?;
    let mut signer = CMSG_SIGNER_ENCODE_INFO {
        cbSize: size_of::<CMSG_SIGNER_ENCODE_INFO>() as u32,
        pCertInfo: unsafe { (*context).pCertInfo },
        Anonymous: CMSG_SIGNER_ENCODE_INFO_0 { hNCryptKey: key },
        dwKeySpec: CERT_NCRYPT_KEY_SPEC,
        HashAlgorithm: CRYPT_ALGORITHM_IDENTIFIER {
            pszObjId: szOID_NIST_sha256.cast_mut(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut included = CRYPT_INTEGER_BLOB {
        cbData: certificate.len() as u32,
        pbData: certificate.as_ptr().cast_mut(),
    };
    let how = CMSG_SIGNED_ENCODE_INFO {
        cbSize: size_of::<CMSG_SIGNED_ENCODE_INFO>() as u32,
        cSigners: 1,
        rgSigners: &mut signer,
        cCertEncoded: 1,
        rgCertEncoded: &mut included,
        ..Default::default()
    };
    let kind = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;
    let how = (&raw const how).cast::<c_void>();
    let policy_type = windows_sys::core::s!("1.3.6.1.4.1.311.79.1");
    let message = unsafe { CryptMsgOpenToEncode(kind, 0, CMSG_SIGNED, how, policy_type, null()) };
    check(i32::from(!message.is_null()), what)?;
    let data = in_octets(policy).context("the policy has a strange size")?;
    check(
        unsafe { CryptMsgUpdate(message, data.as_ptr(), data.len() as u32, 1) },
        what,
    )?;
    let mut size = 0;
    let ask = |to, size: &mut u32| {
        let said = unsafe { CryptMsgGetParam(message, CMSG_CONTENT_PARAM, 0, to, size) };
        check(said, what)
    };
    ask(null_mut(), &mut size)?;
    let mut signed = vec![0u8; size as usize];
    ask(signed.as_mut_ptr().cast(), &mut size)?;
    signed.truncate(size as usize);
    Ok(signed)
}

/// Changes a copy of this part of the registry, and tells Windows to start with that one. What Windows writes there between
/// this and its restart is lost.
fn change_registry() -> Result<()> {
    if WANTED
        .iter()
        .all(|(key, name, value)| now(key, name) == Some(*value))
    {
        return Ok(());
    }
    clean()?;
    for right in ["SeBackupPrivilege", "SeRestorePrivilege"] {
        enable_privilege(right, "copy the registry")?;
    }
    let copy = |end: &str| wide(&format!(r"{CONFIG}\{COPY}{end}"));
    let (new, old, loaded) = (copy("new"), copy("old"), wide(LOADED));
    let (computer, system) = (HKEY_LOCAL_MACHINE, w!("SYSTEM"));
    let done = |error: u32, what: &str| good(error as i32, what);

    let mut key = null_mut();
    done(
        unsafe { RegOpenKeyW(computer, system, &mut key) },
        "open its registry",
    )?;
    let saved = unsafe { RegSaveKeyExW(key, new.as_ptr(), null(), REG_LATEST_FORMAT) };
    unsafe { RegCloseKey(key) };
    done(saved, "copy its registry")?;

    done(
        unsafe { RegLoadKeyW(computer, loaded.as_ptr(), new.as_ptr()) },
        "open the copy of its registry",
    )?;
    let changed = change_copy();
    let closed = unsafe { RegUnLoadKeyW(computer, loaded.as_ptr()) };
    changed?;
    done(closed, "close the copy of its registry")?;

    save_c()?;
    done(
        unsafe { RegReplaceKeyW(computer, system, new.as_ptr(), old.as_ptr()) },
        "take the changed registry for its next start",
    )
}

fn change_copy() -> Result<()> {
    let set = number(&format!(r"{LOADED}\Select"), "Current").context("read the copy")?;
    for (key, name, value) in WANTED {
        let key = ci(&format!(r"{LOADED}\ControlSet{set:03}"), key);
        let error = unsafe {
            RegSetKeyValueW(
                HKEY_LOCAL_MACHINE,
                wide(&key).as_ptr(),
                wide(name).as_ptr(),
                REG_DWORD,
                (&raw const value).cast(),
                4,
            )
        };
        good(error as i32, "change the copy of its registry")?;
    }
    Ok(())
}

fn save_c() -> Result<()> {
    let volume = OpenOptions::new().read(true).write(true).open(r"\\.\C:")?;
    volume.sync_all().context("save C:")
}
