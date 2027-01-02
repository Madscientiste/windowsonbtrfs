//! Looks for new releases, at most once a day.

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    ptr::null_mut,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::{
    Foundation::ERROR_FILE_NOT_FOUND,
    System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
    System::Registry::{
        HKEY_LOCAL_MACHINE, REG_QWORD, REG_SZ, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_QWORD,
        RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
    },
};
use wob_disk::{
    rights::{Descriptor, ONLY_ADMINISTRATORS_WRITE, make_folder},
    windows::wide,
};

use crate::{
    driver,
    event::Updates,
    hypervisor,
    key::{KEY, VERSION},
    loader,
    release::{self, LATER_PROGRAMS, NOTE, PROGRAMS, Release, SIGNATURE, Version},
    share, web,
};

const SETTINGS: &str = r"SOFTWARE\WindowsOnBtrfs";
const ON: &str = "CheckForUpdates";
const LAST: &str = "LastUpdateCheck";
const ANSWERED: &str = "LastGoodUpdateCheck";
const A_DAY: u64 = 24 * 60 * 60;
/// Nobody reads more than this, and each one costs two requests.
const AT_MOST: usize = 10;

/// Before anything else, so that Windows never looks for a library beside the program or in the folder where it started.
pub fn libraries_from_system32() -> bool {
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) != 0 }
}

fn read(name: &str) -> Option<u64> {
    let (mut value, mut size) = (0u64, 8u32);
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(SETTINGS).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_QWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (error == 0).then_some(value)
}

fn write(name: &str, value: u64) -> Result<()> {
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            wide(SETTINGS).as_ptr(),
            wide(name).as_ptr(),
            REG_QWORD,
            (&raw const value).cast(),
            8,
        )
    };
    ensure!(
        error == 0,
        "Windows did not save the setting (error {error}). Run this as administrator"
    );
    Ok(())
}

pub fn turn(on: bool) -> Result<()> {
    write(ON, on.into())
}

/// Only an administrator can write there.
pub fn own_folder() -> Result<PathBuf> {
    let program = std::env::current_exe()?;
    let folder = program.parent().context("this program is in no folder")?;
    Ok(folder.to_owned())
}

/// The notes of the last check. Each one is checked again when it is read.
fn notes() -> Result<PathBuf> {
    Ok(own_folder()?.join("updates"))
}

/// The files of the release that is being installed.
pub fn downloads() -> Result<PathBuf> {
    Ok(own_folder()?.join("new"))
}

/// Two updates at the same time would mix their files. Windows closes the file when the program ends.
pub fn turn_of_one() -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(own_folder()?.join("update.lock"))
        .context("another update is busy")
}

/// Windows still has to put the programs of an update in their place.
fn waits_for_restart() -> Result<bool> {
    let what = "read what Windows does at its next start";
    let mut size = 0;
    let read = |to: *mut u16, size: &mut u32| unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(r"SYSTEM\CurrentControlSet\Control\Session Manager").as_ptr(),
            wide("PendingFileRenameOperations").as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            null_mut(),
            to.cast(),
            size,
        )
    };
    match read(null_mut(), &mut size) {
        0 => {}
        ERROR_FILE_NOT_FOUND => return Ok(false),
        error => bail!("could not {what} (error {error})"),
    }
    let mut list = vec![0u16; size as usize / 2 + 1];
    let error = read(list.as_mut_ptr(), &mut size);
    ensure!(error == 0, "could not {what} (error {error})");
    let ours = format!(r"\??\{}", downloads()?.join(PROGRAMS[3]).display());
    Ok(String::from_utf16_lossy(&list)
        .split('\0')
        .any(|path| path.eq_ignore_ascii_case(&ours)))
}

fn other_loader(release: &Release) -> bool {
    loader::differs(release).unwrap_or(false)
}

/// What the last check found, without a new one.
pub fn state() -> Result<Updates> {
    let version: Option<Version> = VERSION.map(str::parse).transpose()?;
    let ready = !KEY.is_empty();
    let driver = driver::running().ok();
    let sum = driver
        .as_ref()
        .and_then(|file| fs::read(file).ok())
        .map(|data| release::sum(&data));
    let new = match version {
        Some(version) if ready => known(version, sum.as_deref())?,
        _ => vec![],
    };
    let (hypervisor, hypervisor_why) = hypervisor::state();
    Ok(Updates {
        ready,
        on: read(ON) != Some(0),
        version,
        checked: read(LAST),
        answered: read(ANSWERED),
        needs_key: new.first().is_some_and(other_loader) && loader::needs_key().unwrap_or(false),
        new,
        driver: driver.and_then(|file| Some(file.file_name()?.to_str()?.to_owned())),
        restart: waits_for_restart()? || driver::waits(),
        hypervisor,
        hypervisor_why,
        smart_app_control: hypervisor::smart_app_control(),
        drives: share::drives(),
    })
}

pub fn check(now: bool) -> Result<Updates> {
    // A power cut can leave half a list. The next answer of GitHub makes it whole again.
    let mut state = state().or_else(|_| {
        clear(&notes()?)?;
        state()
    })?;
    // What a stopped update left. When one is busy, or waits for a restart, its files stay.
    if !state.restart
        && let Ok(_turn) = turn_of_one()
    {
        clear(&downloads()?)?;
        // Windows starts without it too, so a full boot partition doesn't stop the check.
        loader::refresh_fallback().ok();
        if state.hypervisor != "restart" {
            hypervisor::clean()?;
            // The updater from before this version installed the driver that runs, and gave it no name.
            let running = driver::running()
                .ok()
                .and_then(|file| driver::version(&file));
            if running.is_some() && running == state.version {
                driver::add_name()?;
                state.restart = driver::waits();
            }
        }
    }
    let (true, Some(version)) = (state.ready, state.version) else {
        return Ok(state);
    };
    let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    // A time in the future comes from a clock that was wrong.
    let fresh = state
        .checked
        .is_some_and(|last| (last..last + A_DAY).contains(&time));
    if !now && (fresh || !state.on) {
        return Ok(state);
    }
    // Without a second time, a failure would look like the good check of an older version, which wrote only the first.
    if state.answered.is_none() {
        write(ANSWERED, 0)?;
    }
    // First, so that a request that fails is not repeated all day.
    write(LAST, time)?;
    ask(version)?;
    write(ANSWERED, time)?;
    self::state()
}

/// Asks GitHub, and keeps the notes of the releases that count.
fn ask(version: Version) -> Result<()> {
    let found = release::list(&web::list()?, version)?;
    let mut notes_found = vec![];
    for new in found.into_iter().take(AT_MOST) {
        let note = web::file(new, NOTE, 1_000_000)?;
        let signature = String::from_utf8(web::file(new, SIGNATURE, 10_000)?)
            .context("a signature is no text")?;
        Release::read(&note, &signature, KEY, new)?;
        notes_found.push((new, note, signature));
    }
    let folder = notes()?;
    clear(&folder)?;
    make_folder(&folder, &Descriptor::new(ONLY_ADMINISTRATORS_WRITE)?)
        .context("make the folder for the notes")?;
    for (new, note, signature) in notes_found {
        save(&folder.join(format!("{new}.json")), &note)?;
        save(&folder.join(format!("{new}.minisig")), signature.as_bytes())?;
    }
    Ok(())
}

/// Writes a new file, and waits until the disk has it. Saving the whole disk leaves out a file that a virus scanner has open.
pub fn save(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = File::create_new(path).with_context(|| format!("make {}", path.display()))?;
    file.write_all(data)?;
    file.sync_all()
        .with_context(|| format!("save {}", path.display()))
}

pub fn clear(folder: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder).with_context(|| format!("clear {}", folder.display()))?;
    }
    Ok(())
}

fn read_note(path: &Path, version: Version) -> Result<Release> {
    let signature = fs::read_to_string(path.with_extension("minisig"))?;
    Release::read(&fs::read(path)?, &signature, KEY, version)
}

/// An older updater installed this version without the programs that it did not know. The signed note of this version is
/// still here, so they can follow. None of them runs yet, so that needs no restart.
pub fn add_later_programs() -> Result<()> {
    let version: Version = VERSION.context("this build has no version")?.parse()?;
    let folder = own_folder()?;
    let _turn = turn_of_one()?;
    let release = read_note(&notes()?.join(format!("{version}.json")), version)?;
    for file in &release.files {
        let to = folder.join(&file.name);
        if !LATER_PROGRAMS.contains(&file.name.as_str()) || to.exists() {
            continue;
        }
        let data = web::file(version, &file.name, file.size as usize)?;
        file.check(&data)?;
        // A power cut must not leave half a program under its real name.
        let half = to.with_extension("new");
        fs::remove_file(&half).ok();
        save(&half, &data)?;
        fs::rename(&half, &to)?;
    }
    Ok(())
}

/// What the last check found and this PC doesn't have. The newest is first.
fn known(programs: Version, driver: Option<&str>) -> Result<Vec<Release>> {
    let folder = notes()?;
    let mut all = vec![];
    if !folder.exists() {
        return Ok(all);
    }
    for entry in fs::read_dir(&folder)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Some(new) = name.strip_suffix(".json").and_then(|n| n.parse().ok()) else {
            continue;
        };
        if new < programs {
            continue;
        }
        let release = read_note(&path, new)?;
        // The programs from before 0.3.0 left the loader alone, so their update to this version is offered once more.
        if release.is_new(programs, driver) || release.version == programs && other_loader(&release)
        {
            all.push(release);
        }
    }
    all.sort_unstable_by_key(|new| std::cmp::Reverse(new.version));
    Ok(all)
}

/// Windows' list of installed apps shows the version. apps/setup makes this entry, and a PC without it stays without.
pub fn tell_windows(version: Version) {
    let key = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WindowsOnBtrfsManager");
    let (name, text) = (wide("DisplayVersion"), wide(&version.to_string()));
    unsafe {
        let there = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if there == 0 {
            let size = size_of_val(&text[..]) as u32;
            RegSetKeyValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                text.as_ptr().cast(),
                size,
            );
        }
    }
}
