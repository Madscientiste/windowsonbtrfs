//! Puts WoB Manager on a Windows on btrfs, and removes it again. README.md says what the arguments do.
#![windows_subsystem = "windows"]

#[cfg(windows)]
mod setup;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let safe = windows::libraries_from_system32();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut words: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
    words.retain(|word| word != "--quiet");
    let words = words.join(" ");
    let quiet = args.iter().any(|arg| arg == "--quiet");
    let done = safe.and_then(|()| match words.as_str() {
        "" => setup::install(quiet),
        "--remove" => setup::remove(quiet),
        "--register" => setup::register(),
        // Somebody who tries "/?" or "--uninstall" wants no setup.
        _ => anyhow::bail!("This program does not know \"{words}\". Nothing changed"),
    });
    let Err(error) = done else {
        return std::process::ExitCode::SUCCESS;
    };
    eprintln!("error: {error:#}");
    if !quiet && words != "--register" {
        windows::tell(&format!("{error:#}."));
    }
    std::process::ExitCode::FAILURE
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this program only runs in Windows");
}
