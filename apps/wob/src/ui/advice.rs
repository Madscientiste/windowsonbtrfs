//! What is wrong, and what to do about it.

use console::{Color, measure_text_width};

use super::theme::{Badge, Theme, wrap};
use crate::event::{Check, Status};

pub fn check_block(theme: &Theme, c: &Check) -> Vec<String> {
    let b = match c.status {
        Status::Ok => Badge::Ok,
        Status::Warning => Badge::Warn,
        Status::Failed => Badge::Fail,
    };
    let name_w: usize = if theme.width < 72 { 14 } else { 16 };
    let gap = " ".repeat(name_w.saturating_sub(measure_text_width(c.name)));
    let detail_w = theme.line_width().saturating_sub(8 + name_w + 2);
    let wrapped = wrap(&c.detail, detail_w);
    let mut lines = vec![format!(
        "  {}  {}{gap}  {}",
        theme.badge(b),
        theme.bold(c.name),
        theme.dim(&wrapped[0])
    )];
    let cont = " ".repeat(10 + name_w + 2);
    for part in &wrapped[1..] {
        lines.push(format!("{cont}{}", theme.dim(part)));
    }
    if let Some(fix) = &c.fix {
        let fix_w = theme.line_width().saturating_sub(13);
        let wrapped = wrap(fix, fix_w);
        lines.push(format!("          {}  {}", theme.accent("fix"), wrapped[0]));
        for part in &wrapped[1..] {
            lines.push(format!("               {part}"));
        }
    }
    lines
}

pub fn error_block(theme: &Theme, message: &str) -> Vec<String> {
    let rail = theme.rail(Some(Color::Red));
    let head_w = theme.line_width().saturating_sub(8);
    let wrapped = wrap(message, head_w);
    let mut lines = vec![
        String::new(),
        format!(
            "  {}  {}",
            theme.badge(Badge::Fail),
            theme.bold(&wrapped[0])
        ),
    ];
    let hint = error_hint(message);
    for part in &wrapped[1..] {
        if hint.is_some() {
            lines.push(format!("  {rail}       {}", theme.bold(part)));
        } else {
            lines.push(format!("          {}", theme.bold(part)));
        }
    }
    if let Some(hint) = hint {
        lines.push(format!("  {rail}"));
        lines.push(theme.kv_line(&format!("  {rail}  "), "next", 4, hint, true));
        lines.push(format!("  {}", theme.fg("╰─", Color::Red)));
    }
    lines
}

fn error_hint(message: &str) -> Option<&'static str> {
    if message.contains("no test named") {
        Some("cargo wob test")
    } else if message.contains("no VM named") {
        Some("cargo wob vm list")
    } else if message.contains("over the limit") || message.contains("free on the disk") {
        Some("cargo wob status")
    } else if message.contains("nothing to prove") {
        Some("change system/driver or system/bootloader, then run cargo wob prove again")
    } else if message.contains("not in the Windows on btrfs repository") {
        Some("cd into a checkout of windows-on-btrfs")
    } else if message.contains("not in your branch") {
        Some("git log --oneline -n 10")
    } else if message.contains("Windows did not run the driver") {
        Some("cargo wob test NAME --mine")
    } else {
        None
    }
}
