use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

pub const DEFAULT_VM: &str = "win11-btrfs";

/// Where the repository and its large files are.
pub struct Project {
    pub root: PathBuf,
    /// ISOs, VMs, builds and test runs. All worktrees share the one of the main checkout.
    pub lab: PathBuf,
}

/// A test is a folder in `tests` with a `test.toml`.
pub struct Test {
    pub name: String,
    pub dir: PathBuf,
    pub about: TestFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestFile {
    pub summary: String,
    pub layer: Layer,
    /// Arguments of `test.sh`. `{vm}` becomes the name of the VM.
    #[serde(default = "only_the_vm")]
    pub args: Vec<String>,
    /// How long a test of the new shape works. The user can give another number after `--`.
    /// Every test may be quiet for this much longer than others.
    pub seconds: Option<u64>,
    /// Why it goes after the others in a shared Windows.
    pub last: Option<String>,
    /// For a test without a script of its own.
    #[serde(default)]
    pub known: Vec<Known>,
    /// How many VMs it runs at the same time.
    #[serde(default = "one")]
    pub vms: usize,
    /// What the user has to add after `--`, for a test that can't run without it.
    pub needs: Option<String>,
}

/// A check that fails on btrfs on purpose.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Known {
    pub check: String,
    /// The last words of its error. The same check with another error is a new failure.
    pub says: String,
    /// The page in `docs` that says why.
    pub page: String,
}

/// How much a test needs, from the quickest to the longest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    /// No VM
    Quick,
    /// Windows works as it should, in one VM
    Features,
    /// Nothing is lost when things go wrong, in one VM per test
    Damage,
    /// What a person does over days: updates, going back in time
    Story,
    /// Benchmarks, with nothing else running
    Speed,
}

fn one() -> usize {
    1
}

fn only_the_vm() -> Vec<String> {
    vec!["{vm}".into()]
}

impl Test {
    /// The checks that fail on purpose, each with a page that exists.
    pub fn known(&self, root: &Path) -> Result<Vec<Known>> {
        for known in &self.about.known {
            let Known { check, says, page } = known;
            if says.trim().is_empty() || !page.starts_with("docs/") || !root.join(page).is_file() {
                bail!(
                    "{}: the known failure {check} needs words of its error and a page in docs",
                    self.name
                );
            }
        }
        Ok(self.about.known.clone())
    }

    /// Its own script, when it has one. The others only run their job in a VM.
    pub fn own_script(&self) -> Option<PathBuf> {
        Some(self.dir.join("test.sh")).filter(|script| script.is_file())
    }

    /// Whether it has the new shape, a `test.ps1` with `Change`, `Check` and `Clean`. Then it can share a Windows.
    pub fn can_share(&self) -> bool {
        self.dir.join("test.ps1").is_file()
    }

    /// Whether it needs a VM of the lab. Some others start a small Linux of their own.
    pub fn uses_vm(&self) -> bool {
        let takes_it = self.about.args.iter().any(|arg| arg.contains("{vm}"));
        self.about.layer != Layer::Quick && (self.own_script().is_none() || takes_it)
    }

    pub fn check_extra(&self, extra: &[String]) -> Result<()> {
        if let (Some(needs), true) = (&self.about.needs, extra.is_empty()) {
            bail!("this test needs {needs}: wob test {} -- {needs}", self.name);
        }
        if self.can_share() && extra.len() > 1 {
            bail!("{} takes one number after --, its seconds", self.name);
        }
        Ok(())
    }
}

impl Project {
    pub fn find() -> Result<Self> {
        let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
        if !root.join("tools/lab/env.sh").is_file() {
            bail!("this folder is not in the Windows on btrfs repository");
        }
        let lab = match env::var_os("LAB") {
            Some(lab) => PathBuf::from(lab),
            None => {
                let git_dir = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
                Path::new(&git_dir).with_file_name(".lab")
            }
        };
        Ok(Self { root, lab })
    }

    pub fn tests(&self) -> Result<Vec<Test>> {
        let mut tests = Vec::new();
        for entry in fs::read_dir(self.root.join("tests"))? {
            let dir = entry?.path();
            let file = dir.join("test.toml");
            if !file.is_file() {
                continue;
            }
            let about = toml::from_str(&fs::read_to_string(&file)?)
                .with_context(|| format!("can't read {}", file.display()))?;
            tests.push(Test {
                name: file_name(&dir),
                dir,
                about,
            });
        }
        tests.sort_by(|a: &Test, b| (a.about.layer, &a.name).cmp(&(b.about.layer, &b.name)));
        Ok(tests)
    }

    pub fn check_vm(&self, name: &str) -> Result<()> {
        if !self.vms()?.iter().any(|(vm, _)| vm == name) {
            bail!("there is no VM named {name}. `wob vm list` lists them");
        }
        Ok(())
    }

    /// Names of the finished VMs, with the Windows version in each.
    pub fn vms(&self) -> Result<Vec<(String, String)>> {
        let Ok(entries) = fs::read_dir(self.lab.join("vms")) else {
            return Ok(Vec::new());
        };
        let mut vms = Vec::new();
        for entry in entries {
            let dir = entry?.path();
            if let Ok(windows) = fs::read_to_string(dir.join("os.txt")) {
                vms.push((file_name(&dir), describe(&windows)));
            }
        }
        vms.sort();
        Ok(vms)
    }
}

/// Turns the lines of `os.txt` into "Microsoft Windows 11 Pro, build 26300".
fn describe(os: &str) -> String {
    let field = |name| {
        let line = os.lines().find_map(|line| line.trim().strip_prefix(name));
        line.unwrap_or("unknown").trim()
    };
    format!("{}, build {}", field("OsName:"), field("OsBuildNumber:"))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// In the folder where `wob` was started. `Project::root` can be a copy without Git.
pub fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .context("can't start git")?;
    if !output.status.success() {
        bail!("this folder is not in the Windows on btrfs repository");
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vm_is_described_in_one_line() {
        let os = "\nOsName: Microsoft Windows 11 Pro\nOsBuildNumber: 26300\n";
        assert_eq!(describe(os), "Microsoft Windows 11 Pro, build 26300");
    }

    #[test]
    fn every_job_without_a_script_can_fail() {
        for test in Project::find().unwrap().tests().unwrap() {
            if test.own_script().is_none() && !test.can_share() {
                let job = fs::read_to_string(test.dir.join("job/run.ps1")).unwrap();
                let fails = job.contains("FAIL") || job.contains("throw");
                assert!(fails, "{} passes whatever it finds", test.name);
            }
        }
    }

    #[test]
    fn every_known_failure_has_its_page() {
        let project = Project::find().unwrap();
        for test in project.tests().unwrap() {
            test.known(&project.root).unwrap();
        }
    }

    #[test]
    fn hard_cut_checks_three_cuts_at_once() {
        let tests = Project::find().unwrap().tests().unwrap();
        let test = tests.iter().find(|test| test.name == "hard-cut").unwrap();
        assert_eq!(test.about.vms, 3);
    }

    #[test]
    fn every_test_folder_is_described() {
        let project = Project::find().unwrap();
        let described: Vec<_> = project
            .tests()
            .unwrap()
            .into_iter()
            .map(|test| test.name)
            .collect();
        for entry in fs::read_dir(project.root.join("tests")).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                assert!(
                    described.contains(&file_name(&path)),
                    "{} has no test.toml",
                    path.display()
                );
            }
        }
    }
}
