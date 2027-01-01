use std::io::{Write, stdout};

use console::measure_text_width;

use super::theme::{Theme, wrap};

const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Build",
        &[
            ("wob build driver", "Build the Windows btrfs driver"),
            (
                "wob build bootloader",
                "Build the boot loader and boot menu",
            ),
            ("wob build installer", "Build the installer USB image"),
        ],
    ),
    (
        "Test",
        &[
            ("wob test", "List all tests by layer"),
            ("wob test --layer quick", "Run the fast tests without a VM"),
            ("wob test boot --mine", "Run one test on your own files"),
            (
                "wob test --layer features --jobs 3",
                "Run a layer in parallel",
            ),
        ],
    ),
    (
        "Prove",
        &[
            (
                "wob prove NAME --ntfs",
                "Compare old driver, your driver, and NTFS",
            ),
            (
                "wob try -c 'Get-Volume'",
                "Run PowerShell in a throwaway VM",
            ),
        ],
    ),
    (
        "Send",
        &[("wob pr setup", "Get your branch ready for a pull request")],
    ),
    (
        "Look",
        &[
            ("wob status", "VMs running now, lab space, and last 10 runs"),
            ("wob vm list", "List the test VMs on this computer"),
            ("wob setup", "Check that this computer can build and test"),
        ],
    ),
];

/// Renders the welcome and `--help` screen grouped by goal.
pub fn render(theme: &Theme) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        format!(
            "  {}  {}",
            theme.accent_bold("wob"),
            theme.dim("Set up, build, and test Windows on btrfs")
        ),
    ];
    let wide = theme.width >= 82;
    let cmd_col = 36;
    for (title, rows) in GROUPS {
        lines.push(String::new());
        lines.push(format!("  {}", theme.accent_bold(title)));
        lines.push(format!("  {}", theme.rule(0)));
        for (cmd, about) in *rows {
            if wide && measure_text_width(cmd) < cmd_col {
                let gap = " ".repeat(cmd_col - measure_text_width(cmd));
                let desc_w = theme.line_width().saturating_sub(2 + cmd_col + 2);
                let wrapped = wrap(about, desc_w);
                lines.push(format!(
                    "    {}{gap}  {}",
                    theme.bold(cmd),
                    theme.dim(&wrapped[0])
                ));
                let cont = " ".repeat(4 + cmd_col + 2);
                lines.extend(
                    wrapped[1..]
                        .iter()
                        .map(|part| format!("{cont}{}", theme.dim(part))),
                );
            } else {
                lines.push(format!("    {}", theme.bold(cmd)));
                let desc_w = theme.line_width().saturating_sub(4);
                lines.extend(
                    wrap(about, desc_w)
                        .into_iter()
                        .map(|part| format!("      {}", theme.dim(&part))),
                );
            }
        }
    }
    lines.push(String::new());
    lines.push(format!("  {}", theme.rule(0)));
    lines.push(String::new());
    lines.extend(theme.kv_prose(
        "  ",
        "Flags",
        6,
        "--json for scripts, wob <command> --help for options",
    ));
    lines.extend(theme.kv_prose("  ", "Exits", 6, "0 passed, 1 failed, 2 could not run"));
    lines
}

pub fn print(is_terminal: bool) {
    let theme = if is_terminal {
        Theme::for_terminal()
    } else {
        Theme::new(80, false)
    };
    // A program such as `head` can stop reading.
    let _ = writeln!(stdout().lock(), "{}", render(&theme).join("\n"));
}
