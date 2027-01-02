//! What a release is, and which one counts. Pure code, tested on Linux. All of it comes from the internet, so nothing in
//! it is used before the signature is right.

use std::{fmt, str::FromStr};

use anyhow::{Context, Result, anyhow, bail, ensure};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize, Serializer};
use sha2::{Digest, Sha256};

/// The signed text, and the signature beside it.
pub const NOTE: &str = "update.json";
pub const SIGNATURE: &str = "update.json.minisig";

const PRODUCT: &str = "Windows on btrfs";
pub const DRIVER: &str = "btrfs.sys";
/// The boot loader, and the part of it that reads btrfs.
pub const LOADER: [&str; 2] = ["btrfs.efi", "loader.efi"];
/// This program is the last one.
pub const PROGRAMS: [&str; 4] = [
    "wob-manager.exe",
    "wob-setup.exe",
    "wob-snapshot.exe",
    "wob-update.exe",
];
/// The updaters up to version 0.5.0 don't know these, and leave them out.
pub const LATER_PROGRAMS: [&str; 2] = ["wob-logs.exe", "wob-resize.exe"];
const BIGGEST: u64 = 100_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl FromStr for Version {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let mut parts = text.split('.').map(str::parse);
        let mut next = || parts.next()?.ok();
        let version = Self([next(), next(), next()].map(|n| n.unwrap_or(u32::MAX)));
        // Written back, it has to be the same. This finds "1.2", "1.2.3.4" and "1.02.3".
        ensure!(version.to_string() == text, "{text:?} is no version");
        Ok(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

#[derive(Deserialize)]
struct Page {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// The versions on GitHub's list that hold an update, from this one on. The newest is first.
pub fn list(list: &[u8], from: Version) -> Result<Vec<Version>> {
    let pages: Vec<Page> =
        serde_json::from_slice(list).context("GitHub sent something else than a list")?;
    let mut found: Vec<Version> = pages
        .iter()
        .filter(|page| {
            !page.draft
                && [NOTE, SIGNATURE]
                    .iter()
                    .all(|n| page.assets.iter().any(|a| a.name == *n))
        })
        .filter_map(|page| page.tag_name.strip_prefix('v')?.parse().ok())
        .filter(|version| *version >= from)
        .collect();
    found.sort_unstable_by_key(|v| std::cmp::Reverse(*v));
    found.dedup();
    Ok(found)
}

#[derive(Debug, Deserialize)]
struct Note {
    product: String,
    version: String,
    changes: Vec<String>,
    files: Vec<File>,
    #[serde(default)]
    driver_needs: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

pub fn sum(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Windows runs a driver of this signer already, so it takes another one of theirs. Someone else's only starts in test mode,
/// and Secure Boot turns that off. What Windows does not say counts as a no.
pub fn accepted(
    same_signer: bool,
    secure_boot: Option<bool>,
    test_mode: Option<bool>,
) -> Result<()> {
    let why = match (secure_boot, test_mode) {
        _ if same_signer => return Ok(()),
        (Some(false), Some(true)) => return Ok(()),
        (Some(true), _) => "Secure Boot is on",
        (Some(false), Some(false)) => "test mode is off",
        _ => "Windows does not say which drivers it accepts",
    };
    bail!(
        "the new driver has another signature than the one that runs now, and {why}. So Windows may not start with it, and nothing is installed"
    )
}

impl File {
    pub fn check(&self, data: &[u8]) -> Result<()> {
        ensure!(
            data.len() as u64 == self.size && sum(data) == self.sha256,
            "{} is not the file of the release",
            self.name
        );
        Ok(())
    }
}

/// A release with a right signature.
#[derive(Debug, Serialize)]
pub struct Release {
    pub version: Version,
    /// What changed, one plain sentence each.
    pub changes: Vec<String>,
    /// Of all files together.
    pub size: u64,
    #[serde(skip)]
    pub files: Vec<File>,
    /// What the boot loader has to be able to do for this driver, one bit each.
    #[serde(skip)]
    pub driver_needs: u32,
}

impl Release {
    /// `asked`: GitHub's page has a number too. An old note on a new page must not count.
    pub fn read(note: &[u8], signature: &str, key: &str, asked: Version) -> Result<Self> {
        let wrong = |_| anyhow!("the signature of version {asked} is wrong");
        let key = PublicKey::from_base64(key).map_err(|_| anyhow!("our own key can't be read"))?;
        let signature = Signature::decode(signature).map_err(wrong)?;
        key.verify(note, &signature, false).map_err(wrong)?;

        Self::parse(note, asked)
    }

    fn parse(note: &[u8], asked: Version) -> Result<Self> {
        let note: Note = serde_json::from_slice(note).context("read the note of the release")?;
        ensure!(
            note.product == PRODUCT,
            "this is a release of {:?}",
            note.product
        );
        let version: Version = note.version.parse()?;
        ensure!(
            version == asked,
            "the page of version {asked} holds version {version}"
        );
        // A later release may hold more. This program only takes these, so no name can lead to another folder.
        let ours: Vec<&str> = [DRIVER].into_iter().chain(PROGRAMS).collect();
        // The older releases don't have these.
        let optional = |f: &&File| {
            let name = f.name.as_str();
            LOADER.contains(&name) || LATER_PROGRAMS.contains(&name)
        };
        let mut files = note.files;
        files.retain(|f| optional(&f) || ours.contains(&f.name.as_str()));
        files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        ensure!(
            files
                .iter()
                .filter(|f| !optional(f))
                .map(|f| f.name.as_str())
                .eq(ours),
            "version {version} misses a file"
        );
        ensure!(
            files.iter().all(|f| f.size <= BIGGEST),
            "version {version} is too big"
        );
        Ok(Self {
            version,
            changes: note.changes,
            size: files.iter().map(|f| f.size).sum(),
            files,
            driver_needs: note.driver_needs,
        })
    }

    /// One line for each file of the boot loader. Version 0.2.0 has none of them.
    pub fn loader_sums(&self) -> String {
        let ours = |f: &&File| LOADER.contains(&f.name.as_str());
        let line = |f: &File| format!("{}  {}\n", f.sha256, f.name);
        self.files.iter().filter(ours).map(line).collect()
    }

    /// A PC with these programs and the driver with this checksum has something to gain. Someone who just put a new WoB
    /// Manager on an older Windows has the programs of this release already, and still the old driver.
    pub fn is_new(&self, programs: Version, driver: Option<&str>) -> bool {
        let other = |f: &File| f.name == DRIVER && driver.is_some_and(|sum| sum != f.sha256);
        self.version > programs || self.version == programs && self.files.iter().any(other)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
