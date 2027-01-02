use super::*;

/// Made once with tests/update/sign.py. Both secret keys are gone.
const KEY: &str = "RWRsYWItdGVzdMw+DWDJ9VDuNZkTynovAiLzmMwbqlHajAUeo1lVRF8F";
const OTHER_KEY: &str = "RWRsYWItdGVzdEgGscFvfZvR6KizYOk4ru4iz0eMtwvz/GNHXqryFn3o";
const GOOD_SIGNATURE: &str = "untrusted comment: a test
RURsYWItdGVzdBAfuUiLYr0niswnO2CMTrqnPubBOzn4eGBufcqytrXMQqbiZMRl1Ff1m1lycn98i/DfRtKVQGTPgLnvnza5oAY=
trusted comment: a test
yL5j506vzDZxoBeyz2P0TJU0AO0Q89fpu8NE7HfN5FqTLrFjpMv282/EQpQGK5F8YNG3TXsRmy7vVuNY+Ss1CA==
";
/// Made once with minisign 2.0.1 itself, as docs/signing.md says. This secret key is gone too.
const REAL_KEY: &str = "RWTWrK1rKyFkIjrTkFQVvy3zLy6Pi0mIYeyIB22X2w+Wla3wQ2h+c/I2";
const REAL_SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUTWrK1rKyFkIsY0gWSRpy0YxwUsVdrcy54lOFyncH20sB604ugxVHWTPwQsQ0GVjcJY/JbVqE8OYvWyVon6JJU9QGMdXMUWowM=
trusted comment: timestamp:1798731085	file:update.json	hashed
q8vQMZ4H/3qXrWrnq/6JoG8mq7OG6GE5rHF56BIGviXZwZ9S0983da2ycAzwsyPq6Mz7A9B+wkqr+JKtZeeJDg==
";
const GOOD_NOTE: &str = r#"{"product":"Windows on btrfs","version":"0.2.0","changes":["Copying small files is faster."],"driver_needs":1,"files":[{"name":"wob-update.exe","size":4,"sha256":"00"},{"name":"btrfs.sys","size":1,"sha256":"00"},{"name":"wob-manager.exe","size":2,"sha256":"00"},{"name":"wob-setup.exe","size":5,"sha256":"00"},{"name":"wob-snapshot.exe","size":3,"sha256":"00"}]}"#;

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn a_version_has_three_numbers() {
    assert!(version("0.10.0") > version("0.9.9"));
    for bad in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1.2.x",
        "01.2.3",
        "+1.2.3",
        "1.2.3-rc1",
        "v1.2.3",
        "1.2.99999999999",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad}");
    }
}

#[test]
fn only_a_right_signature_counts() {
    let read = |note: &str, signature: &str, key: &str| {
        Release::read(note.as_bytes(), signature, key, version("0.2.0"))
    };
    let good = read(GOOD_NOTE, GOOD_SIGNATURE, KEY).unwrap();
    assert_eq!((good.version, good.size), (version("0.2.0"), 15));
    assert_eq!(good.changes, ["Copying small files is faster."]);

    assert!(read(GOOD_NOTE, REAL_SIGNATURE, REAL_KEY).is_ok());
    assert!(read(GOOD_NOTE, REAL_SIGNATURE, KEY).is_err());

    assert!(read(GOOD_NOTE, GOOD_SIGNATURE, OTHER_KEY).is_err());
    assert!(read(GOOD_NOTE, GOOD_SIGNATURE, "").is_err());
    assert!(read(GOOD_NOTE, "", KEY).is_err());
    assert!(read(&GOOD_NOTE.replace("faster", "slower"), GOOD_SIGNATURE, KEY).is_err());
    assert!(read(&GOOD_NOTE[..GOOD_NOTE.len() - 1], GOOD_SIGNATURE, KEY).is_err());
    assert!(read(GOOD_NOTE, &GOOD_SIGNATURE.replace("a test", "a text"), KEY).is_err());
}

#[test]
fn the_key_of_the_maintainer_can_be_read() {
    assert!(PublicKey::from_base64(crate::key::KEY).is_ok());
}

#[test]
fn an_old_note_on_a_new_page_does_not_count() {
    let asked = version("0.3.0");
    assert!(Release::read(GOOD_NOTE.as_bytes(), GOOD_SIGNATURE, KEY, asked).is_err());
}

#[test]
fn a_release_has_each_of_our_files_once() {
    let parse = |note: &str| Release::parse(note.as_bytes(), version("0.2.0"));
    assert!(parse(GOOD_NOTE).is_ok());
    assert_eq!(parse(GOOD_NOTE).unwrap().loader_sums(), "");
    let more = GOOD_NOTE.replace(
        "\"files\":[",
        r#""later":1,"files":[{"name":"later.exe","size":7,"sha256":"00"},{"name":"loader.efi","size":9,"sha256":"22"},{"name":"btrfs.efi","size":8,"sha256":"11"},"#,
    );
    let more = parse(&more).unwrap();
    assert_eq!(more.size, 32);
    assert_eq!(more.loader_sums(), "11  btrfs.efi\n22  loader.efi\n");
    for (from, to) in [
        ("on btrfs", "on ext4"),
        ("btrfs.sys", "BTRFS.SYS"),
        ("btrfs.sys", r"..\\btrfs.sys"),
        ("btrfs.sys", "wob-update.exe"),
        ("\"size\":1", "\"size\":100000001"),
        ("\"size\":1", "\"size\":-1"),
    ] {
        assert!(parse(&GOOD_NOTE.replace(from, to)).is_err(), "{to}");
    }
}

#[test]
fn the_later_programs_count_when_a_release_has_them() {
    let later = r#""files":[{"name":"wob-resize.exe","size":9,"sha256":"22"},{"name":"wob-logs.exe","size":8,"sha256":"11"},"#;
    let note = GOOD_NOTE.replace("\"files\":[", later);
    let release = Release::parse(note.as_bytes(), version("0.2.0")).unwrap();
    let names: Vec<_> = release.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names[1..3], ["wob-logs.exe", "wob-manager.exe"]);
    assert_eq!((names.len(), release.size), (7, 32));
    assert_eq!(release.loader_sums(), "");
}

#[test]
fn a_changed_or_cut_file_does_not_count() {
    let file = File {
        name: "btrfs.sys".into(),
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
    };
    assert!(file.check(b"abc").is_ok());
    for bad in [&b"abd"[..], b"ab", b"abcd", b""] {
        assert!(file.check(bad).is_err());
    }
}

#[test]
fn finds_the_newer_ones_on_the_list() {
    let page = |tag: &str, draft: bool, assets: &str| {
        format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":true,"assets":[{assets}]}}"#)
    };
    let both = r#"{"name":"update.json"},{"name":"update.json.minisig"}"#;
    let pages = [
        page("v0.2.0", false, both),
        page("v0.10.0", false, both),
        page("v0.1.0", false, both),
        page("v0.0.9", false, both),
        page("v0.3.0", true, both),
        page("v0.4.0", false, r#"{"name":"update.json"}"#),
        page("nightly", false, both),
        page("v0.5.0/../x", false, both),
    ];
    let pages = format!("[{}]", pages.join(","));
    let found = list(pages.as_bytes(), version("0.1.0")).unwrap();
    assert_eq!(
        found,
        [version("0.10.0"), version("0.2.0"), version("0.1.0")]
    );
    assert!(list(b"<html>", version("0.1.0")).is_err());
}

#[test]
fn an_older_driver_under_new_programs_is_found() {
    let release = Release::parse(GOOD_NOTE.as_bytes(), version("0.2.0")).unwrap();
    for (programs, driver, new) in [
        ("0.1.0", Some("00"), true),
        ("0.1.0", None, true),
        ("0.2.0", Some("11"), true),
        ("0.2.0", Some("00"), false),
        ("0.2.0", None, false),
        ("0.3.0", Some("11"), false),
    ] {
        assert_eq!(
            release.is_new(version(programs), driver),
            new,
            "{programs} {driver:?}"
        );
    }
}

#[test]
fn a_driver_of_someone_else_needs_test_mode() {
    let says = [Some(true), Some(false), None];
    for (secure_boot, test_mode) in says.into_iter().flat_map(|s| says.map(|t| (s, t))) {
        assert!(accepted(true, secure_boot, test_mode).is_ok());
        assert_eq!(
            accepted(false, secure_boot, test_mode).is_ok(),
            (secure_boot, test_mode) == (Some(false), Some(true)),
            "Secure Boot {secure_boot:?}, test mode {test_mode:?}"
        );
    }
}
