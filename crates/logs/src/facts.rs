//! Picks the events that matter for a start, and says them in plain words. An event that is not here is never shown.

use jiff::Timestamp;
use serde::Serialize;

use crate::{event::Event, privacy::Private};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Btrfs,
    Disk,
    Hardware,
    Driver,
    Service,
    Update,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fact {
    #[serde(skip)]
    pub at: Timestamp,
    /// The same moment on the clock of the reader, once a report knows the time zone.
    pub time: Option<String>,
    pub kind: Kind,
    pub text: String,
    /// How many times it happened in this start.
    pub times: usize,
    /// The last good start had it too, so it is probably not the reason.
    pub usual: bool,
}

const SERVICES: &str = "Service Control Manager";

/// What went wrong while Windows ran.
pub fn problems(events: &[Event], private: &Private) -> Vec<Fact> {
    collect(events, |event| problem(event, private))
}

/// What was installed: updates, drivers and services.
pub fn changes<'a>(events: impl IntoIterator<Item = &'a Event>, private: &Private) -> Vec<Fact> {
    collect(events, |event| change(event, private))
}

fn collect<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    pick: impl Fn(&Event) -> Option<(Kind, String)>,
) -> Vec<Fact> {
    let mut facts: Vec<Fact> = Vec::new();
    for event in events {
        let Some((kind, text)) = pick(event) else {
            continue;
        };
        match facts.iter_mut().find(|f| f.text == text) {
            Some(same) => same.times += 1,
            None => facts.push(Fact {
                at: event.time,
                time: None,
                kind,
                text,
                times: 1,
                usual: false,
            }),
        }
    }
    facts
}

fn problem(event: &Event, private: &Private) -> Option<(Kind, String)> {
    let value = |name: &str| private.clean(event.get(name).unwrap_or("(unknown)"));
    let fact = match event.source.as_str() {
        // This one comes at each start: Windows can't save its memory on btrfs after a crash.
        "btrfs" if event.id == 46 => return None,
        "btrfs" if event.id == 1000 => (
            Kind::Btrfs,
            "Our driver could not undo a file transaction. Its undo folder stays on the disk."
                .into(),
        ),
        "btrfs" => (
            Kind::Btrfs,
            format!(
                "Our btrfs driver reported event {}{}",
                event.id,
                status(event)
            ),
        ),
        "disk"
        | "storahci"
        | "stornvme"
        | "partmgr"
        | "volmgr"
        | "Ntfs"
        | "Microsoft-Windows-Ntfs" => (Kind::Disk, disk(event)?),
        "Microsoft-Windows-WHEA-Logger" => {
            let fatal = matches!(event.id, 1 | 18 | 20);
            let end = if fatal {
                "that it could not correct"
            } else {
                "and corrected it"
            };
            (
                Kind::Hardware,
                format!("The hardware reported an error {end} (event {})", event.id),
            )
        }
        "Microsoft-Windows-Kernel-PnP" if event.id == 219 => {
            let driver = value("FailureName");
            let driver = driver.rsplit('\\').next().unwrap_or_default();
            (Kind::Driver, format!("The driver {driver} did not load"))
        }
        "Microsoft-Windows-WindowsUpdateClient" if event.id == 20 => (
            Kind::Update,
            format!(
                "An update failed ({}): {}",
                value("errorCode"),
                value("updateTitle")
            ),
        ),
        SERVICES => service(event, &value)?,
        _ => return None,
    };
    Some(fact)
}

fn service(event: &Event, value: &dyn Fn(&str) -> String) -> Option<(Kind, String)> {
    let name = value("param1");
    let text = match event.id {
        7000 => format!("{name} did not start: {}", error(&value("param2"))),
        7001 => format!("{name} did not start, because {} did not", value("param2")),
        7009 => format!("{} took too long to start", value("param2")),
        7011 => format!("{} took too long to answer", value("param2")),
        7022 => format!("{name} hung while it started"),
        7023 | 7024 => format!("{name} stopped: {}", error(&value("param2"))),
        7026 => {
            return Some((
                Kind::Driver,
                format!("These drivers did not load at the start: {name}"),
            ));
        }
        7031 | 7034 => format!("{name} stopped by surprise"),
        _ => return None,
    };
    Some((Kind::Service, text))
}

fn disk(event: &Event) -> Option<String> {
    let device = ["1", "2", "DeviceName"]
        .iter()
        .find_map(|name| disk_number(event.get(name)?));
    let disk = device.map_or_else(|| "A disk".to_owned(), |number| format!("Disk {number}"));
    Some(match (event.source.as_str(), event.id) {
        ("disk", 7) => format!("{disk} has a bad block"),
        ("disk", 11) | ("storahci" | "stornvme", 11) => {
            format!("{disk} had an error in its controller")
        }
        ("disk", 51) => format!("{disk} had an error while Windows moved memory to it"),
        ("disk", 52) => format!("{disk} says that it will fail soon. Save your files now."),
        ("disk", 153) => format!("{disk} did not answer in time, and Windows tried again"),
        ("disk", 154) => format!("{disk} failed to read or write because of its hardware"),
        ("disk", 157) => format!("{disk} was taken away while Windows used it"),
        ("storahci" | "stornvme", 129) => format!("{disk} did not answer, and Windows reset it"),
        ("volmgr", 161) => "Windows could not save its memory after a crash".into(),
        ("Ntfs" | "Microsoft-Windows-Ntfs", 55 | 137 | 140) => {
            format!("An NTFS drive has a problem (event {})", event.id)
        }
        _ => return None,
    })
}

/// From "\Device\Harddisk1\DR1".
fn disk_number(device: &str) -> Option<u32> {
    let digits = device.strip_prefix("\\Device\\Harddisk")?;
    digits.split('\\').next()?.parse().ok()
}

/// The error of a driver is a number inside the raw bytes of its event.
fn status(event: &Event) -> String {
    let bytes = event
        .get("Binary")
        .and_then(|hex| hex.get(40..48))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok());
    match bytes.map(u32::swap_bytes) {
        Some(status) if status != 0 => format!(", with the error 0x{status:08X}"),
        _ => String::new(),
    }
}

/// Windows writes an error as "%%" and its number.
fn error(text: &str) -> String {
    let number = text.trim_start_matches('%');
    let words = match number {
        "2" | "3" => "its file is missing",
        "5" => "Windows refused it",
        "577" => "its file has no good signature",
        "1053" => "it did not answer in time",
        "1058" => "it is turned off",
        "1068" => "another service that it needs did not start",
        "1275" => "Windows blocked its driver",
        _ => return format!("error {number}"),
    };
    format!("{words} (error {number})")
}

fn change(event: &Event, private: &Private) -> Option<(Kind, String)> {
    let value = |name: &str| private.clean(event.get(name).unwrap_or("(unknown)"));
    Some(match (event.source.as_str(), event.id) {
        ("Microsoft-Windows-WindowsUpdateClient", 19) => {
            (Kind::Update, format!("Update: {}", value("updateTitle")))
        }
        ("Microsoft-Windows-Servicing", 2) => {
            let (package, state) = (value("PackageIdentifier"), value("IntendedPackageState"));
            (
                Kind::Update,
                format!(
                    "Package of Windows: {package}, now {}",
                    state.to_lowercase()
                ),
            )
        }
        ("Microsoft-Windows-UserPnp", 20001) => {
            // A version can look like a network address, so it is only kept when it is nothing else.
            let version = event.get("DriverVersion").unwrap_or_default();
            let version = if version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                version
            } else {
                ""
            };
            (
                Kind::Driver,
                format!("Driver: {} {version}", value("DriverName"))
                    .trim_end()
                    .to_owned(),
            )
        }
        (SERVICES, 7045) => {
            let driver = event
                .get("ServiceType")
                .is_some_and(|kind| kind.contains("driver"));
            let (kind, what) = if driver {
                (Kind::Driver, "Driver")
            } else {
                (Kind::Service, "Service")
            };
            (kind, format!("{what}: {}", value("ServiceName")))
        }
        _ => return None,
    })
}
