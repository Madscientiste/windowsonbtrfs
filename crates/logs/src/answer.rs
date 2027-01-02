//! Says in one sentence how a start went. It never names a cause that the logs don't show.

use jiff::{civil::DateTime, tz::TimeZone};

use crate::{
    boot_log::LoaderEnd,
    privacy::Private,
    report::began,
    starts::{Crash, End, Start, can_be_later, can_miss},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    /// What the logs can't tell, or an advice that belongs to the sentence.
    pub note: Option<String>,
    /// False when the logs leave room for more than one explanation.
    pub sure: bool,
}

/// On btrfs, Windows can't always save the code of a blue screen. The crash then leaves the same trace as a power loss.
const NOT_SURE: &str = "It can be a blue screen, a freeze, a power loss, or somebody who turned it off. The logs do not say which.";
const NO_DRIVER: &str = "The logs give this code, but not the driver that caused it.";
const LATER: &str = "It can also be a later start that failed before it wrote anything.";
const NOT_SURE_IN_LOADER: &str =
    "It can be a freeze, a power loss, or somebody who turned it off. The logs do not say which.";
const GAP: &str =
    "The log of our boot loader has a gap, so another start can have failed without a trace.";
const NO_LOADER_LOG: &str = if cfg!(windows) {
    "We could not read the log of our boot loader, so another start can have failed without a trace. \
     Try again as administrator, or name that log with --boot-log FILE."
} else {
    "We could not read the log of our boot loader, so another start can have failed without a trace. \
     Mount the boot partition, or name that log with --boot-log FILE. It is EFI/WindowsOnBtrfs/boot.log there."
};

/// This is the only place that decides if an answer is sure: no doubt is left, about this start or about a missing one.
pub fn about(starts: &[Start], i: usize, zone: &TimeZone, private: &Private) -> Answer {
    let (start, end) = (&starts[i], starts.len());
    let name = match began(start, zone) {
        _ if i + 1 == end && can_miss(starts, end) => "The last start that we can see".into(),
        _ if i + 1 == end => "The last start".into(),
        Some(at) => format!("The start {}", moment(at)),
        None => "This start".into(),
    };
    let later = can_be_later(starts, i);
    let (text, doubt) = one(start, &name, later, is_newest(starts, i), zone, private);

    let is_menu = |s: &Start| s.end == End::InLoader(LoaderEnd::Menu);
    let newest = starts[i + 1..].iter().all(is_menu);
    // "It went well" would hide a missing start before it, also one below a visit to the menu. A failure stays true.
    let menus = starts[..i].iter().rev().take_while(|s| is_menu(s)).count();
    let from = if start.went_well() { i - menus } else { i + 1 };
    let missing = newest && (from..=end).any(|n| can_miss(starts, n));
    let told = matches!(start.end, End::Crashed(_) | End::Cut { .. });
    let unseen = match starts.iter().all(|s| s.loader.is_none()) {
        true => NO_LOADER_LOG,
        false if told => LATER,
        false => GAP,
    };
    let doubts = [doubt, (missing || told && later).then_some(unseen)];
    let advice = matches!(start.end, End::Crashed(_)).then_some(NO_DRIVER);
    let notes: Vec<_> = advice
        .into_iter()
        .chain(doubts.into_iter().flatten())
        .collect();
    Answer {
        text,
        note: (!notes.is_empty()).then(|| notes.join(" ")),
        sure: doubts == [None; 2],
    }
}

/// No later start of Windows is there. Only that one could tell that the last shutdown never finished.
fn is_newest(starts: &[Start], i: usize) -> bool {
    starts[i + 1..].iter().all(|s| s.windows.is_none())
}

/// What happened, and what else it can have been. `later` says that a later start can be the one that failed.
fn one(
    start: &Start,
    name: &str,
    later: bool,
    newest: bool,
    zone: &TimeZone,
    private: &Private,
) -> (String, Option<&'static str>) {
    let windows = start.windows.as_ref();
    let last = windows.map(|w| zone.to_datetime(w.last));
    let last = last.or_else(|| began(start, zone));
    let when = last.map_or_else(|| "at an unknown time".into(), moment);
    // After its last event, Windows can run on for hours without a word.
    let after = last.map_or_else(
        || "at an unknown time".into(),
        |t| t.strftime("some time after %H:%M on %-d %B").to_string(),
    );
    let (sure, unsure) = (|text| (text, None), |text, doubt| (text, Some(doubt)));
    match &start.end {
        End::Running => sure(format!("{name} went well, and Windows runs now.")),
        End::Clean if newest => sure(format!(
            "Windows wrote {when} that it shuts down. Only its next start can tell if that finished."
        )),
        End::Hibernated if newest => sure(format!(
            "Windows wrote {when} that it hibernates. Only its next start can tell if that finished."
        )),
        End::Clean => sure(format!("{name} went well, and Windows shut down {when}.")),
        End::Hibernated => sure(format!("{name} went well, and Windows hibernated {when}.")),
        End::Crashed(crash) if later && start.shut_down() => sure(format!(
            "Windows crashed at the end of its shutdown {when}, or in a later start: {}.",
            crash_name(crash)
        )),
        End::Crashed(crash) => sure(format!("Windows crashed {after}: {}.", crash_name(crash))),
        End::Cut { power_button } => {
            let text = match (start.shut_down(), later) {
                (true, true) => format!(
                    "Windows began to shut down {when}. That did not finish, or a later start failed."
                ),
                (true, false) => {
                    format!("Windows began to shut down {when}, but it did not finish.")
                }
                (false, _) => format!("Windows stopped without a shutdown {after}."),
            };
            if *power_button {
                sure(text + " Somebody pressed the power button.")
            } else {
                unsure(text, NOT_SURE)
            }
        }
        End::Open => unsure(
            format!("The log of Windows stops {when}, without a shutdown."),
            NOT_SURE,
        ),
        End::NoTrace => unsure(
            format!("Our boot loader started Windows {when}, but Windows wrote nothing about it."),
            "Windows stopped very early, its last events were lost, or it is another Windows than this one. The logs do not say which.",
        ),
        End::InSnapshot => unsure(
            format!("{name} opened a snapshot. Its events are in that snapshot, not here."),
            "To see how that start ended, read the log of the snapshot.",
        ),
        End::Elsewhere => unsure(
            format!(
                "{name} was in the normal Windows. Its log is there, and this one is of a snapshot."
            ),
            "To see how that start ended, read the log of the normal Windows.",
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
pub fn in_short(starts: &[Start], i: usize, zone: &TimeZone, private: &Private) -> String {
    let start = &starts[i];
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
        End::Clean if is_newest(starts, i) => format!("Windows wrote {at} that it shuts down"),
        End::Clean => format!("Windows shut down {at}"),
        End::Hibernated if is_newest(starts, i) => format!("Windows wrote {at} that it hibernates"),
        End::Hibernated => format!("Windows hibernated {at}"),
        End::Crashed(crash) => format!("Windows crashed {after}: {}", crash_name(crash)),
        End::Cut { .. } if start.shut_down() => {
            format!("Windows began to shut down {at}, and then something failed")
        }
        End::Cut { .. } | End::Open => format!("Windows stopped {after}, without a shutdown"),
        End::NoTrace => "Windows wrote nothing about it".into(),
        End::InSnapshot => "a snapshot was started".into(),
        End::Elsewhere => "it was in the normal Windows".into(),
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

fn in_loader(end: &LoaderEnd, name: &str, private: &Private) -> (String, Option<&'static str>) {
    match end {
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
