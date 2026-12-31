use super::*;

#[test]
fn nothing_starts_on_a_full_computer() {
    let repository = Repository::new();
    repository.write(".lab/big", &"x".repeat(3 << 20));
    let limit = |text: &str| repository.write(".lab/disk-limit", text);
    limit("1000 /tmp\n");
    let (code, text) = repository.wob(&["test", "other"]);
    assert_eq!(code, Some(0), "{text}");
    // `wob status` shows it later, without measuring again.
    let (_, status) = repository.wob(&["status", "--json"]);
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert!(status["disk"]["used_mb"].as_u64() >= Some(3), "{status}");

    limit("1000 /no/such/folder\n");
    let (code, text) = repository.wob(&["test", "other"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("the folder /no/such/folder"), "{text}");

    limit("1000 /tmp\n");
    let (code, text) = repository.start(&["test", "other"], &[("WOB_FREE_GB", "9999999")]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("a run needs 9999999 GB"), "{text}");
    assert!(!text.contains("started"), "{text}");

    repository.write(".lab/disk-limit", "0");
    repository.write("system/driver/driver.c", "good\n");
    for args in [["test", "other"], ["prove", "fix"], ["try", "-cdir"]] {
        let (code, text) = repository.wob(&args);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("over the limit of 0 GB"), "{text}");
    }
}

/// `prove` runs from a copy without Git, and must find them too.
#[test]
fn a_large_worktree_counts_in_every_command() {
    let repository = Repository::new();
    let beside = tempfile::tempdir().unwrap();
    let tree = beside.path().join("tree");
    repository.git(&["worktree", "add", "-q", tree.to_str().unwrap()]);
    let mut big = Command::new("fallocate");
    big.args(["-l", "1100M"]).arg(tree.join("big"));
    assert!(big.status().unwrap().success());
    repository.write(".lab/disk-limit", "1");
    repository.write("system/driver/driver.c", "good\n");
    for args in [["test", "other"], ["prove", "fix"]] {
        let (code, text) = repository.wob(&args);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains("over the limit of 1 GB"), "{text}");
    }
}

#[test]
fn status_shows_the_limit_and_the_last_size() {
    let repository = Repository::new();
    repository.write(".lab/disk-used", "2048\n");
    for (limit, shown) in [("120\n", Some(120)), (" \n", None)] {
        repository.write(".lab/disk-limit", limit);
        let (code, status) = repository.wob(&["status", "--json"]);
        assert_eq!(code, Some(0), "{status}");
        let status: serde_json::Value = serde_json::from_str(&status).unwrap();
        assert_eq!(status["disk"]["limit_gb"].as_u64(), shown, "{status}");
        assert_eq!(status["disk"]["used_mb"], 2048, "{status}");
    }
}
