//! Puts the diary of the boot loader and the events of Windows together, one entry per start.

use jiff::{Timestamp, ToSpan, civil::DateTime, tz::TimeZone};

use crate::{
    boot_log::{BootLog, LoaderEnd, LoaderStart},
    event::Event,
};

pub const GENERAL: &str = "Microsoft-Windows-Kernel-General";
pub const BOOT: &str = "Microsoft-Windows-Kernel-Boot";
pub const POWER: &str = "Microsoft-Windows-Kernel-Power";
pub const CRASH_REPORT: &str = "Microsoft-Windows-WER-SystemErrorReporting";
pub const EVENT_LOG: &str = "EventLog";

/// Between the last line of the loader and the moment Windows reads the same clock.
const HAND_OVER_SECONDS: i64 = 120;
/// In the power events, sleep state 5 is hibernation.
const HIBERNATE: &str = "5";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    /// Unknown when only the boot loader saw this start, and no other start tells the time zone of its clock.
    pub began: Option<Timestamp>,
    pub loader: Option<LoaderStart>,
    pub windows: Option<WindowsStart>,
    pub end: End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowsStart {
    pub began: Timestamp,
    /// The clock of the computer at that moment. The loader reads the same one.
    pub clock: Option<DateTime>,
    /// It went on from hibernation. Our loader runs then too, but Windows writes no normal start.
    pub woke: bool,
    /// When Windows wrote its last event of this start.
    pub last: Timestamp,
    /// In the order in which Windows wrote them. The clock can be set back in between.
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum End {
    /// Windows runs right now.
    Running,
    Clean,
    Crashed(Crash),
    /// Windows stopped without a shutdown.
    Cut {
        power_button: bool,
    },
    Hibernated,
    /// The newest start of a Windows that is off, without a shutdown at its end.
    Open,
    /// It never got to Windows.
    InLoader(LoaderEnd),
    /// The loader handed over, and Windows wrote nothing.
    NoTrace,
    /// Its events are in the snapshot that was started.
    InSnapshot,
    /// We read the log of a snapshot, and this start was in the other Windows.
    Elsewhere,
    /// Windows was hibernated, or should wake up in this start, but the next one was a fresh start.
    DidNotWake,
    /// The newest part of the loader's log is damaged.
    Damaged,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Crash {
    pub code: u32,
    pub parameters: Vec<String>,
}

/// `running` says that the events come from the Windows that runs now.
/// The oldest start comes first.
pub fn put_together(log: BootLog, events: Vec<Event>, running: bool) -> Vec<Start> {
    // When the newest start of the loader is not readable, the one before it is not from the Windows that runs now.
    let same_newest = running && !log.newest_damaged;
    let mut starts = merge(log.starts, windows_starts(events), same_newest);
    set_times(&mut starts);
    let oldest_clock = starts.iter().find_map(|s| s.windows.as_ref()?.clock);
    let last = starts.iter().rposition(|s| s.windows.is_some());
    for (i, start) in starts.iter_mut().enumerate() {
        start.end = own_end(start, Some(i) == last, running, oldest_clock);
    }
    find_other_windows(&mut starts);
    for i in 1..starts.len() {
        if let Some(report) = starts[i].windows.as_ref().and_then(|w| bad_end(&w.events)) {
            give_back(&mut starts[..=i], report);
        }
    }
    starts
}

/// The last start tells how one before it ended. This finds out which one.
fn give_back(starts: &mut [Start], report: End) {
    let Some((teller, before)) = starts.split_last_mut() else {
        return;
    };
    let Some(windows) = before.iter().rposition(|s| s.windows.is_some()) else {
        return;
    };
    // A snapshot was taken while Windows ran, so its first start always finds an unfinished one.
    if teller.is_snapshot() && !before[windows].is_snapshot() {
        if before[windows].end == End::Unknown {
            before[windows].end = End::Elsewhere;
        }
        return;
    }
    if report == End::DidNotWake {
        let silent = before[windows + 1..].iter_mut();
        silent
            .filter(|s| s.end == End::NoTrace)
            .for_each(|s| s.end = End::DidNotWake);
        before[windows].end = report;
        return;
    }
    let last = before.iter().rposition(Start::reached_windows);
    // When the older one has no end either, nobody knows which of the two it was.
    let known = before[windows].end != End::Unknown;
    before[last.filter(|_| known).unwrap_or(windows)].end = report;
}

/// Can a start be missing between `i` and the one before it, or after the newest one? A start that never got to Windows
/// is only in the log of our loader, which counts them all.
pub fn can_miss(starts: &[Start], i: usize) -> bool {
    let number = |start: &Start| Some(start.loader.as_ref()?.number);
    let Some(start) = starts.get(i) else {
        let last = starts.last().filter(|s| s.loader.is_none());
        return last.is_some_and(|s| !matches!(s.end, End::Running | End::Damaged));
    };
    match number(start) {
        None => true,
        Some(1) => false,
        Some(this) => starts[..i].iter().rev().find_map(number) != Some(this - 1),
    }
}

/// The next start of Windows only tells that one before it failed. That can be this one, or a later one without events.
pub fn can_be_later(starts: &[Start], i: usize) -> bool {
    let next = (i + 1..starts.len()).find(|&n| starts[n].windows.is_some());
    let next = next.unwrap_or(starts.len());
    (i + 1..=next).any(|n| can_miss(starts, n))
        || starts[i + 1..next].iter().any(|s| s.end == End::NoTrace)
}

/// Inside a snapshot, the starts of the normal Windows have no events. That is no failure.
fn find_other_windows(starts: &mut [Start]) {
    let in_snapshot = |s: &Start| s.windows.is_some().then(|| s.is_snapshot());
    for i in 0..starts.len() {
        let before = starts[..i].iter().rev().find_map(in_snapshot);
        let after = starts[i + 1..].iter().find_map(in_snapshot);
        if starts[i].end == End::NoTrace && after.or(before) == Some(true) {
            starts[i].end = End::Elsewhere;
        }
    }
}

/// Adds the events of another log, such as the one of the updates, each to the start in which it happened.
pub fn add_events(starts: &mut [Start], events: Vec<Event>) {
    for event in events {
        let mut windows = starts.iter_mut().rev().filter_map(|s| s.windows.as_mut());
        if let Some(start) = windows.find(|w| w.began <= event.time) {
            start.events.push(event);
        }
    }
}

impl Start {
    fn reached_windows(&self) -> bool {
        self.windows.is_some() || matches!(self.end, End::NoTrace | End::Unknown)
    }

    fn is_snapshot(&self) -> bool {
        self.loader.as_ref().is_some_and(LoaderStart::is_snapshot)
    }

    /// Windows wrote that it shut down. The next start can still tell that this did not finish.
    pub fn shut_down(&self) -> bool {
        let windows = self.windows.as_ref();
        windows.is_some_and(|w| last_word(&w.events) == Some(End::Clean))
    }

    pub fn went_well(&self) -> bool {
        matches!(self.end, End::Running | End::Clean | End::Hibernated)
    }
}

fn is_first(event: &Event) -> bool {
    event.is(GENERAL, 12) || is_wake(event)
}

fn is_wake(event: &Event) -> bool {
    let from = event.get("WakeFromState").or(event.get("TargetState"));
    event.is(POWER, 107) && from == Some(HIBERNATE)
}

/// Windows writes the last events of a shutdown, and the first ones of its log service, on the wrong side of the
/// event that begins the next start. The log service starts once per start, and that is where the mix begins.
fn windows_starts(events: Vec<Event>) -> Vec<WindowsStart> {
    let firsts: Vec<usize> = (0..events.len())
        .filter(|&i| is_first(&events[i]))
        .collect();
    let mut starts: Vec<WindowsStart> = Vec::new();
    let mut owner = vec![0; events.len()];
    for (i, owner) in owner.iter_mut().enumerate() {
        *owner = firsts.partition_point(|&first| first <= i);
    }
    let mut from = 0;
    for (number, &first) in firsts.iter().enumerate() {
        let mut services = (from..first).filter(|&i| events[i].is(EVENT_LOG, 6005));
        if let Some(mut mixed) = services.next_back() {
            while mixed > from
                && events[mixed - 1].source == EVENT_LOG
                && events[mixed - 1].id != 6006
            {
                mixed -= 1;
            }
            for i in mixed..first {
                if events[i].time >= events[first].time {
                    owner[i] = number + 1;
                }
            }
        }
        from = first + 1;
    }
    let mut groups = vec![Vec::new(); firsts.len() + 1];
    for (event, owner) in events.into_iter().zip(owner) {
        groups[owner].push(event);
    }
    for events in groups {
        let first = events.iter().find(|e| is_first(e)).or(events.first());
        let (Some(first), Some(last)) = (first, events.last()) else {
            continue;
        };
        let woke = is_wake(first);
        // Windows wakes with the time at which it fell asleep, then corrects it from the clock of the computer.
        let corrected = events.iter().find(|e| woke && e.is(GENERAL, 1));
        let normal = events.iter().find(|e| !woke && e.is(BOOT, 238));
        starts.push(WindowsStart {
            began: corrected.unwrap_or(first).time,
            clock: clock(normal, "EfiTime").or_else(|| clock(corrected, "CmosTime")),
            woke,
            last: last.time,
            events,
        });
    }
    starts
}

/// The time zone of this value means nothing: it is what the clock of the computer shows.
fn clock(event: Option<&Event>, field: &str) -> Option<DateTime> {
    event?.get(field)?.trim_end_matches('Z').parse().ok()
}

fn merge(loader: Vec<LoaderStart>, windows: Vec<WindowsStart>, same_newest: bool) -> Vec<Start> {
    let mut partner = vec![None; loader.len()];
    for (w, start) in windows.iter().enumerate() {
        let newest = |l: usize| same_newest && w + 1 == windows.len() && l + 1 == loader.len();
        let fits = (0..loader.len())
            .filter(|&l| partner[l].is_none() && same_start(&loader[l], start, newest(l)));
        // A loader that froze did not start this Windows. Of the others, the latest time fits best, because the loader reads
        // the clock just before Windows does. The clock can go back after that, or a time can be missing.
        let how_well = |&l: &usize| {
            let handed_over = loader[l].end() == LoaderEnd::HandedOver;
            (handed_over, newest(l), loader[l].time, l)
        };
        if let Some(l) = fits.max_by_key(how_well) {
            partner[l] = Some(w);
        }
    }
    let mut windows = windows.into_iter().enumerate().peekable();
    let mut starts = Vec::new();
    for (l, loader) in loader.into_iter().enumerate() {
        let is_before = |w: usize, start: &WindowsStart| match partner[l] {
            Some(partner) => w <= partner,
            // The clock can go back one or two hours after Linux ran, so the pairs count more than the time.
            None => {
                !partner[l + 1..].contains(&Some(w))
                    && match loader.time {
                        Some(_) => start.clock.is_none() || start.clock < loader.time,
                        None => loader.end() != LoaderEnd::HandedOver,
                    }
            }
        };
        let mut own = None;
        while let Some((w, start)) = windows.next_if(|(w, start)| is_before(*w, start)) {
            if partner[l] == Some(w) {
                own = Some(start);
            } else {
                starts.push(Start {
                    windows: Some(start),
                    ..Start::default()
                });
            }
        }
        starts.push(Start {
            loader: Some(loader),
            windows: own,
            ..Start::default()
        });
    }
    starts.extend(windows.map(|(_, start)| Start {
        windows: Some(start),
        ..Start::default()
    }));
    starts
}

/// A start with Windows tells how far the computer's clock is from UTC. The starts around it have the same clock.
fn set_times(starts: &mut [Start]) {
    const QUARTER: i64 = 15 * 60;
    let ahead = |start: &Start| {
        let windows = start.windows.as_ref()?;
        let seconds = as_utc(windows.clock?)?.as_second() - windows.began.as_second();
        Some((seconds + QUARTER / 2).div_euclid(QUARTER) * QUARTER)
    };
    let known: Vec<_> = starts.iter().map(ahead).collect();
    for (i, start) in starts.iter_mut().enumerate() {
        let near = || {
            known[..i]
                .iter()
                .rev()
                .chain(&known[i..])
                .find_map(|ahead| *ahead)
        };
        start.began = match &start.windows {
            Some(windows) => Some(windows.began),
            None => (start.loader.as_ref().and_then(|l| as_utc(l.time?)))
                .and_then(|time| time.checked_sub(near()?.seconds()).ok()),
        };
    }
}

fn as_utc(time: DateTime) -> Option<Timestamp> {
    TimeZone::UTC.to_timestamp(time).ok()
}

/// `newest` is for the last start of the loader and the Windows that runs now. These two belong together, unless Windows
/// came so late that it must have been started in another way.
fn same_start(loader: &LoaderStart, windows: &WindowsStart, newest: bool) -> bool {
    let newest = newest && loader.end() == LoaderEnd::HandedOver;
    let (Some(from), Some(clock)) = (loader.time, windows.clock) else {
        return newest;
    };
    let steps = loader.steps.last().map_or(0, |s| i64::from(s.at) / 100);
    let wait = if newest { 5 } else { 1 } * HAND_OVER_SECONDS;
    let latest = from.checked_add((steps + wait).seconds());
    from <= clock && latest.is_ok_and(|latest| clock <= latest)
}

fn own_end(start: &Start, last: bool, running: bool, oldest_clock: Option<DateTime>) -> End {
    if let Some(windows) = &start.windows {
        return match last_word(&windows.events) {
            _ if last && running => End::Running,
            Some(end) => end,
            None if last => End::Open,
            None => End::Unknown,
        };
    }
    let Some(loader) = &start.loader else {
        return End::Unknown;
    };
    match loader.end() {
        LoaderEnd::HandedOver if loader.is_snapshot() => End::InSnapshot,
        LoaderEnd::HandedOver
            if loader.time.is_some() && oldest_clock.is_some_and(|c| Some(c) < loader.time) =>
        {
            End::NoTrace
        }
        LoaderEnd::HandedOver | LoaderEnd::Unknown => End::Unknown,
        end => End::InLoader(end),
    }
}

/// How the start ended in its own words: a shutdown, or a sleep from which it never woke up.
fn last_word(events: &[Event]) -> Option<End> {
    events
        .iter()
        .rev()
        .find_map(|e| match (e.source.as_str(), e.id) {
            (GENERAL, 13) | (EVENT_LOG, 6006) => Some(Some(End::Clean)),
            (POWER, 42) => {
                Some((e.get("TargetState") == Some(HIBERNATE)).then_some(End::Hibernated))
            }
            (POWER, 107) | (GENERAL, 12) => Some(None),
            _ => None,
        })?
}

/// What a start says about the end of the one before it.
fn bad_end(events: &[Event]) -> Option<End> {
    let crash = events.iter().find_map(|e| match (e.source.as_str(), e.id) {
        (POWER, 41) => crash_of_power_event(e),
        (CRASH_REPORT, 1001) => crash_of_report(e.get("param1")?),
        _ => None,
    });
    if let Some(crash) = crash {
        return Some(End::Crashed(crash));
    }
    let power = events.iter().find(|e| e.is(POWER, 41));
    if power.is_none() && !events.iter().any(|e| e.is(EVENT_LOG, 6008)) {
        return None;
    }
    let field = |name| power.and_then(|e| e.get(name));
    if field("SleepInProgress") == Some(HIBERNATE) {
        return Some(End::DidNotWake);
    }
    let pressed = field("PowerButtonTimestamp")
        .and_then(number)
        .is_some_and(|time| time != 0);
    let held = field("LongPowerButtonPressDetected") == Some("true");
    Some(End::Cut {
        power_button: pressed || held,
    })
}

fn crash_of_power_event(event: &Event) -> Option<Crash> {
    let code = u32::try_from(number(event.get("BugcheckCode")?)?)
        .ok()
        .filter(|code| *code != 0)?;
    let parameters = (1..=4).filter_map(|i| event.get(&format!("BugcheckParameter{i}")));
    Some(Crash {
        code,
        parameters: parameters.map(str::to_owned).collect(),
    })
}

/// The text looks like "0x0000007e (0xffffffffc0000005, 0x..., 0x..., 0x...)".
fn crash_of_report(text: &str) -> Option<Crash> {
    let (code, rest) = text.split_once(' ').unwrap_or((text, ""));
    let parameters = rest
        .trim_matches(['(', ')'])
        .split(", ")
        .filter(|p| !p.is_empty());
    let code = u32::try_from(number(code)?).ok()?;
    Some(Crash {
        code,
        parameters: parameters.map(str::to_owned).collect(),
    })
}

fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}
