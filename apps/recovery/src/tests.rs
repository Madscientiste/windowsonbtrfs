use super::*;

#[test]
fn a_time_is_written_as_the_boot_menu_reads_it() {
    let stamp = Stamp {
        year: 2026,
        month: 1,
        day: 5,
        hour: 9,
        minute: 30,
    };
    assert_eq!(stamp.to_string(), "2026-01-05 09.30");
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
