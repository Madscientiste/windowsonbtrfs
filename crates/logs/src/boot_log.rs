//! The diary of our boot loader. docs/boot-log.md describes the file.

use jiff::civil::DateTime;

const BLOCK: usize = 2048;
const BLOCKS: u32 = 64;

/// One start of the computer, as the boot loader saw it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoaderStart {
    pub number: u32,
    /// From the computer's own clock, which has no time zone.
    pub time: Option<DateTime>,
    pub loader: Option<String>,
    pub secure_boot: Option<String>,
    pub choice: Option<String>,
    pub options: Option<String>,
    pub started_by: Option<String>,
    /// Steps that failed. The loader may still have gone on.
    pub errors: Vec<String>,
    pub steps: Vec<Step>,
    /// The last line was only half written.
    pub cut: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Hundredths of a second since the loader began.
    pub at: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LoaderEnd {
    HandedOver,
    /// Somebody left the menu, switched off there, or chose the older loader. That is no failure.
    Menu,
    /// The diary only waited for its last step, and that one never came.
    LogStopped,
    Busy(String),
    Stopped(String),
    /// During this step. A freeze, a power cut and the power button all look the same.
    During(String),
    /// The last step is not readable.
    Unknown,
}

impl LoaderStart {
    pub fn end(&self) -> LoaderEnd {
        // A power cut in the first write of a start leaves half of the block of an older one.
        let Some(Step { text, .. }) = self.steps.last().filter(|_| !self.cut) else {
            return LoaderEnd::Unknown;
        };
        let after = |prefix: &str| text.strip_prefix(prefix).map(|rest| rest.trim().to_owned());
        match text.as_str() {
            "handed over to Windows" => LoaderEnd::HandedOver,
            "waiting for a choice" | "left the menu" | "starting the older boot loader" => {
                LoaderEnd::Menu
            }
            "the older boot loader did not start Windows" => LoaderEnd::Stopped(text.clone()),
            _ if text.starts_with("log pauses here") => LoaderEnd::LogStopped,
            _ => (after("still busy with:").map(LoaderEnd::Busy))
                .or_else(|| after("stopped:").map(LoaderEnd::Stopped))
                .unwrap_or_else(|| LoaderEnd::During(text.clone())),
        }
    }

    pub fn is_snapshot(&self) -> bool {
        self.choice
            .as_ref()
            .is_some_and(|c| c.starts_with("snapshot"))
    }
}

#[derive(Debug, Default)]
pub struct BootLog {
    /// The oldest first.
    pub starts: Vec<LoaderStart>,
    /// Blocks that hold something, but not a start that we can read.
    pub damaged: usize,
    /// The block after the newest start is damaged, so it can hide a newer one.
    pub newest_damaged: bool,
}

pub fn parse(file: &[u8]) -> BootLog {
    let mut log = BootLog::default();
    let mut damaged = Vec::new();
    for (place, block) in (0..BLOCKS).zip(file.chunks(BLOCK)) {
        match start(block).filter(|s| s.number % BLOCKS == place) {
            Some(start) => log.starts.push(start),
            None if block.iter().all(|b| b" \n\0".contains(b)) => {}
            None => damaged.push(place),
        }
    }
    log.starts.sort_by_key(|s| s.number);
    log.damaged = damaged.len();
    log.newest_damaged = match log.starts.last() {
        Some(newest) => damaged.contains(&((newest.number + 1) % BLOCKS)),
        None => !damaged.is_empty(),
    };
    log
}

fn start(block: &[u8]) -> Option<LoaderStart> {
    // Spaces fill a block, and its very last byte is a line feed. That one does not end a line of the diary.
    let block = match block {
        [text @ .., b'\n'] if block.len() == BLOCK => text,
        _ => block,
    };
    let text = String::from_utf8_lossy(block);
    let (first, rest) = text.split_once('\n')?;
    let digits = first.strip_prefix("=== start ")?.strip_suffix(" ===")?;
    if digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut start = LoaderStart {
        number: digits.parse().ok().filter(|n| *n > 0)?,
        ..LoaderStart::default()
    };
    for line in rest.split_inclusive('\n') {
        match line.strip_suffix('\n') {
            Some(line) => start.read_line(line),
            None => start.cut = !line.trim_matches([' ', '\0']).is_empty(),
        }
    }
    Some(start)
}

impl LoaderStart {
    fn read_line(&mut self, line: &str) {
        if line.starts_with(' ') {
            self.steps.extend(step(line));
            return;
        }
        let Some((name, value)) = line.split_once(": ") else {
            return;
        };
        let value = value.trim().to_owned();
        match name {
            "time" => self.time = DateTime::strptime("%Y-%m-%d %H:%M:%S", &value).ok(),
            "loader" => self.loader = Some(value),
            "secure boot" => self.secure_boot = Some(value),
            "choice" => self.choice = Some(value),
            "options" => self.options = Some(value),
            "error" => self.errors.push(value),
            "started by" => self.started_by = Some(value),
            _ => {}
        }
    }
}

fn step(line: &str) -> Option<Step> {
    let (seconds, text) = line.trim_start().split_once(" s  ")?;
    let (whole, hundredths) = seconds.split_once('.')?;
    if hundredths.len() != 2 || text.is_empty() {
        return None;
    }
    let at = whole
        .parse::<u32>()
        .ok()?
        .checked_mul(100)?
        .checked_add(hundredths.parse().ok()?)?;
    Some(Step {
        at,
        text: text.trim_end().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "=== start 57 ===\ntime: 2026-12-30 14:03:21\nloader: 27482d8 2026-12-30\n\
        secure boot: off\n   0.01 s  loading the btrfs reader\n   0.26 s  waiting for a choice\n\
        choice: Windows\noptions: MSLOADER\n   8.31 s  looking for a hibernated session\n\
        started by: microsoft\nlog: 7 writes, 11 ms\n   8.35 s  handed over to Windows\n";

    /// The bytes that the loader writes: make_blank() and save() in bootlog.cpp.
    fn file(texts: &[(u32, &str)]) -> Vec<u8> {
        let mut file = vec![b' '; BLOCK * BLOCKS as usize];
        (1..=BLOCKS as usize).for_each(|end| file[end * BLOCK - 1] = b'\n');
        for (number, text) in texts {
            let at = (number % BLOCKS) as usize * BLOCK;
            file[at..at + text.len()].copy_from_slice(text.as_bytes());
        }
        file
    }

    fn end_of(last: &str) -> LoaderEnd {
        let text = format!("=== start 3 ===\n   0.26 s  waiting for a choice\n   5.00 s  {last}\n");
        parse(&file(&[(3, &text)])).starts[0].end()
    }

    #[test]
    fn a_good_start_is_read_whole() {
        let log = parse(&file(&[(57, GOOD)]));
        assert_eq!((log.starts.len(), log.damaged), (1, 0));
        let start = &log.starts[0];
        assert_eq!(start.number, 57);
        assert_eq!(start.time.unwrap().to_string(), "2026-12-30T14:03:21");
        assert_eq!(start.started_by.as_deref(), Some("microsoft"));
        assert_eq!(start.steps.last().unwrap().at, 835);
        assert_eq!(start.end(), LoaderEnd::HandedOver);
        assert!(!start.cut);
    }

    #[test]
    fn each_last_step_has_its_own_end() {
        assert_eq!(end_of("handed over to Windows"), LoaderEnd::HandedOver);
        assert_eq!(end_of("waiting for a choice"), LoaderEnd::Menu);
        assert_eq!(end_of("left the menu"), LoaderEnd::Menu);
        assert_eq!(end_of("starting the older boot loader"), LoaderEnd::Menu);
        let older = "the older boot loader did not start Windows";
        assert_eq!(end_of(older), LoaderEnd::Stopped(older.into()));
        assert_eq!(
            end_of("log pauses here: the block is full"),
            LoaderEnd::LogStopped
        );
        assert_eq!(
            end_of("still busy with: linking file 47"),
            LoaderEnd::Busy("linking file 47".into())
        );
        assert_eq!(
            end_of("stopped: no disk"),
            LoaderEnd::Stopped("no disk".into())
        );
        assert_eq!(
            end_of("linking files"),
            LoaderEnd::During("linking files".into())
        );
    }

    #[test]
    fn starts_are_in_the_order_of_their_numbers() {
        let texts = [
            (64, "=== start 64 ===\n"),
            (63, "=== start 63 ===\n"),
            (65, "=== start 65 ===\n"),
        ];
        let numbers: Vec<_> = parse(&file(&texts))
            .starts
            .iter()
            .map(|s| s.number)
            .collect();
        assert_eq!(numbers, [63, 64, 65]);
    }

    #[test]
    fn a_damaged_block_does_not_hide_the_others() {
        let mut bytes = file(&[(57, GOOD), (58, "=== start 9 ===\n"), (59, "=== sta")]);
        bytes[5 * BLOCK..6 * BLOCK].fill(0xff);
        let log = parse(&bytes);
        assert_eq!((log.starts.len(), log.damaged), (1, 3));
        assert_eq!(parse(&bytes[..57 * BLOCK + 60]).starts[0].number, 57);
        assert!(parse(b"").starts.is_empty());
    }

    #[test]
    fn a_half_written_line_is_left_out() {
        for last in ["   0.25 s  reading th", "   8.35 s  handed over to Win"] {
            let text = format!("=== start 2 ===\n   0.01 s  looking for disks\n{last}");
            let mut bytes = file(&[(2, &text)]);
            let start = parse(&bytes).starts.remove(0);
            assert!(start.cut && start.steps.len() == 1, "{start:?}");
            assert_eq!(start.end(), LoaderEnd::Unknown);
            // The file itself can end there too.
            bytes.truncate(2 * BLOCK + text.len());
            assert!(parse(&bytes).starts[0].cut);
        }
    }

    #[test]
    fn a_damaged_block_after_the_newest_start_can_hide_another_one() {
        let damaged = |place: usize| {
            let mut bytes = file(&[(57, GOOD)]);
            bytes[place * BLOCK] = b'?';
            parse(&bytes).newest_damaged
        };
        assert!(damaged(58) && !damaged(59) && !damaged(56));
        assert!(damaged(57));
    }

    #[test]
    fn the_last_started_by_counts_and_each_error() {
        let log = parse(&file(&[(
            1,
            "=== start 1 ===\nstarted by: microsoft\nstarted by: own\nnew: x\nerror: a\nerror: b\n",
        )]));
        assert_eq!(log.starts[0].started_by.as_deref(), Some("own"));
        assert_eq!(log.starts[0].errors, ["a", "b"]);
        assert_eq!(log.starts[0].time, None);
    }
}
