use jiff::tz::TimeZone;

use super::*;
use crate::{privacy::Private, report::report, text::Screen};

fn screen(color: bool) -> String {
    let events = [begin("13:03:30"), vec![shutdown("13:10:00")]].concat();
    let starts = put_together(vec![loader(1, "19:40:02", "linking files")], events, false);
    let missing = vec!["Setup.evtx is not there.".into()];
    let report = report(&starts, missing, None, &TimeZone::UTC, &Private::default());
    Screen { width: 80, color }.one(&report)
}

#[test]
fn plain_text_has_no_colour_and_starts_with_the_answer() {
    let text = screen(false);
    assert!(text.is_ascii(), "{text}");
    let first = "\n  [STOPPED]  The last start stopped in the boot loader, at the step: linking\n             files.\n";
    assert!(text.starts_with(first), "{text}");
    for line in [
        "                     4.00 s  linking files\n",
        "    0  2026-12-30 18:40:02  [STOPPED]  boot loader: linking files\n",
        "    1  2026-12-30 13:03:30  [  OK   ]  Windows wrote at 13:10 that it shuts down\n",
        "  All times are in UTC.\n",
        "  Setup.evtx is not there.\n",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    assert!(text.lines().all(|line| line.len() <= 80), "{text}");
}

#[test]
fn a_doubt_is_not_shown_as_ok() {
    let events = [begin("13:03:30"), vec![shutdown("13:10:00")]].concat();
    let starts = put_together(vec![], events, false);
    let report = report(&starts, vec![], None, &TimeZone::UTC, &Private::default());
    let screen = Screen {
        width: 80,
        color: false,
    };
    assert!(
        screen.one(&report).starts_with(
            "\n  [UNCLEAR]  Windows wrote on 30 December at 13:10 that it shuts down."
        )
    );
}

#[test]
fn a_terminal_gets_the_same_words_with_colour() {
    let words = |text: &str| {
        text.split_whitespace()
            .filter(|w| w.is_ascii() && !w.starts_with("--"))
            .collect::<String>()
    };
    let colour = screen(true);
    assert!(colour.contains("\u{1b}["));
    let bare = console::strip_ansi_codes(&colour)
        .replace("STOPPED", "[STOPPED]")
        .replace(" OK ", "[OK]");
    assert_eq!(
        words(&bare),
        words(&screen(false).replace("[  OK   ]", "[OK]"))
    );
}

#[test]
fn one_chosen_start_and_no_start_at_all() {
    let events = [
        begin("13:03:30"),
        vec![shutdown("13:10:00")],
        begin("13:20:10"),
    ]
    .concat();
    let starts = put_together(vec![], events, true);
    let report = |starts, ago| report(starts, vec![], ago, &TimeZone::UTC, &Private::default());
    let first = report(&starts, Some(1));
    assert_eq!(
        first.answer,
        "The start on 30 December at 13:03 went well, and Windows shut down on 30 December at 13:10."
    );
    assert_eq!(
        report(&[], None).answer,
        "We found no start of this computer in the logs."
    );
}
