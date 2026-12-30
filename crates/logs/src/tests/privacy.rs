use super::*;
use crate::privacy::Private;

fn private() -> Private {
    let mut private = Private::default();
    private.add("MARIE-LAPTOP.home.lan");
    private.learn(&[event(
        "13:00:00",
        "User32",
        1074,
        &[("param2", "OLD-PC"), ("param7", "OLD-PC\\Marie Dupont")],
    )]);
    private.add("al");
    private
}

#[test]
fn names_go_whatever_their_case() {
    let private = private();
    assert_eq!(private.clean("Sync of marie dupont"), "Sync of (name)");
    assert_eq!(
        private.clean("marie-laptop, MARIE-LAPTOP.home.lan"),
        "(name), (name)"
    );
    assert_eq!(private.clean("Old-PC_backup"), "(name)_backup");
    assert_eq!(private.clean("El\u{e8}ve-OLD-PC"), "El\u{e8}ve-(name)");
}

#[test]
fn a_short_name_does_not_break_other_words() {
    assert_eq!(
        private().clean("al installs a normal driver"),
        "(name) installs a normal driver"
    );
}

#[test]
fn windows_own_accounts_are_no_names() {
    let mut private = Private::default();
    private.learn(&[event(
        "13:00:00",
        "User32",
        1074,
        &[("param7", "NT AUTHORITY\\SYSTEM")],
    )]);
    assert_eq!(private.clean("System Events"), "System Events");
    assert_eq!(
        private.clean("Local Security Authority"),
        "Local Security Authority"
    );
}

#[test]
fn addresses_accounts_and_keys_go() {
    for (text, clean) in [
        ("from 192.168.1.20:445, twice", "from (address), twice"),
        ("at fe80::1ff:fe23:4567:890a", "at (address)"),
        ("card 00-1A-2B-3C-4D-5E", "card (address)"),
        ("card 00:1a:2b:3c:4d:5e", "card (address)"),
        ("mail marie@example.org", "mail (mail)"),
        (
            "OneDrive S-1-5-21-1668211823-1758652092-718103500-1001",
            "OneDrive (account)",
        ),
        ("key ABCDE-12345-FGHIJ-67890-KLMNO", "key (key)"),
        (
            "key 111111-222222-333333-444444-555555-666666-777777-888888",
            "key (key)",
        ),
        ("id {6e3752d8-0e9d-4643-26a4-56f85b463167}", "id {(key)}"),
    ] {
        assert_eq!(private().clean(text), clean);
    }
}

#[test]
fn personal_paths_go_and_paths_of_windows_stay() {
    for text in [
        "file C:\\Users\\x\\My letters\\a b.txt",
        "file \\\\nas\\photos",
        "file /home/x/a",
        "file D:/music/a b",
    ] {
        assert_eq!(private().clean(text), "file (a path)", "{text}");
    }
    let own = "no \\Windows\\System32\\drivers\\btrfs.sys and C:\\Windows\\a.dll";
    assert_eq!(private().clean(own), own);
}

#[test]
fn normal_texts_stay_as_they_are() {
    for text in [
        "linking file 47, btrfs.sys, to ntoskrnl.exe",
        "2026-12 Cumulative Update for Windows 11 (KB5143899) (26100.3000)",
        "Package_for_RollupFix~31bf3856ad364e35~amd64~~26100.1.1",
        "27482d8+ 2026-12-30",
        "snapshot 257",
    ] {
        assert_eq!(private().clean(text), text);
    }
}

#[test]
fn an_account_in_the_name_of_a_service_goes() {
    let private = private();
    let text = "CDPUserSvc_S-1-5-21-1-2-3-1001, twice";
    assert_eq!(private.clean(text), "CDPUserSvc_(account), twice");
    assert_eq!(
        private.clean("(al_S-1-5-21-1-2-3-1001)"),
        "((name)_(account))"
    );
}

#[test]
fn a_version_of_a_driver_is_no_address() {
    for text in [
        "Intel - Display - 31.0.101.21",
        "Intel Driver Update (31.0.15.42)",
        "Definitions (Version 1.42.7.0)",
    ] {
        assert_eq!(private().clean(text), text);
    }
    for home in ["192.168.1.20", "10.0.0.5", "172.16.4.9", "169.254.1.1"] {
        let text = format!("Printer - {home}");
        assert_eq!(private().clean(&text), "Printer - (address)", "{home}");
    }
    assert_eq!(private().clean("from 31.0.101.21"), "from (address)");
}

#[test]
fn codes_that_change_the_screen_go() {
    let text =
        "a\u{1b}[31mb \u{9b}2Jc\u{7}\r\nd \u{202e}gnp.exe \u{2066}e \u{200e}\u{200f}\u{61c}f";
    assert_eq!(private().clean(text), "a [31mb 2Jc d gnp.exe e f");
}
