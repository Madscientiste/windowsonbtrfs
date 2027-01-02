use serde::Serialize;

use crate::release::{Release, Version};

/// What the program says, as one JSON object. WoB Manager reads these names.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Updates(Updates),
    /// What it does now: "download", "snapshot" or "install".
    Step {
        name: &'static str,
    },
    /// The next start of Windows takes the new version.
    Installed {
        version: Version,
    },
    /// How many Store apps Windows marked as damaged.
    StoreApps {
        damaged: usize,
    },
    Error {
        message: String,
    },
}

#[derive(Serialize)]
pub struct Updates {
    /// This build knows who may make a release.
    pub ready: bool,
    /// It looks once a day by itself.
    pub on: bool,
    /// The version of these programs. The build of a developer has none, and gets no updates.
    pub version: Option<Version>,
    /// When it last looked, in seconds since 1970.
    pub checked: Option<u64>,
    /// When GitHub last gave a good answer. Older than `checked`: the last look failed. The versions before this one
    /// did not write it.
    pub answered: Option<u64>,
    pub new: Vec<Release>,
    /// The file of the driver that runs now. None when Windows does not say.
    pub driver: Option<String>,
    /// Secure Boot is on, and the key of this PC has to be imported before an update.
    pub needs_key: bool,
    /// An update is ready, and waits for a restart.
    pub restart: bool,
    /// Whether Windows can start its hypervisor with Secure Boot on: "off", "restart" when a change waits for one, "on", or
    /// "no" when this PC can't do it.
    pub hypervisor: &'static str,
    /// Why it can't.
    pub hypervisor_why: Option<String>,
    /// Smart App Control is on or in its trial. Turning the hypervisor on turns it off.
    pub smart_app_control: bool,
    /// The btrfs drives that Windows and Linux could both write.
    pub drives: Vec<Drive>,
}

#[derive(Serialize)]
pub struct Drive {
    pub uuid: String,
    pub label: String,
    pub letter: char,
    /// Linux protects the drive when it hibernates.
    pub linux: bool,
    /// Windows may write to it.
    pub on: bool,
}
