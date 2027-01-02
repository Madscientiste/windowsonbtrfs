//! Which daily ones stay for a week or a month, over many nights.

use std::collections::HashMap;

use super::*;

/// The date, so many days after Monday 30 November 2026.
fn date(after: u64) -> String {
    let (mut day, mut month, mut year) = (30 + after, 11, 2026);
    loop {
        let leap = year % 4 == 0;
        let long = match month {
            2 => 28 + u64::from(leap),
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if day <= long {
            return format!("{year}-{month:02}-{day:02}");
        }
        (day, month) = (day - long, month + 1);
        if month == 13 {
            (month, year) = (1, year + 1);
        }
    }
}

/// A daily one. The later it was taken, the higher its number.
fn one(number: u64, date: &str) -> Snapshot {
    let path = format!("top/Snapshots/Daily/{date} 00.00");
    Snapshot::new(found(1000 + number, &path, true), TOP)
}

/// The daily run of each of these days, with one more snapshot each time.
fn nights(all: &mut Vec<Snapshot>, nights: std::ops::Range<u64>, keep: Keep) {
    for night in nights {
        all.push(one(night, &date(night)));
        let old: Vec<_> = too_old(all, keep).iter().map(|s| s.id).collect();
        assert!(old.len() <= AT_ONCE);
        all.retain(|s| !old.contains(&s.id));
    }
}

fn dates(all: &[Snapshot], what: KeptFor, keep: Keep) -> Vec<String> {
    let stay = stay(all, keep);
    let is = |s: &&Snapshot| stay.contains(&(s.id, what));
    let text = |s: &Snapshot| s.name[..10].to_owned();
    all.iter().filter(is).map(text).collect()
}

#[test]
fn the_newest_of_each_week_and_month_stays() {
    let keep = keep(7, 4, 3);
    let mut all = vec![];
    nights(&mut all, 0..250, keep);
    // Friday 6 August 2027. The seven days go back to Saturday. Before the weeks of those: four Sundays.
    assert_eq!(all.last().unwrap().name, "2027-08-06 00.00");
    assert_eq!(dates(&all, KeptFor::Day, keep).len(), 7);
    assert_eq!(
        dates(&all, KeptFor::Week, keep),
        ["2027-07-04", "2027-07-11", "2027-07-18", "2027-07-25"]
    );
    // July has newer ones. The last Sunday of each month before, as the weekly ones were Sundays.
    assert_eq!(
        dates(&all, KeptFor::Month, keep),
        ["2027-04-25", "2027-05-30", "2027-06-27"]
    );
    assert_eq!(all.len(), 14);
}

#[test]
fn one_that_is_kept_for_a_week_or_month_stays_until_its_time_is_over() {
    // Three months in a row have 89 days or more.
    for (keep, what, least) in [
        (keep(7, 4, 0), KeptFor::Week, 28),
        (keep(7, 0, 3), KeptFor::Month, 89),
    ] {
        let mut all = vec![];
        let mut kept = HashMap::<String, u32>::new();
        for night in 0..400 {
            nights(&mut all, night..night + 1, keep);
            let now = dates(&all, what, keep);
            kept.retain(|date, nights| {
                assert!(now.contains(date) || *nights >= least, "{date}: {nights}");
                now.contains(date)
            });
            for date in now {
                *kept.entry(date).or_default() += 1;
            }
        }
        assert!(!kept.is_empty());
    }
}

#[test]
fn never_fewer_than_the_numbers_say() {
    for numbers in [(1, 1, 1), (7, 4, 0), (7, 0, 3), (14, 8, 6), (1, 0, 0)] {
        let keep = keep(numbers.0, numbers.1, numbers.2);
        let mut all = vec![];
        nights(&mut all, 0..400, keep);
        for more in 400..430 {
            nights(&mut all, more..more + 1, keep);
            let many = (numbers.0 + numbers.1 + numbers.2) as usize;
            assert_eq!(all.len(), many, "{numbers:?} at {}", date(more));
        }
    }
}

#[test]
fn a_week_goes_from_monday_to_sunday_also_over_new_year() {
    let of = |day: &str| week(stamp(&format!("{day} 00.00")));
    assert_eq!(of("2026-12-28"), of("2027-01-03"));
    assert_eq!(of("2026-12-27") + 1, of("2026-12-28"));
    assert_eq!(of("2027-01-03") + 1, of("2027-01-04"));
    // A leap day.
    assert_eq!(of("2028-02-28"), of("2028-03-05"));
    assert_eq!(of("2028-03-05") + 1, of("2028-03-06"));
    // The same month of another year is another month.
    assert_ne!(
        month(stamp("2026-12-01 00.00")),
        month(stamp("2027-12-01 00.00"))
    );
}

#[test]
fn a_pc_that_was_off_keeps_its_old_ones() {
    // One day of each of five months, and nothing between.
    let months = [
        "2026-08-03",
        "2026-09-14",
        "2026-10-01",
        "2026-11-30",
        "2026-12-31",
    ];
    let all: Vec<_> = (0..).zip(months).map(|(n, day)| one(n, day)).collect();
    assert!(too_old(&all, keep(1, 4, 0)).is_empty());
    assert_eq!(dates(&all, KeptFor::Week, keep(1, 2, 2)), months[2..4]);
    assert_eq!(dates(&all, KeptFor::Month, keep(1, 2, 2)), months[..2]);
}

#[test]
fn one_snapshot_counts_once() {
    // The last day of a week, of a month and of a year.
    let all: Vec<_> = (0..)
        .zip(["2028-12-30", "2028-12-31", "2029-01-01"])
        .map(|(n, day)| one(n, day))
        .collect();
    let stay = stay(&all, keep(1, 1, 1));
    assert_eq!(stay, [(1002, KeptFor::Day), (1001, KeptFor::Week)]);
    // The day before it is of the same week, and goes.
    assert_eq!(too_old(&all, keep(1, 1, 1))[0].id, 1000);
}

#[test]
fn smaller_numbers_take_two_a_night_and_spare_the_weeks() {
    let mut all = vec![];
    nights(&mut all, 0..40, days(30));
    assert_eq!(all.len(), 30);
    nights(&mut all, 40..41, keep(7, 4, 0));
    assert_eq!(all.len(), 29);
    nights(&mut all, 41..80, keep(7, 4, 0));
    assert_eq!(all.len(), 11);
}

#[test]
fn without_weekly_ones_the_same_go_as_before() {
    for count in 1..40 {
        let all: Vec<_> = (0..count).map(|n| one(n, &date(n))).collect();
        for number in [0, 1, 7, 30] {
            let old: Vec<_> = too_old(&all, days(number)).iter().map(|s| s.id).collect();
            let before = (1000..1000 + count.saturating_sub(u64::from(number.max(1)))).take(2);
            assert_eq!(old, before.collect::<Vec<_>>());
            // More numbers never make one go that stayed before.
            for s in too_old(&all, keep(number, 4, 3)) {
                assert!(s.id < 1000 + count - u64::from(number.max(1)));
            }
        }
    }
}

#[test]
fn a_clock_that_jumps_costs_two_a_night_at_most() {
    let numbers = keep(7, 4, 0);
    let mut all = vec![];
    nights(&mut all, 0..60, numbers);
    let before = all.len();
    // One night in 2099, one in 2001, then the right year again.
    for (n, day) in [(60, "2099-05-05"), (61, "2001-01-01"), (62, &date(62))] {
        all.push(one(n, day));
        let old: Vec<_> = too_old(&all, numbers).iter().map(|s| s.id).collect();
        assert!(old.len() <= AT_ONCE && !old.contains(&(1000 + n)));
        all.retain(|s| !old.contains(&s.id));
    }
    assert!(all.len() >= before);
    nights(&mut all, 63..120, numbers);
    assert!(all.iter().all(|s| s.name.starts_with("2027")));
}

#[test]
fn a_locked_one_stays_and_does_not_hold_up_the_rest() {
    let mut all: Vec<_> = (0..12).map(|n| one(n, &date(n))).collect();
    all[0].locked = Some("");
    let old: Vec<_> = too_old(&all, keep(2, 1, 0)).iter().map(|s| s.id).collect();
    assert_eq!(old, [1001, 1002]);
}
