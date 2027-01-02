use std::{io::pipe, process::Command};

#[test]
fn a_reader_that_went_away_does_not_stop_the_program() {
    for args in [&["--json", "show", "C:"][..], &["show", "C:"]] {
        let (reader, writer) = pipe().unwrap();
        drop(reader);
        let status = Command::new(env!("CARGO_BIN_EXE_wob-resize"))
            .args(args)
            .stdout(writer.try_clone().unwrap())
            .stderr(writer)
            .status()
            .unwrap();
        // A crash gives 101. On Linux, it only says that it needs Windows, and gives 1.
        assert_eq!(status.code(), Some(1));
    }
}
