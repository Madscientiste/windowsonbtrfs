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
const NO_DRIVER: &str = "The logs give this code, but not the driver that caused it.";
const SHARED: &str = "The logs give this code, but not the driver that caused it. The start after it wrote nothing, so the crash can be from that one too.";
const NOT_SURE_IN_LOADER: &str =
    "It can be a freeze, a power loss, or somebody who turned it off. The logs do not say which.";

/// `start` is how the sentence calls this start, such as "The last start".
pub fn about(start: &Start, name: &str, zone: &TimeZone, private: &Private) -> Answer {
    let windows = start.windows.as_ref();
    let last = windows.map(|w| zone.to_datetime(w.last));
    let last = last.or_else(|| began(start, zone));
    let when = last.map_or_else(|| "at an unknown time".into(), moment);
    // After its last event, Windows can run on for hours without a word.
    let after = last.map_or_else(
        || "at an unknown time".into(),
        |t| t.strftime("some time after %H:%M on %-d %B").to_string(),
    );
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
            text: format!("Windows crashed {after}: {}.", crash_name(crash)),
            note: Some(if crash.shared { SHARED } else { NO_DRIVER }.into()),
            sure: !crash.shared,
        },
        End::Cut {
            power_button: true, ..
        } => sure(format!(
            "Windows stopped without a shutdown {after}, and somebody pressed the power button."
        )),
        End::Cut {
            during_shutdown: true,
            ..
        } => unsure(
            format!("Windows began to shut down {when}, but it did not finish."),
            NOT_SURE,
        ),
        End::Cut { .. } => unsure(
            format!("Windows stopped without a shutdown {after}."),
            NOT_SURE,
        ),
        End::Open => unsure(
            format!("The log of Windows stops {when}, without a shutdown."),
            NOT_SURE,
        ),
        End::NoTrace => unsure(
            format!("Our boot loader started Windows {when}, but Windows wrote nothing about it."),
            "Windows stopped very early, its last events were lost, or it is another Windows than this one. The logs do not say which.",
        ),
        End::InSnapshot => sure(format!(
            "{name} opened a snapshot. Its events are in that snapshot, not here."
        )),
        End::Elsewhere => unsure(
            format!("{name} was in another Windows than the one whose log we read."),
            "This log belongs to a snapshot. To see more, read the log of the other Windows.",
        ),
        End::DidNotWake => unsure(
            if windows.is_some() {
                format!(
                    "Windows hibernated {after}, and did not wake up. Its next start was a fresh one."
                )
            } else {
                format!(
                    "{name} did not wake Windows from hibernation, so the computer started again."
                )
            },
            "This is normal when another system changed the disk in between. A crash or a power loss at that moment looks the same.",
        ),
        End::Damaged => unsure(
            "We don't know how the last start ended.".into(),
            "The newest part of the log of our boot loader is damaged.",
        ),
        End::InLoader(end) => in_loader(end, name, private),
        End::Unknown => unsure(
            format!("We don't know how {} ended.", lower(name)),
            if start.loader.as_ref().is_some_and(|l| l.cut) {
                "The last line of our boot loader's log is only half written."
            } else {
                "The logs do not say it."
            },
        ),
    }
}

/// The same in a few words, for a list.
pub fn in_short(start: &Start, zone: &TimeZone, private: &Private) -> String {
    let last = start
        .windows
        .as_ref()
        .map(|w| zone.to_datetime(w.last).strftime("%H:%M").to_string());
    let word = |word| {
        last.as_ref()
            .map_or_else(|| "early".into(), |time| format!("{word} {time}"))
    };
    let (at, after) = (word("at"), word("after"));
    match &start.end {
        End::Running => "Windows runs now".into(),
        End::Clean => format!("Windows shut down {at}"),
        End::Hibernated => format!("Windows hibernated {at}"),
        End::Crashed(crash) => format!("Windows crashed {after}: {}", crash_name(crash)),
        End::Cut { .. } | End::Open => format!("Windows stopped {after}, without a shutdown"),
        End::NoTrace => "Windows wrote nothing about it".into(),
        End::InSnapshot => "a snapshot was started".into(),
        End::Elsewhere => "it was in another Windows".into(),
        End::DidNotWake if start.windows.is_some() => {
            format!("Windows hibernated {after}, and did not wake up")
        }
        End::DidNotWake => "Windows did not wake from hibernation".into(),
        End::Damaged => "this part of the loader's log is damaged".into(),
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
            format!(
                "{name} ended in our boot loader, with this message: {}.",
                sentence(private, why)
            ),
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
        0x1A => "MEMORY_MANAGEMENT",
        0x1E => "KMODE_EXCEPTION_NOT_HANDLED",
        0x3B => "SYSTEM_SERVICE_EXCEPTION",
        0x50 => "PAGE_FAULT_IN_NONPAGED_AREA",
        0x7A => "KERNEL_DATA_INPAGE_ERROR",
        0x7B => "INACCESSIBLE_BOOT_DEVICE",
        0x7E => "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
        0x9F => "DRIVER_POWER_STATE_FAILURE",
        0xD1 => "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
        0xED => "UNMOUNTABLE_BOOT_VOLUME",
        0xEF => "CRITICAL_PROCESS_DIED",
        0xF7 => "DRIVER_OVERRAN_STACK_BUFFER",
        0x124 => "WHEA_UNCORRECTABLE_ERROR",
        0x133 => "DPC_WATCHDOG_VIOLATION",
        0x139 => "KERNEL_SECURITY_CHECK_FAILURE",
        _ => return format!("0x{:X}", crash.code),
    };
    format!("0x{:X} ({name})", crash.code)
}
