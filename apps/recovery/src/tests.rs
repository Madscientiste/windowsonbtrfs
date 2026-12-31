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
    let kind = |path, read_only| Snapshot::new(found(300, path, read_only), TOP).kind;
    assert_eq!(
        kind("top/Snapshots/2026-12-30 18.05 Daily", true),
        Kind::ByHand
    );
    assert_eq!(
        kind("top/Snapshots/Daily/2026-12-30 18.05", true),
        Kind::Daily
    );
    assert_eq!(kind("top/Snapshots/Daily/mine", true), Kind::ByHand);
    assert_eq!(
        kind("top/Snapshots/2026-12-30 18.05 Copy of x", false),
        Kind::Copy
    );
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
    assert_eq!(daily(&all, stamp("2026-12-30 00.00"), ROOM), Daily::Take);
    assert_eq!(daily(&all, stamp("2026-12-29 23.59"), ROOM), Daily::Done);
    // The one by hand of that day does not count.
    assert_eq!(daily(&all, stamp("2026-12-01 23.59"), ROOM), Daily::Take);
    assert_eq!(
        daily(&all, stamp("2026-12-30 00.00"), ROOM - 1),
        Daily::DiskFull
    );
}

#[test]
fn only_the_oldest_daily_ones_go() {
    let old = |days: &[u16], keep| {
        too_old(&december(days), keep)
            .iter()
            .map(|s| s.id - 300)
            .collect::<Vec<_>>()
    };
    assert_eq!(old(&[20, 21, 22, 23, 24, 25, 26], 7), [0; 0]);
    assert_eq!(old(&[27, 20, 21, 22, 23, 24, 25, 26, 19], 7), [20, 19]);
    // Even with a broken setting, the newest stays.
    assert_eq!(old(&[20, 21], 0), [20]);
}

#[test]
fn the_daily_run_finishes_a_deletion() {
    let mut all = december(&[29]);
    let mut half = found(400, "top/Snapshots/2026-12-05 10.00 x", false);
    half.half_deleted = true;
    all.push(Snapshot::new(half, TOP));
    lock(&mut all, false);
    assert_eq!(
        too_old(&all, 7).iter().map(|s| s.id).collect::<Vec<_>>(),
        [400]
    );
}
