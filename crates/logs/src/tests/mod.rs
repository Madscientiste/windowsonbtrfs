mod clock;
mod facts;
mod gather;
mod privacy;
mod report;
mod samples;
mod starts;
mod text;
mod trouble;
mod woke;

use jiff::Timestamp;

use crate::{
    boot_log::{BootLog, LoaderStart},
    event::Event,
    starts::*,
};

/// With a log of the loader that has no damage.
pub fn put_together(starts: Vec<LoaderStart>, events: Vec<Event>, running: bool) -> Vec<Start> {
    let log = BootLog {
        starts,
        ..BootLog::default()
    };
    crate::starts::put_together(log, events, running)
}

/// An event at a time of 30 December 2026, such as "14:03:21".
pub fn event(time: &str, source: &str, id: u64, data: &[(&str, &str)]) -> Event {
    Event {
        record: 0,
        time: at(time),
        source: source.into(),
        id,
        data: data
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
    }
}

pub fn at(time: &str) -> Timestamp {
    format!("2026-12-30T{time}Z").parse().unwrap()
}

/// The first events of a start. The clock of this computer is one hour ahead of UTC.
pub fn begin(time: &str) -> Vec<Event> {
    let clock = at(time).as_second() + 3600;
    let clock = Timestamp::from_second(clock).unwrap().to_string();
    vec![
        event(time, GENERAL, 12, &[]),
        event(time, BOOT, 238, &[("EfiTime", &clock)]),
    ]
}

pub fn shutdown(time: &str) -> Event {
    event(time, GENERAL, 13, &[])
}

/// A start of the loader at a time of the computer's clock.
pub fn loader(number: u32, time: &str, last: &str) -> LoaderStart {
    let block = format!(
        "=== start {number} ===\ntime: 2026-12-30 {time}\nchoice: Windows\n   0.01 s  loading the btrfs reader\n   4.00 s  {last}\n"
    );
    let mut file = vec![b' '; 64 * 2048];
    let place = (number % 64) as usize * 2048;
    file[place..place + block.len()].copy_from_slice(block.as_bytes());
    crate::boot_log::parse(&file).starts.remove(0)
}
