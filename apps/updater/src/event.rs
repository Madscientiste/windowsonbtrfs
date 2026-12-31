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
    pub new: Vec<Release>,
    /// The file of the driver that runs now. None when Windows does not say.
    pub driver: Option<String>,
    /// Secure Boot is on, and the key of this PC has to be imported before an update.
    pub needs_key: bool,
    /// An update is ready, and waits for a restart.
    pub restart: bool,
}
