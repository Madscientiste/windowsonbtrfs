//! The boot loader: signs a new one with the Secure Boot key of this PC, and puts it on the boot partition.
//! This program ends right after, and Windows then frees what it opened here.

use std::{
    ffi::c_void,
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::{
    Win32::{
        Foundation::ERROR_ENVVAR_NOT_FOUND, Security::Cryptography::*,
        System::WindowsProgramming::GetFirmwareEnvironmentVariableW,
    },
    core::{PCWSTR, w},
};
use wob_disk::windows::{
    BOOT_TYPE, Layout, check, enable_privilege, open_disk, place_of, type_number, wide,
};

use crate::{
    check::save,
    firmware::{certificates, is_on},
    release::{Release, sum},
    trust::text,
};

/// The checksums of the release that the loader came from. Its signature changes the files themselves.
const NOTE: &str = "installed.txt";
const LOADER_FOLDER: &str = r"\EFI\WindowsOnBtrfs";
/// 64 blocks of 2048. The loader writes in it, and never makes it: docs/boot-log.md.
const LOG_SIZE: usize = 64 * 2048;
/// Where sbctl keeps db.key and db.pem, from the folder that a person chooses or from the top of a Linux.
const PLACES: [&str; 6] = [
    "",
    "db",
    r"keys\db",
    r"var\lib\sbctl\keys\db",
    r"lib\sbctl\keys\db", // when /var has its own subvolume
    r"usr\share\secureboot\keys\db",
];

/// Whether the release has another loader than the one that was installed last.
pub fn differs(release: &Release) -> Result<bool> {
    let installed = fs::read_to_string(boot_folder()?.join(NOTE)).unwrap_or_default();
    let new = release.loader_sums();
    Ok(!new.is_empty() && installed != new)
}

/// Secure Boot is on, and Windows doesn't have the key of this PC yet.
pub fn needs_key() -> Result<bool> {
    Ok(secure_boot()? && pc_key()?.is_none())
}

/// Takes the key that this PC trusts into Windows. Without a folder, it looks on all disks.
pub fn import_key(folder: Option<&Path>) -> Result<()> {
    let (key, certificate) = find_key("db", LISTS, folder)?;
    import(&key, &certificate)
}

/// The key and the certificate with this name, "db" or "PK", when the firmware has that certificate in its own variable.
pub fn find_key(name: &str, owner: PCWSTR, folder: Option<&Path>) -> Result<(Vec<u8>, Vec<u8>)> {
    let trusted = trusted(name, owner)?;
    let bases = folder.map_or_else(tops, |folder| vec![folder.to_owned()]);
    let places = PLACES.map(|place| place.replace("db", name));
    for place in bases.iter().flat_map(|b| places.iter().map(|p| b.join(p))) {
        let Ok(certificate) = fs::read(place.join(format!("{name}.pem"))) else {
            continue;
        };
        // Another program can have such a file too.
        let Ok(certificate) = decode(&certificate) else {
            continue;
        };
        if trusted.contains(&certificate) {
            let key = fs::read(place.join(format!("{name}.key")))
                .with_context(|| format!("read the key in {}", place.display()))?;
            return Ok((decode(&key)?, certificate));
        }
    }
    bail!("no key that this PC trusts was found. Choose the folder with {name}.key and {name}.pem")
}

/// Signs the loader of the release, keeps the present one as the spare, and puts the new one in place. `folder` has the
/// downloaded files.
pub fn install(release: &Release, folder: &Path) -> Result<()> {
    if !differs(release)? {
        return Ok(());
    }
    let key = if secure_boot()? {
        Some(pc_key()?.context(
            "Secure Boot is on, and Windows doesn't have the key of this PC yet. Import the key first",
        )?)
    } else {
        pc_key().unwrap_or_default()
    };
    let new = |name: &str| -> Result<Vec<u8>> {
        let file = release.files.iter().find(|f| f.name == name);
        let data = fs::read(folder.join(name))?;
        file.context("the release has no boot loader")?
            .check(&data)?;
        let Some(key) = key else { return Ok(data) };
        let signed = folder.join(format!("signed-{name}"));
        fs::write(&signed, data)?;
        sign(&signed, key)?;
        Ok(fs::read(signed)?)
    };
    let boot = boot_folder()?;
    let (loader, log) = (boot.join("loader.efi"), boot.join("boot.log"));
    let mut files = vec![
        (boot.join(r"drivers\btrfs.efi"), new("btrfs.efi")?),
        (boot.join("loader-old.efi"), fs::read(&loader)?),
    ];
    if fs::metadata(&log).map_or(0, |log| log.len()) != LOG_SIZE as u64 {
        let block = format!("{:2047}\n", "");
        files.push((log, block.repeat(LOG_SIZE / block.len()).into_bytes()));
    }
    // It comes last. Until then, the PC starts with the present one.
    files.push((loader, new("loader.efi")?));
    replace(&files)?;
    fs::write(boot.join(NOTE), release.loader_sums())?;
    save_partition()
}

pub fn good(error: i32, what: &str) -> Result<()> {
    ensure!(error == 0, "Windows did not {what} ({error:#010x})");
    Ok(())
}

/// Nothing changes before all files are on the partition. So a full partition stops this in time.
pub fn replace(files: &[(PathBuf, Vec<u8>)]) -> Result<()> {
    let beside = |file: &Path| file.with_extension("new");
    let written = files.iter().try_for_each(|(file, data)| {
        let _ = fs::remove_file(beside(file));
        save(&beside(file), data)
    });
    if let Err(error) = written {
        for (file, _) in files {
            let _ = fs::remove_file(beside(file));
        }
        return Err(error
            .context("the boot partition did not take the new files, so nothing changed there"));
    }
    for (file, _) in files {
        save_partition()?;
        fs::rename(beside(file), file).with_context(|| format!("replace {}", file.display()))?;
    }
    save_partition()
}

/// The partition with our boot loader, on the disk that this Windows was started from. It has no letter.
/// `SystemPartition` in the registry names another one when Microsoft's loader starts Windows and a partition before it was
/// deleted: that loader counts the empty place, and Windows doesn't.
pub fn boot_partition() -> Result<String> {
    let started = text(r"SYSTEM\CurrentControlSet\Control", "FirmwareBootDevice")?;
    let disk = started.split("partition(").next().unwrap_or_default();
    let (disk, _) = place_of(&format!(r"\\?\GLOBALROOT\ArcName\{disk}"))
        .with_context(|| format!("find the disk that Windows was started from, {started}"))?;
    let layout = Layout::read(&open_disk(disk, false).context("open the disk")?)?;
    let boot = type_number(BOOT_TYPE);
    let found: Vec<_> = layout
        .entries()
        .filter(|one| type_number(unsafe { one.Anonymous.Gpt.PartitionType }) == boot)
        .map(|one| {
            let number = one.PartitionNumber;
            format!(r"\\?\GLOBALROOT\Device\Harddisk{disk}\Partition{number}")
        })
        // A Linux on the same disk can have its own.
        .filter(|one| Path::new(&format!(r"{one}{LOADER_FOLDER}\loader.efi")).exists())
        .collect();
    match &found[..] {
        [one] => Ok(one.clone()),
        [] => bail!("our boot loader is not on the boot partition of this PC"),
        _ => bail!(
            "{} boot partitions of this PC have our boot loader, so it is not clear which one starts Windows",
            found.len()
        ),
    }
}

fn boot_folder() -> Result<PathBuf> {
    Ok(PathBuf::from(boot_partition()? + LOADER_FOLDER))
}

pub fn save_partition() -> Result<()> {
    let partition = OpenOptions::new()
        .read(true)
        .write(true)
        .open(boot_partition()?)?;
    partition.sync_all().context("save the boot partition")
}

/// Each disk, and each folder at its top: a Linux often has its files in a subvolume, such as "@".
fn tops() -> Vec<PathBuf> {
    let disks = ('C'..='Z').map(|letter| PathBuf::from(format!(r"{letter}:\")));
    disks
        .flat_map(|disk| {
            let inside = fs::read_dir(&disk).into_iter().flatten().flatten();
            let inside: Vec<_> = inside.map(|entry| entry.path()).collect();
            [disk].into_iter().chain(inside)
        })
        .collect()
}

/// A variable of the firmware. None when it has no such one.
pub fn variable(name: PCWSTR, owner: PCWSTR) -> Result<Option<Vec<u8>>> {
    enable_privilege("SeSystemEnvironmentPrivilege", "ask to read the firmware")?;
    let mut data = vec![0u8; 1 << 16];
    let (to, most) = (data.as_mut_ptr().cast(), data.len() as u32);
    let size = unsafe { GetFirmwareEnvironmentVariableW(name, owner, to, most) };
    if size == 0 {
        let error = io::Error::last_os_error();
        ensure!(
            error.raw_os_error() == Some(ERROR_ENVVAR_NOT_FOUND as i32),
            "could not read the settings of the firmware: {error}"
        );
        return Ok(None);
    }
    data.truncate(size as usize);
    Ok(Some(data))
}

pub const FIRMWARE: PCWSTR = w!("{8be4df61-93ca-11d2-aa0d-00e098032b8c}");

/// Asks the firmware, not Windows: with a boot loader from before version 0.2.0, Windows doesn't know it.
pub fn secure_boot() -> Result<bool> {
    is_on(variable(w!("SecureBoot"), FIRMWARE)?.as_deref())
        .context("this PC doesn't say whether Secure Boot is on, so its boot loader stays")
}

const LISTS: PCWSTR = w!("{d719b2cb-3d3a-4596-a3bc-dad00e67656f}");

/// The certificates in a variable of the firmware. Those in "db" may sign a boot loader.
fn trusted(name: &str, owner: PCWSTR) -> Result<Vec<Vec<u8>>> {
    let list = variable(wide(name).as_ptr(), owner)?;
    Ok(certificates(&list.unwrap_or_default()))
}

/// From the text that sbctl and openssl write.
fn decode(text: &[u8]) -> Result<Vec<u8>> {
    let mut data = vec![0u8; text.len()];
    let mut size = data.len() as u32;
    let ok = unsafe {
        CryptStringToBinaryA(
            text.as_ptr(),
            text.len() as u32,
            CRYPT_STRING_BASE64HEADER,
            data.as_mut_ptr(),
            &mut size,
            null_mut(),
            null_mut(),
        )
    };
    check(ok, "read the text of the key")?;
    data.truncate(size as usize);
    Ok(data)
}

/// The certificates of the computer that have a key.
fn store() -> Result<HCERTSTORE> {
    let (kind, computer) = (CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_LOCAL_MACHINE);
    let store = unsafe { CertOpenStore(kind, 0, 0, computer, w!("MY").cast()) };
    check(
        i32::from(!store.is_null()),
        "open the certificates of Windows",
    )?;
    Ok(store)
}

/// The imported certificate, when the firmware still trusts it.
fn pc_key() -> Result<Option<*const CERT_CONTEXT>> {
    let (trusted, store) = (trusted("db", LISTS)?, store()?);
    let mut found = null_mut();
    loop {
        found = unsafe { CertEnumCertificatesInStore(store, found) };
        if found.is_null() {
            return Ok(None);
        }
        let bytes = unsafe {
            std::slice::from_raw_parts((*found).pbCertEncoded, (*found).cbCertEncoded as usize)
        };
        let (kind, mut size) = (CERT_KEY_PROV_INFO_PROP_ID, 0);
        let has_key =
            unsafe { CertGetCertificateContextProperty(found, kind, null_mut(), &mut size) } != 0;
        if has_key && trusted.iter().any(|one| one == bytes) {
            return Ok(Some(found));
        }
    }
}

/// With a name, Windows saves the key.
fn load(key: &[u8], name: *const BCryptBufferDesc, flags: u32) -> Result<NCRYPT_KEY_HANDLE> {
    let mut provider = 0;
    let open = unsafe { NCryptOpenStorageProvider(&mut provider, MS_KEY_STORAGE_PROVIDER, 0) };
    good(open, "open its keys")?;
    let (mut handle, kind) = (0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB);
    let (data, size) = (key.as_ptr(), key.len() as u32);
    let error = unsafe { NCryptImportKey(provider, 0, kind, name, &mut handle, data, size, flags) };
    good(error, "take the key").map(|()| handle)
}

/// The key without saving it, and its certificate. Both have to belong together.
pub fn in_memory(
    key: &[u8],
    certificate: &[u8],
) -> Result<(NCRYPT_KEY_HANDLE, *const CERT_CONTEXT)> {
    let x509 = X509_ASN_ENCODING;
    let context = unsafe {
        CertCreateCertificateContext(x509, certificate.as_ptr(), certificate.len() as u32)
    };
    check(i32::from(!context.is_null()), "read the certificate")?;

    let handle = load(key, null(), 0)?;
    // As u64, so that the struct at its start is in the right place. A key of 4096 bits needs 600 bytes.
    let mut public = [0u64; 512];
    let mut size = size_of_val(&public) as u32;
    let public = public.as_mut_ptr().cast();
    check(
        unsafe { CryptExportPublicKeyInfo(handle, 0, x509, public, &mut size) },
        "read the public half of the key",
    )?;
    let of_certificate = unsafe { &(*(*context).pCertInfo).SubjectPublicKeyInfo };
    ensure!(
        unsafe { CertComparePublicKeyInfo(x509, of_certificate, public) } != 0,
        "the key and its certificate don't belong together"
    );
    Ok((handle, context))
}

/// Windows keeps the key of a computer for administrators only, and never gives it out again.
fn import(key: &[u8], certificate: &[u8]) -> Result<()> {
    let (_, context) = in_memory(key, certificate)?;
    let mut name = wide(&format!("Windows on btrfs {}", sum(certificate)));
    let mut part = BCryptBuffer {
        cbBuffer: size_of_val(&name[..]) as u32,
        BufferType: NCRYPTBUFFER_PKCS_KEY_NAME,
        pvBuffer: name.as_mut_ptr().cast(),
    };
    let list = BCryptBufferDesc {
        ulVersion: NCRYPTBUFFER_VERSION,
        cBuffers: 1,
        pBuffers: &mut part,
    };
    load(
        key,
        &list,
        NCRYPT_MACHINE_KEY_FLAG | NCRYPT_OVERWRITE_KEY_FLAG,
    )?;
    let place = CRYPT_KEY_PROV_INFO {
        pwszContainerName: name.as_mut_ptr(),
        pwszProvName: MS_KEY_STORAGE_PROVIDER.cast_mut(),
        dwFlags: CRYPT_MACHINE_KEYSET,
        ..Default::default()
    };
    let (kind, place) = (
        CERT_KEY_PROV_INFO_PROP_ID,
        (&raw const place).cast::<c_void>(),
    );
    check(
        unsafe { CertSetCertificateContextProperty(context, kind, 0, place) },
        "join the key and its certificate",
    )?;
    let again = CERT_STORE_ADD_REPLACE_EXISTING;
    check(
        unsafe { CertAddCertificateContextToStore(store()?, context, again, null_mut()) },
        "save the certificate",
    )
}

/// Not with PowerShell: it refuses a certificate that isn't marked for programs, and sbctl doesn't mark its own.
fn sign(file: &Path, key: *const CERT_CONTEXT) -> Result<()> {
    let path = wide(&file.display().to_string());
    let mut file = SIGNER_FILE_INFO {
        cbSize: size_of::<SIGNER_FILE_INFO>() as u32,
        pwszFileName: path.as_ptr(),
        ..Default::default()
    };
    let mut index = 0;
    let subject = SIGNER_SUBJECT_INFO {
        cbSize: size_of::<SIGNER_SUBJECT_INFO>() as u32,
        pdwIndex: &mut index,
        dwSubjectChoice: SIGNER_SUBJECT_FILE,
        Anonymous: SIGNER_SUBJECT_INFO_0 {
            pSignerFileInfo: &mut file,
        },
    };
    let mut chain = SIGNER_CERT_STORE_INFO {
        cbSize: size_of::<SIGNER_CERT_STORE_INFO>() as u32,
        pSigningCert: key,
        dwCertPolicy: SIGNER_CERT_POLICY_CHAIN,
        ..Default::default()
    };
    let signer = SIGNER_CERT {
        cbSize: size_of::<SIGNER_CERT>() as u32,
        dwCertChoice: SIGNER_CERT_STORE,
        Anonymous: SIGNER_CERT_0 {
            pCertStoreInfo: &mut chain,
        },
        ..Default::default()
    };
    let how = SIGNER_SIGNATURE_INFO {
        cbSize: size_of::<SIGNER_SIGNATURE_INFO>() as u32,
        algidHash: CALG_SHA_256,
        dwAttrChoice: SIGNER_NO_ATTR,
        ..Default::default()
    };
    let error = unsafe { SignerSign(&subject, &signer, &how, null(), null(), null(), null()) };
    good(error, "sign the boot loader")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::{File, LOADER};

    /// tests/loader-update runs this in a VM with Secure Boot, after it put the key of that PC on a Linux disk.
    #[test]
    #[ignore = "it changes the boot partition"]
    fn takes_the_key_and_installs() {
        let folder = PathBuf::from(std::env::var_os("LOADER").unwrap());
        let files = LOADER.map(|name| {
            let data = fs::read(folder.join(name)).unwrap();
            File {
                name: name.into(),
                size: data.len() as u64,
                sha256: sum(&data),
            }
        });
        let release = Release {
            version: "0.3.0".parse().unwrap(),
            changes: vec![],
            size: 0,
            files: files.into(),
            driver_needs: 0,
        };
        let loader = || fs::read(boot_folder().unwrap().join("loader.efi")).unwrap();
        let before = loader();
        let on = variable(w!("SecureBoot"), FIRMWARE).unwrap();
        println!("the firmware says SecureBoot = {on:?}");
        assert!(differs(&release).unwrap() && needs_key().unwrap());
        let refused = install(&release, &folder).unwrap_err().to_string();
        assert!(refused.contains("Import the key first"), "{refused}");
        assert!(loader() == before && differs(&release).unwrap());

        import_key(None).unwrap();
        assert!(!needs_key().unwrap());
        install(&release, &folder).unwrap();
        assert!(loader() != before && !differs(&release).unwrap());
    }
}
