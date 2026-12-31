//! Who may make a release, and where it is.

/// The public key of the maintainer, as minisign writes it. While it is empty, there are no updates.
pub const KEY: &str = match option_env!("WOB_UPDATE_TEST_KEY") {
    Some(test) => test,
    None => "RWQT7yo31f7BK/c3KaaEXimhVsr2yehJDTa2Kf2tJ5D1/Ia3XjFvm+uu",
};

/// Only a build for a test has these two. It asks a server on the same computer.
pub const TEST_SERVER: Option<&str> = option_env!("WOB_UPDATE_TEST_SERVER");

/// The version of this program and of those beside it, from the tag of the release. A build of a developer has none.
pub const VERSION: Option<&str> = option_env!("WOB_VERSION");
