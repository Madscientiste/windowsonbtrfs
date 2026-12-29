use std::{
    fs::{self, OpenOptions},
    io::ErrorKind,
};

use crate::event::Check;

pub const START_DOCKER: &str = "sudo systemctl start docker, and add yourself to the docker group";

/// A program the lab uses, and the package that has it on Arch and on Ubuntu.
struct Tool {
    program: &'static str,
    arch: &'static str,
    ubuntu: &'static str,
}

const fn tool(program: &'static str, arch: &'static str, ubuntu: &'static str) -> Tool {
    Tool {
        program,
        arch,
        ubuntu,
    }
}

const TOOLS: &[Tool] = &[
    tool("qemu-system-x86_64", "qemu-desktop", "qemu-system-x86"),
    tool("qemu-img", "qemu-img", "qemu-utils"),
    tool("swtpm", "swtpm", "swtpm"),
    tool("xorriso", "libisoburn", "xorriso"),
    tool("genisoimage", "cdrtools", "genisoimage"),
    tool("mcopy", "mtools", "mtools"),
    tool("wimlib-imagex", "wimlib", "wimtools"),
    tool("cabextract", "cabextract", "cabextract"),
    tool("sgdisk", "gptfdisk", "gdisk"),
    tool("jq", "jq", "jq"),
    tool("curl", "curl", "curl"),
    tool("python3", "python", "python3"),
    tool("cmake", "cmake", "cmake"),
    tool("ninja", "ninja", "ninja-build"),
    tool(
        "x86_64-w64-mingw32-gcc",
        "mingw-w64-gcc",
        "gcc-mingw-w64-x86-64",
    ),
    tool(
        "x86_64-w64-mingw32-g++",
        "mingw-w64-gcc",
        "g++-mingw-w64-x86-64",
    ),
];

const FIRMWARE: &[&str] = &[
    "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
    "/usr/share/OVMF/OVMF_CODE_4M.fd",
];

pub fn checks() -> Vec<Check> {
    vec![kvm(), tools(), uv()]
}

fn kvm() -> Check {
    match OpenOptions::new().read(true).write(true).open("/dev/kvm") {
        Ok(_) => Check::ok("Virtualization", "KVM works"),
        Err(error) if error.kind() == ErrorKind::PermissionDenied => Check::failed(
            "Virtualization",
            "your user can't use KVM",
            "sudo usermod -aG kvm $USER, then log in again",
        ),
        Err(_) => Check::failed(
            "Virtualization",
            "there is no KVM",
            "turn on virtualization (Intel VT-x or AMD-V) in the firmware settings",
        ),
    }
}

/// Apart from the list of packages: Ubuntu only has one for it from 26.10 on.
fn uv() -> Check {
    match which::which("uvx") {
        Ok(_) => Check::ok("uv", "installed"),
        Err(_) => Check::failed(
            "uv",
            "not installed",
            "https://docs.astral.sh/uv/getting-started/installation/",
        ),
    }
}

fn tools() -> Check {
    let on_arch = fs::read_to_string("/etc/os-release").is_ok_and(|text| {
        text.lines()
            .any(|line| matches!(line, "ID=arch" | "ID_LIKE=arch"))
    });
    let package = |tool: &Tool| if on_arch { tool.arch } else { tool.ubuntu };

    let mut missing: Vec<_> = TOOLS
        .iter()
        .filter(|tool| which::which(tool.program).is_err())
        .map(package)
        .collect();
    if !FIRMWARE
        .iter()
        .any(|path| fs::exists(path).unwrap_or(false))
    {
        missing.push(if on_arch { "edk2-ovmf" } else { "ovmf" });
    }
    missing.dedup();
    if missing.is_empty() {
        return Check::ok("Lab tools", format!("all {} are here", TOOLS.len() + 1));
    }
    let install = if on_arch {
        "sudo pacman -S --needed"
    } else {
        "sudo apt-get install"
    };
    Check::failed(
        "Lab tools",
        format!("{} missing", missing.len()),
        format!("{install} {}", missing.join(" ")),
    )
}
