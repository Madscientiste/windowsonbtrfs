//! Says in one sentence how a start went. It never names a cause that the logs don't show.

use jiff::{civil::DateTime, tz::TimeZone};

use crate::{
    boot_log::LoaderEnd,
    privacy::Private,
    report::began,
    starts::{Crash, End, Start},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    /// What the logs can't tell, or an advice that belongs to the sentence.
    pub note: Option<String>,
    /// False when the logs leave room for more than one explanation.
    pub sure: bool,
}

/// On btrfs, Windows can't save the code of a blue screen, so a crash leaves the same trace as a power loss.
const NOT_SURE: &str = "It can be a blue screen, a freeze, a power loss, or somebody who turned it off. The logs do not say which.";
const NOT_SURE_IN_LOADER: &str =
    "It can be a freeze, a power loss, or somebody who turned it off. The logs do not say which.";

/// `start` is how the sentence calls this start, such as "The last start".
pub fn about(start: &Start, name: &str, zone: &TimeZone, private: &Private) -> Answer {
    let windows = start.windows.as_ref();
    let when = windows
        .map(|w| moment(zone.to_datetime(w.last)))
        .or_else(|| began(start, zone).map(moment));
    let when = when.unwrap_or_else(|| "at an unknown time".into());
    let sure = |text: String| Answer {
        text,
        note: None,
        sure: true,
    };
    let unsure = |text: String, note: &str| Answer {
        text,
        note: Some(note.into()),
        sure: false,
    };
    match &start.end {
        End::Running => sure(format!("{name} went well, and Windows runs now.")),
        End::Clean => sure(format!("{name} went well, and Windows shut down {when}.")),
        End::Hibernated => sure(format!("{name} went well, and Windows hibernated {when}.")),
        End::Crashed(crash) => Answer {
            text: format!("Windows crashed {when}: {}.", crash_name(crash)),
            note: Some("The logs give this code, but not the driver that caused it.".into()),
            sure: true,
        },
        End::Cut {
            power_button: true, ..
        } => sure(format!(
            "Windows stopped without a shutdown {when}, and somebody held the power button."
        )),
        End::Cut {
            during_shutdown: true,
            ..
        } => unsure(
            format!("Windows began to shut down {when}, but it did not finish."),
            NOT_SURE,
        ),
        End::Cut { .. } => unsure(
            format!("Windows stopped without a shutdown {when}."),
            NOT_SURE,
        ),
        End::Open => unsure(
            format!("The log of Windows stops {when}, without a shutdown."),
            NOT_SURE,
        ),
        End::NoTrace => unsure(
            format!("Our boot loader started Windows {when}, but Windows wrote nothing about it."),
            "Windows stopped very early, or its last events were lost. The logs do not say which.",
        ),
        End::InSnapshot => sure(format!(
            "{name} opened a snapshot. Its events are in that snapshot, not here."
        )),
        End::InLoader(end) => in_loader(end, name, private),
        End::Unknown => unsure(
            format!("We don't know how {} ended.", lower(name)),
            "The logs do not say it.",
        ),
    }
}

/// The same in a few words, for a list.
pub fn in_short(start: &Start, zone: &TimeZone, private: &Private) -> String {
    let last = start
        .windows
        .as_ref()
        .map(|w| zone.to_datetime(w.last).strftime("at %H:%M").to_string());
    let at = last.unwrap_or_else(|| "early".into());
    match &start.end {
        End::Running => "Windows runs now".into(),
        End::Clean => format!("Windows shut down {at}"),
        End::Hibernated => format!("Windows hibernated {at}"),
        End::Crashed(crash) => format!("Windows crashed {at}: {}", crash_name(crash)),
        End::Cut { .. } | End::Open => format!("Windows stopped {at}, without a shutdown"),
        End::NoTrace => "Windows wrote nothing about it".into(),
        End::InSnapshot => "a snapshot was started".into(),
        End::InLoader(LoaderEnd::Menu) => "it ended in the boot menu".into(),
        End::InLoader(
            LoaderEnd::Busy(text) | LoaderEnd::Stopped(text) | LoaderEnd::During(text),
        ) => {
            format!("boot loader: {}", sentence(private, text))
        }
        End::InLoader(_) => "boot loader: an unknown step".into(),
        End::Unknown => "the logs do not say how it ended".into(),
    }
}

fn in_loader(end: &LoaderEnd, name: &str, private: &Private) -> Answer {
    let (text, note) = match end {
        LoaderEnd::Menu => (
            format!("{name} ended in the boot menu. That is no failure."),
            None,
        ),
        LoaderEnd::Stopped(why) => (
            format!("Our boot loader gave up: {}.", sentence(private, why)),
            None,
        ),
        LoaderEnd::Busy(with) => (
            format!(
                "{name} froze in the boot loader, which was busy with: {}.",
                sentence(private, with)
            ),
            None,
        ),
        LoaderEnd::During(step) => (
            format!(
                "{name} stopped in the boot loader, at the step: {}.",
                sentence(private, step)
            ),
            Some(NOT_SURE_IN_LOADER),
        ),
        _ => (
            format!("{name} stopped in the boot loader, but its log does not say where."),
            Some("Writing the log was too slow, or it was full."),
        ),
    };
    Answer {
        text,
        note: note.map(str::to_owned),
        sure: note.is_none(),
    }
}

fn sentence(private: &Private, text: &str) -> String {
    private.clean(text).trim_end_matches('.').to_owned()
}

fn lower(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_lowercase().chain(letters).collect())
        .unwrap_or_default()
}

/// "on 30 December at 18:12"
pub fn moment(time: DateTime) -> String {
    time.strftime("on %-d %B at %H:%M").to_string()
}

pub fn crash_name(crash: &Crash) -> String {
    let name = match crash.code {
        0x0A => "IRQL_NOT_LESS_OR_EQUAL",
        0x19 => "BAD_POOL_HEADER",
        0x1A => "MEMORY_MANAGEMENT",
        0x1E => "KMODE_EXCEPTION_NOT_HANDLED",
        0x24 => "NTFS_FILE_SYSTEM",
        0x3B => "SYSTEM_SERVICE_EXCEPTION",
        0x50 => "PAGE_FAULT_IN_NONPAGED_AREA",
        0x74 => "BAD_SYSTEM_CONFIG_INFO",
        0x7A => "KERNEL_DATA_INPAGE_ERROR",
        0x7B => "INACCESSIBLE_BOOT_DEVICE",
        0x7E => "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
        0x7F => "UNEXPECTED_KERNEL_MODE_TRAP",
        0x9F => "DRIVER_POWER_STATE_FAILURE",
        0xA5 => "ACPI_BIOS_ERROR",
        0xBE => "ATTEMPTED_WRITE_TO_READONLY_MEMORY",
        0xC2 => "BAD_POOL_CALLER",
        0xC4 => "DRIVER_VERIFIER_DETECTED_VIOLATION",
        0xC5 => "DRIVER_CORRUPTED_EXPOOL",
        0xD1 => "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
        0xED => "UNMOUNTABLE_BOOT_VOLUME",
        0xEF => "CRITICAL_PROCESS_DIED",
        0xF4 => "CRITICAL_OBJECT_TERMINATION",
        0xF7 => "DRIVER_OVERRAN_STACK_BUFFER",
        0xFC => "ATTEMPTED_EXECUTE_OF_NOEXECUTE_MEMORY",
        0x101 => "CLOCK_WATCHDOG_TIMEOUT",
        0x124 => "WHEA_UNCORRECTABLE_ERROR",
        0x133 => "DPC_WATCHDOG_VIOLATION",
        0x139 => "KERNEL_SECURITY_CHECK_FAILURE",
        0x154 => "UNEXPECTED_STORE_EXCEPTION",
        0x1CA => "SYNTHETIC_WATCHDOG_TIMEOUT",
        _ => return format!("0x{:X}", crash.code),
    };
    format!("0x{:X} ({name})", crash.code)
}
