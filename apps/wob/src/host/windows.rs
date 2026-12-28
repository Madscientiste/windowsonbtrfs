use std::process::Command;

use crate::event::Check;

pub const START_DOCKER: &str = "start Docker Desktop";

pub fn checks() -> Vec<Check> {
    vec![wsl()]
}

fn wsl() -> Check {
    let has_kvm = Command::new("wsl.exe")
        .args(["-e", "test", "-w", "/dev/kvm"])
        .status();
    match has_kvm {
        Ok(status) if status.success() => Check::ok("Virtualization", "WSL 2 has KVM"),
        Ok(_) => Check::failed(
            "Virtualization",
            "WSL 2 has no KVM",
            "use Windows 11, and set nestedVirtualization=true under [wsl2] in %UserProfile%\\.wslconfig",
        ),
        Err(_) => Check::failed("Virtualization", "WSL 2 is not installed", "wsl --install"),
    }
}
