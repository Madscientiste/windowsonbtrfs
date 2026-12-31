//! Puts WoB Manager on a Windows on btrfs, and removes it again. README.md says what the arguments do.
#![windows_subsystem = "windows"]

#[cfg(windows)]
mod setup;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let quiet = has("--quiet");
    let done = if has("--remove") {
        setup::remove(quiet)
    } else if has("--register") {
        setup::register()
    } else {
        setup::install(quiet)
    };
    let Err(error) = done else {
        return std::process::ExitCode::SUCCESS;
    };
    eprintln!("error: {error:#}");
    if !quiet && !has("--register") {
        windows::tell(&format!("{error:#}."));
    }
    std::process::ExitCode::FAILURE
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this program only runs in Windows");
}
