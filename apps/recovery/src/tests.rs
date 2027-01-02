use std::collections::HashMap;

use super::*;

fn stamp(text: &str) -> Stamp {
    parse_name(text).expect("a date").0
}

fn found(id: u64, path: &str, read_only: bool) -> Found {
    let path = PathBuf::from(path);
    Found {
        id,
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        in_daily: path.starts_with("top/Snapshots/Daily"),
        path,
        read_only,
        ours: true,
        half_deleted: false,
    }
}

#[test]
fn reads_the_names_that_it_writes() {
    let (taken, label) = parse_name("2026-12-30 18.05 Before the driver").unwrap();
    assert_eq!(taken.to_string(), "2026-12-30 18.05");
    assert_eq!(label, "Before the driver");
    assert_eq!(parse_name("2026-12-30 18.05").unwrap().1, "");
}

#[test]
fn other_names_have_no_date() {
    for name in [
        "",
        "Before",
        "2026/12/30 18.05 x",
        "2026-13-30 18.05",
        "+026-12-30 18.05",
        "2026-12-30 18.05x",
        "été 2026-12-30 18.05",
    ] {
        assert!(parse_name(name).is_none(), "{name}");
    }
}

#[test]
fn labels_become_folder_names() {
    assert_eq!(
        check_label("  Before the update. "),
        Ok("Before the update")
    );
    assert_eq!(check_label(""), Ok(""));
    for bad in ["a/b", "a\\b", "C:", "what?", "a\nb", &"x".repeat(81)] {
        assert!(check_label(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_label_that_says_daily_is_still_by_hand() {
    let kind = |path: &str, read_only| Snapshot::new(found(300, path, read_only), TOP).kind;
    assert_eq!(
        kind("top/Snapshots/2026-12-30 18.05 Daily", true),
        Kind::ByHand
    );
    assert_eq!(
        kind("top/Snapshots/Daily/2026-12-30 18.05", true),
        Kind::Daily
    );
    for other in ["mine", "2026-12-30 18.05 mine"] {
        let path = format!("top/Snapshots/Daily/{other}");
        assert_eq!(kind(&path, true), Kind::ByHand);
    }
    assert_eq!(
        kind("top/Snapshots/2026-12-30 18.05 Copy of x", false),
        Kind::Copy
    );
}

#[test]
fn the_first_windows_always_stays() {
    // Its folder is not the reason here: nothing is inside it.
    let mut all = [
        found(TOP, "top", false),
        found(301, "elsewhere/Copy of a", false),
    ]
    .map(|f| Snapshot::new(f, 301));
    lock(&mut all, true);
    assert!(all[0].locked.is_some());
}

/// The ids that can be deleted, while `running` runs.
fn free(running: u64, runs_normal: bool) -> Vec<u64> {
    let mut all: Vec<_> = [
        found(TOP, "top", false),
        found(300, "top/Snapshots/2026-12-28 10.00 a", true),
        found(301, "top/Snapshots/2026-12-29 10.00 Copy of a", false),
        found(
            302,
            "top/Snapshots/2026-12-29 10.00 Copy of a/Snapshots/2026-12-29 11.00 b",
            true,
        ),
        found(303, "top/Snapshots/2026-12-30 10.00 Copy of a", false),
    ]
    .into_iter()
    .map(|f| Snapshot::new(f, running))
    .collect();
    lock(&mut all, runs_normal);
    all.iter()
        .filter(|s| s.locked.is_none())
        .map(|s| s.id)
        .collect()
}

#[test]
fn never_deletes_what_runs_or_starts() {
    assert_eq!(free(TOP, true), [300, 302, 303]);
    // The copy 303 may be the one that starts by default here.
    assert_eq!(free(301, false), [300, 302]);
    assert_eq!(free(303, true), [300, 302]);
}

#[test]
fn a_neighbour_is_not_inside() {
    let mut all = vec![
        Snapshot::new(found(301, "top/Snapshots/copy", false), TOP),
        Snapshot::new(found(303, "top/Snapshots/copy 2", false), TOP),
    ];
    lock(&mut all, true);
    // "copy 2" is beside "copy", not in it.
    assert!(all.iter().all(|s| s.locked.is_none()));
}

#[test]
fn the_running_one_is_first_then_the_newest() {
    let mut all: Vec<_> = [
        found(300, "top/Snapshots/2026-12-28 10.00 a", true),
        found(TOP, "top", false),
        found(301, "top/Snapshots/2026-12-29 10.00 b", true),
        found(302, "top/Snapshots/2026-12-27 10.00 Copy of a", false),
    ]
    .into_iter()
    .map(|f| Snapshot::new(f, 302))
    .collect();
    sort(&mut all);
    assert_eq!(
        all.iter().map(|s| s.id).collect::<Vec<_>>(),
        [302, TOP, 301, 300]
    );
    assert!(stamp("2026-12-28 10.00") < stamp("2026-12-29 09.00"));
}

#[test]
fn a_snapshot_inside_the_running_copy_shows_once() {
    let copy = "top/Snapshots/2026-12-29 10.00 Copy of a";
    let old = "Snapshots/2026-12-30 10.00 Old way";
    let all = once(vec![
        found(301, copy, false),
        found(268, &format!("{copy}/{old}"), true),
        found(268, &format!("C:/{old}"), true),
    ]);
    assert_eq!(all.iter().map(|f| f.id).collect::<Vec<_>>(), [301, 268]);
}

/// Daily ones of these days of December, and one by hand of the first day.
fn december(days: &[u16]) -> Vec<Snapshot> {
    let daily = days.iter().map(|day| {
        found(
            300 + u64::from(*day),
            &format!("top/Snapshots/Daily/2026-12-{day:02} 09.00"),
            true,
        )
    });
    let hand = found(299, "top/Snapshots/2026-12-01 08.00 Daily", true);
    let mut all: Vec<_> = daily.chain([hand]).map(|f| Snapshot::new(f, TOP)).collect();
    lock(&mut all, true);
    all
}

#[test]
fn one_a_day() {
    let all = december(&[28, 29]);
    let daily = |now, free| daily(&all, true, stamp(now), free);
    assert_eq!(daily("2026-12-30 00.00", ROOM), Daily::Take);
    assert_eq!(daily("2026-12-29 23.59", ROOM), Daily::Done);
    // The one by hand of that day does not count.
    assert_eq!(daily("2026-12-01 23.59", ROOM), Daily::Take);
    assert_eq!(daily("2026-12-30 00.00", ROOM - 1), Daily::DiskFull);
}

#[test]
fn the_daily_run_does_nothing_in_a_snapshot() {
    let all = december(&[28, 29]);
    for free in [ROOM, ROOM - 1] {
        assert_eq!(
            daily(&all, false, stamp("2026-12-30 00.00"), free),
            Daily::NotNormal
        );
    }
}

/// As the versions before the weekly ones: only a number of days.
fn days(daily: u32) -> Keep {
    keep(daily, 0, 0)
}

fn keep(daily: u32, weekly: u32, monthly: u32) -> Keep {
    Keep {
        daily,
        weekly,
        monthly,
    }
}

#[test]
fn a_low_number_costs_two_a_day() {
    let dates: Vec<u16> = (1..=30).collect();
    let mut all = december(&dates);
    let ids = |all: &[Snapshot]| {
        too_old(all, days(7))
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&all), [301, 302]);
    // One that can't go does not hold up the next ones.
    all[0].locked = Some("");
    assert_eq!(ids(&all), [302, 303]);
}

#[test]
fn only_the_oldest_daily_ones_go() {
    let old = |dates: &[u16], keep| {
        too_old(&december(dates), days(keep))
            .iter()
            .map(|s| s.id - 300)
            .collect::<Vec<_>>()
    };
    assert_eq!(old(&[20, 21, 22, 23, 24, 25, 26], 7), [0; 0]);
    assert_eq!(old(&[27, 20, 21, 22, 23, 24, 25, 26, 19], 7), [19, 20]);
    // Even with a broken setting, the newest stays.
    assert_eq!(old(&[20, 21], 0), [20]);
}

#[test]
fn a_wrong_clock_does_not_push_out_newer_ones() {
    let mut all = december(&[28, 29]);
    all.push(Snapshot::new(
        found(310, "top/Snapshots/Daily/2031-01-01 09.00", true),
        TOP,
    ));
    let old: Vec<_> = too_old(&all, days(2)).iter().map(|s| s.id).collect();
    assert_eq!(old, [310]);
}

#[test]
fn the_daily_run_leaves_what_can_not_go() {
    let mut all = december(&[20, 21, 22]);
    all[0].running = true;
    lock(&mut all, true);
    let old: Vec<_> = too_old(&all, days(1)).iter().map(|s| s.id - 300).collect();
    assert_eq!(old, [21]);
}

#[test]
fn the_daily_run_finishes_a_deletion() {
    let mut all = december(&[29]);
    let mut half = found(400, "top/Snapshots/2026-12-05 10.00 x", false);
    half.half_deleted = true;
    all.push(Snapshot::new(half, TOP));
    lock(&mut all, false);
    // A full disk keeps all daily ones, and still finishes this one.
    let old: Vec<_> = too_old(&all, days(u32::MAX)).iter().map(|s| s.id).collect();
    assert_eq!(old, [400]);
}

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

#[test]
fn only_our_own_snapshots_lose_their_big_files() {
    let own = |path: &str, read_only| is_our_own(&Snapshot::new(found(300, path, read_only), TOP));
    assert!(own("top/Snapshots/Daily/2026-12-30 18.05", true));
    assert!(own("top/Snapshots/2026-12-30 18.05 Before", true));
    assert!(!own("top/Snapshots/2026-12-30 18.05 Before", false));
    assert!(!own("top/Snapshots/before-the-update", true));
    let mut other = found(300, "top/Snapshots/2026-12-30 18.05", true);
    other.ours = false;
    assert!(!is_our_own(&Snapshot::new(other, TOP)));
    let runs = Snapshot::new(found(300, "top/Snapshots/2026-12-30 18.05", true), 300);
    assert!(!is_our_own(&runs));
}

#[test]
fn only_our_own_task_counts() {
    const PROGRAM: &str = r"C:\Program Files\Windows on btrfs\wob-snapshot.exe";
    let task = |user: &str, program: &str, more: &str| {
        format!(
            "<Task>{more}<Principals><Principal id=\"System\">\r\n<UserId>{user}</UserId></Principal></Principals>\
             <Actions><Exec><Command>{program}</Command>\r\n<Arguments>daily</Arguments></Exec></Actions></Task>"
        )
    };
    let bob = "S-1-5-21-1-2-3-1001";
    let small = PROGRAM.to_lowercase();
    assert!(is_our_task(&task("S-1-5-18", &small, ""), PROGRAM));
    assert!(!is_our_task(&task(bob, PROGRAM, ""), PROGRAM));
    assert!(!is_our_task(&task("S-1-5-18", "cmd.exe", ""), PROGRAM));
    let off = "<Settings><Enabled>false</Enabled></Settings>";
    assert!(!is_our_task(&task("S-1-5-18", PROGRAM, off), PROGRAM));
    let fake = "<Principals><UserId>S-1-5-18</UserId></Principals>";
    for hidden in [
        format!("<Data>{fake}</Data>"),
        format!("<!--{fake}-->"),
        fake.into(),
    ] {
        assert!(!is_our_task(&task(bob, PROGRAM, &hidden), PROGRAM));
    }
    assert!(!is_our_task("", PROGRAM));
}
