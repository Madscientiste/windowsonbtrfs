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
