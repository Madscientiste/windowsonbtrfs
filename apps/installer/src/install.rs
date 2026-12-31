use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

use anyhow::{Context, Result, bail, ensure};

use wob_disk::rights::{Descriptor, ONLY_ADMINISTRATORS_WRITE, make_folder};

use crate::{
    Install,
    event::{Event, Reporter},
    firmware::BootPartition,
    plan::{Role, Target},
    progress::percent,
    windows,
};

/// The letters of the new partitions while we install.
const BOOT: &str = "S:";
const WINDOWS: &str = "W:";
const LOG: &str = r"X:\wob-install.log";
const NAME: &str = "Windows on btrfs";
/// The folder of WoB Manager on the new C:. Its setup.ps1 has this path too.
const PROGRAMS: &str = r"Program Files\Windows on btrfs";
/// Where a registry file of the new Windows is while we change it.
const HIVE: &str = r"HKLM\WOB";
/// The number that Linux gives to the first account it makes.
const FIRST_LINUX_USER: u32 = 1000;
/// Our loader on the new boot partition. Not in the place of Microsoft's, which Windows replaces when it updates it.
const LOADER: &str = r"\EFI\WindowsOnBtrfs\loader.efi";

const STEPS: usize = 7;

struct Job<'a> {
    reporter: &'a Reporter,
    step: usize,
    /// The folder of our own files on the stick.
    files: PathBuf,
    /// The `wob` folder that we may write to. It is another one when an ISO started us.
    saves: PathBuf,
    log: fs::File,
    /// The disk that got new partitions, and their unique numbers.
    added: Option<(u32, Vec<[u8; 16]>)>,
}

pub fn run(options: &Install, reporter: &Reporter) -> Result<()> {
    let clock = Instant::now();
    let stick = windows::stick()?;
    let writable = windows::writable()?;
    let mut job = Job {
        reporter,
        step: 0,
        files: stick.join("wob"),
        saves: writable.join("wob"),
        log: fs::File::create(LOG).context(LOG)?,
        added: None,
    };
    let result = job.run(options, &stick);
    if let Err(error) = &result {
        writeln!(job.log, "error: {error:#}").ok();
        if let Err(error) = job.undo() {
            writeln!(job.log, "error: the new partitions are still there: {error:#}").ok();
        }
    }
    // The log is the only trace of what went wrong, and X: is gone after a restart.
    for folder in [writable.as_path(), Path::new(&format!(r"{BOOT}\"))] {
        fs::copy(LOG, folder.join("wob-install.log")).ok();
    }
    let missing = result?;
    reporter.say(&Event::Done {
        seconds: clock.elapsed().as_secs(),
        missing,
    });
    Ok(())
}

impl Job<'_> {
    /// A file or folder that a person may bring. Nobody can add one to an ISO, so a Ventoy stick's `wob` goes first.
    fn file(&self, name: &str) -> PathBuf {
        let own = self.saves.join(name);
        if own.exists() { own } else { self.files.join(name) }
    }

    /// Gives back what the new Windows misses, for the person.
    fn run(&mut self, options: &Install, stick: &Path) -> Result<Option<&'static str>> {
        // Look for every file first. A missing one must not leave a half-made disk.
        let image = ["install.wim", "install.esd", "install.swm"]
            .map(|name| stick.join("sources").join(name))
            .into_iter()
            .find(|path| path.is_file())
            .context("the stick has no Windows install file")?;
        // Both parts of the loader come from one folder, so a signed one never gets an unsigned one beside it.
        let loader = self.file("loader");
        for file in [
            self.files.join(r"driver\btrfs.sys"),
            self.files.join(r"system32\ubtrfs.dll"),
            self.files.join(r"programs\setup.ps1"),
            self.files.join(r"programs\wob-manager.exe"),
            self.files.join(r"programs\wob-snapshot.exe"),
            loader.join("quibble.efi"),
            loader.join("btrfs.efi"),
        ] {
            ensure!(file.is_file(), "the stick misses {}", file.display());
        }
        for name in ["loader", "policy", "unattend.xml", "extra"] {
            let path = self.file(name);
            if path.exists() {
                writeln!(self.log, "using {}", path.display())?;
            }
        }

        self.step("partitions");
        let disks = windows::disks()?;
        for disk in &disks {
            writeln!(self.log, "{disk:?}")?;
        }
        let disk = disks
            .into_iter()
            .find(|disk| disk.number == options.disk)
            .with_context(|| format!("there is no disk {}", options.disk))?;
        let target = match options.free_space {
            Some(start) => Target::FreeSpace(start),
            None => Target::WholeDisk,
        };
        let plan = disk.plan(target, options.size)?;
        writeln!(self.log, "{plan:?}")?;
        if disk.gpt {
            let copy = wob_disk::windows::save_table(disk.number, &self.saves)?;
            writeln!(self.log, "the old partition table is in {}", copy.display())?;
        } else {
            writeln!(self.log, "no copy of the old partition table: the disk has no GPT")?;
        }
        let made = windows::write_partitions(&disk, &plan)?;
        self.added = Some((disk.number, made.iter().map(|p| p.id).collect()));
        let of = |role| {
            made.iter()
                .find(|p| p.role == role)
                .context("a partition is missing")
        };
        let (boot, main) = (of(Role::Boot)?, of(Role::Windows)?);

        self.step("format");
        windows::give_letter(disk.number, boot.number, BOOT)?;
        self.run_tool("format.com", &[BOOT, "/fs:fat32", "/q", "/y", "/v:WOBBOOT"])?;
        windows::give_letter(disk.number, main.number, WINDOWS)?;
        windows::copy(
            self.files.join(r"system32\ubtrfs.dll"),
            r"X:\Windows\System32\ubtrfs.dll",
        )?;
        let format = self.files.join(r"system32\mkbtrfs.exe");
        self.run_tool(&format.to_string_lossy(), &[WINDOWS, "Windows"])?;
        // The driver reads its settings when it first sees a disk, so it starts after the format.
        let id = windows::btrfs_id(disk.number, main)?;
        windows::start_driver(&self.files.join(r"driver\btrfs.sys"), &id)?;
        windows::mount_btrfs(&id, WINDOWS)?;
        writeln!(self.log, "btrfs {id}")?;

        self.step("windows files");
        let mut args = vec![
            "/English".into(),
            "/Apply-Image".into(),
            format!("/ImageFile:{}", image.display()),
            format!("/Index:{}", options.image),
            format!(r"/ApplyDir:{WINDOWS}\"),
        ];
        if image.extension().is_some_and(|kind| kind == "swm") {
            args.push(format!(
                "/SWMFile:{}",
                image.with_file_name("install*.swm").display()
            ));
        }
        self.run_tool("dism.exe", &args)?;

        self.step("driver");
        let system32 = format!(r"{WINDOWS}\Windows\System32");
        windows::copy(
            self.files.join(r"driver\btrfs.sys"),
            format!(r"{system32}\drivers\btrfs.sys"),
        )?;
        copy_folder(&self.files.join("system32"), Path::new(&system32))?;
        self.add_service(&system32, &id)?;
        self.prepare_first_sign_in(&system32)?;

        self.step("boot loader");
        // Without /nofirmwaresync, it would change the boot entry of a Windows that is already there.
        self.run_tool(
            "bcdboot.exe",
            &[
                &format!(r"{WINDOWS}\Windows"),
                "/s",
                BOOT,
                "/f",
                "UEFI",
                "/nofirmwaresync",
            ],
        )?;
        self.set_boot_options()?;
        self.put_loader(&id)?;

        self.step("settings");
        let missing = self.add_programs().err().map(|error| {
            writeln!(self.log, "WoB Manager is missing: {error:#}").ok();
            // Half of it would look as if it works.
            fs::remove_dir_all(format!(r"{WINDOWS}\{PROGRAMS}")).ok();
            "Windows works, but WoB Manager is missing: a file could not be copied. The file wob-install.log on the stick says why."
        });
        let answers = self.file("unattend.xml");
        if answers.is_file() {
            let panther = format!(r"{WINDOWS}\Windows\Panther");
            fs::create_dir_all(&panther)?;
            windows::copy(answers, format!(r"{panther}\unattend.xml"))?;
        }
        let extra = self.file("extra");
        if extra.is_dir() {
            copy_folder(&extra, Path::new(&format!(r"{WINDOWS}\")))?;
        }

        self.step("boot entry");
        windows::flush(WINDOWS)?;
        windows::flush(BOOT)?;
        let next_start = windows::add_boot_entry(
            NAME,
            &BootPartition {
                number: boot.number,
                start: boot.start,
                size: boot.size,
                sector: boot.sector,
                id: boot.id,
            },
            LOADER,
        )?;
        if let Err(error) = next_start {
            writeln!(self.log, "the next start does not go to the new Windows by itself: {error:#}")?;
        }
        Ok(missing)
    }

    /// Gives the free space back, so that the user can try again.
    fn undo(&mut self) -> Result<()> {
        let Some((disk, ids)) = self.added.take() else {
            return Ok(());
        };
        for letter in [WINDOWS, BOOT] {
            windows::dismount(letter).ok();
        }
        windows::remove_partitions(disk, &ids)?;
        writeln!(self.log, "removed the new partitions")?;
        Ok(())
    }

    fn step(&mut self, name: &str) {
        self.step += 1;
        writeln!(self.log, "== {name}").ok();
        self.reporter.say(&Event::Step {
            name,
            number: self.step,
            of: STEPS,
        });
    }

    /// Runs a Windows tool. Its text goes to the log, and its percentages to the screen.
    fn run_tool(&mut self, tool: &str, args: &[impl AsRef<std::ffi::OsStr>]) -> Result<()> {
        let mut child = Command::new(tool)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("could not start {tool}"))?;
        let mut output = child.stdout.take().context("no output")?;
        let (mut buffer, mut line, mut last) = ([0; 4096], String::new(), None);
        loop {
            let count = output.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            for &byte in &buffer[..count] {
                // Progress lines end with a carriage return only.
                if byte != b'\r' && byte != b'\n' {
                    line.push(byte as char);
                    continue;
                }
                match percent(&line) {
                    Some(percent) if last != Some(percent) => {
                        last = Some(percent);
                        self.reporter.say(&Event::Progress { percent });
                    }
                    Some(_) => {}
                    None if line.trim().is_empty() => {}
                    None => writeln!(self.log, "{line}")?,
                }
                line.clear();
            }
        }
        let status = child.wait()?;
        if !status.success() {
            bail!("{tool} failed ({status}): see {LOG}");
        }
        Ok(())
    }

    /// Adds our driver to the new Windows, which is not running yet.
    fn add_service(&mut self, system32: &str, btrfs: &str) -> Result<()> {
        let key = format!(r"{HIVE}\ControlSet001\Services\btrfs");
        let ours = format!(r"{key}\{btrfs}");
        let pnp = format!(r"{HIVE}\ControlSet001\Control\Pnp");
        let power = format!(r"{HIVE}\ControlSet001\Control\Session Manager\Power");
        let crash = format!(r"{HIVE}\ControlSet001\Control\CrashControl");
        self.set_values(&format!(r"{system32}\config\SYSTEM"), &[
            (&key, "Type", "REG_DWORD", "1"),
            // Microsoft's loader only loads the drivers with start type 0.
            (&key, "Start", "REG_DWORD", "0"),
            (&key, "ErrorControl", "REG_DWORD", "1"),
            (
                &key,
                "ImagePath",
                "REG_EXPAND_SZ",
                r"system32\drivers\btrfs.sys",
            ),
            (&key, "Group", "REG_SZ", "Boot File System"),
            (&key, "DisplayName", "REG_SZ", "btrfs"),
            // Windows decides from this name which filters a disk gets. system/driver/store-apps.md says why it is this one.
            (&key, "ObjectName", "REG_SZ", r"\FileSystem\CsvFs"),
            (&ours, "Readonly", "REG_DWORD", "0"),
            // Windows looks for its disk once, and stops when it comes late. This lets it retry for 30 seconds.
            (&pnp, "PollBootPartitionTimeout", "REG_DWORD", "30000"),
            // Fast Startup makes each shutdown a hibernation, and Linux could change the disk under it.
            (&power, "HiberbootEnabled", "REG_DWORD", "0"),
            // Small crash dumps of a few MB. Windows' own choice can take over 1 GB for each blue screen.
            (&crash, "CrashDumpEnabled", "REG_DWORD", "3"),
        ])
    }

    /// WoB Manager, and the folders for the snapshots. They come before anybody has an account and could make them.
    fn add_programs(&self) -> Result<()> {
        let rights = Descriptor::new(ONLY_ADMINISTRATORS_WRITE)?;
        for name in ["Snapshots", r"Snapshots\Daily"] {
            make_folder(Path::new(&format!(r"{WINDOWS}\{name}")), &rights)
                .with_context(|| format!("make the folder {name}"))?;
        }
        copy_folder(
            &self.files.join("programs"),
            Path::new(&format!(r"{WINDOWS}\{PROGRAMS}")),
        )
    }

    /// The first person who signs in gets the files of Linux's first user, and Linux gets theirs. Their account does
    /// not exist yet, so Windows does this at that first sign-in. Only a running Windows can make a scheduled task, so
    /// the setup of WoB Manager runs then too.
    fn prepare_first_sign_in(&mut self, system32: &str) -> Result<()> {
        let key = format!(r"{HIVE}\Microsoft\Windows\CurrentVersion\RunOnce");
        let command = format!(
            "powershell.exe -NoProfile -WindowStyle Hidden -Command Set-ItemProperty \
             HKLM:\\SYSTEM\\CurrentControlSet\\Services\\btrfs\\Mappings \
             ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value) {FIRST_LINUX_USER} -Type DWord"
        );
        let setup = format!(
            "powershell.exe -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"C:\\{PROGRAMS}\\setup.ps1\""
        );
        self.set_values(
            &format!(r"{system32}\config\SOFTWARE"),
            &[
                (&key, "WindowsOnBtrfsAccount", "REG_SZ", &command),
                (&key, "WindowsOnBtrfsManager", "REG_SZ", &setup),
            ],
        )
    }

    /// Sets values in a registry file of the new Windows. Their keys start with HIVE.
    fn set_values(&mut self, file: &str, values: &[(&String, &str, &str, &str)]) -> Result<()> {
        self.run_tool("reg.exe", &["load", HIVE, file])?;
        let result = values.iter().try_for_each(|(key, name, kind, value)| {
            self.run_tool(
                "reg.exe",
                &["add", key, "/v", name, "/t", kind, "/d", value, "/f"],
            )
        });
        self.run_tool("reg.exe", &["unload", HIVE])?;
        result
    }

    /// Lets Microsoft's loader accept our driver, and keeps it from starting a repair that knows no btrfs.
    fn set_boot_options(&mut self) -> Result<()> {
        let store = format!(r"{BOOT}\EFI\Microsoft\Boot\BCD");
        for (entry, name, value) in [
            // Windows keeps its own entry in the firmware's list, and puts it first. This makes it start our loader.
            ("{bootmgr}", "path", LOADER),
            // The driver has a test signature. With Secure Boot on, the policy below replaces this.
            ("{default}", "testsigning", "on"),
            ("{default}", "recoveryenabled", "no"),
            ("{default}", "bootstatuspolicy", "IgnoreAllFailures"),
        ] {
            self.run_tool(
                "bcdedit.exe",
                &["/store", &store, "/set", entry, name, value],
            )?;
        }
        // Windows decides at its very first start whether it accepts such a policy, so it has to be there by then.
        let policy = self.file("policy");
        if policy.is_dir() {
            copy_folder(
                &policy,
                Path::new(&format!(r"{BOOT}\EFI\Microsoft\Boot\CiPolicies\Active")),
            )?;
        }
        Ok(())
    }

    /// Puts our loader in its own folder, and where the firmware looks when its list is lost. Microsoft's file stays
    /// in its place: Windows replaces it when it updates its boot manager.
    fn put_loader(&self, btrfs: &str) -> Result<()> {
        let efi = PathBuf::from(format!(r"{BOOT}\EFI"));
        let settings = format!(
            "[FREELOADER]\r\nDefaultOS=Windows\r\nTimeOut=3\r\n\r\n[Operating Systems]\r\nWindows=\"{NAME}\"\r\n\
             Backup=\"{NAME} (backup start)\"\r\n\r\n\
             [Windows]\r\nSystemPath=btrfs({btrfs})\\Windows\r\nOptions=/TESTSIGNING /MSLOADER\r\n\r\n\
             [Backup]\r\nSystemPath=btrfs({btrfs})\\Windows\r\nOptions=/TESTSIGNING\r\n"
        );
        for (folder, name) in [
            (efi.join("Boot"), "bootx64.efi"),
            (efi.join("WindowsOnBtrfs"), "loader.efi"),
        ] {
            fs::create_dir_all(folder.join("drivers"))?;
            windows::copy(self.file("loader").join("quibble.efi"), folder.join(name))?;
            windows::copy(
                self.file("loader").join("btrfs.efi"),
                folder.join(r"drivers\btrfs.efi"),
            )?;
            fs::write(folder.join("freeldr.ini"), &settings)?;
        }
        // A person's own stick may lack it. Then there is no log, because the loader never makes the file.
        let log = self.files.join(r"loader\boot.log");
        if log.is_file() {
            windows::copy(log, efi.join(r"WindowsOnBtrfs\boot.log"))?;
        }
        Ok(())
    }
}

fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            windows::copy(entry.path(), &target).with_context(|| target.display().to_string())?;
        }
    }
    Ok(())
}
