use console::{Color, measure_text_width, truncate_str};

use super::theme::{Badge, Theme, duration, sanitize};
use crate::commands::status::{Entry, RunState, StatusReport};

/// Renders `wob status` for a terminal.
pub fn render(theme: &Theme, status: &StatusReport) -> Vec<String> {
    let mut lines = Vec::new();
    render_lanes(theme, status, &mut lines);
    render_disk(theme, status, &mut lines);
    render_storage(theme, status, &mut lines);
    render_runs(theme, status, &mut lines);
    lines
}

/// Renders compact plain output of `wob status` for logs and pipes.
pub fn render_plain(status: &StatusReport) -> Vec<String> {
    let mut lines = vec![format!(
        "lanes: {} of {} used, {} waiting",
        status.lanes_used,
        status.lanes_limit,
        status.waiting.len()
    )];
    for slot in &status.running {
        lines.push(format!(
            "  running: {} (pid {})",
            sanitize(&slot.task),
            slot.pid
        ));
    }
    for slot in &status.waiting {
        lines.push(format!("  waiting: {}", sanitize(&slot.task)));
    }
    lines.push(format!("disk: {}", disk_summary(status)));
    lines.push(format!(
        "storage: {} VMs, {} wob builds",
        status.vms.len(),
        status.builds.len()
    ));
    for run in &status.runs {
        let word = match run.state {
            RunState::Pass => "PASS",
            RunState::Fail => "FAIL",
            RunState::NoResult => "NO RESULT",
            RunState::Running => "LIVE",
            RunState::Unknown => "UNKNOWN",
        };
        let dur = if run.state == RunState::Unknown && run.seconds == 0 {
            age(run.age_secs)
        } else {
            format!("{}, {}", duration(run.seconds), age(run.age_secs))
        };
        lines.push(format!("  {word}  {} ({dur})", run.task));
    }
    lines
}

fn render_lanes(theme: &Theme, status: &StatusReport, lines: &mut Vec<String>) {
    let summary = format!(
        "{} of {} VM places used",
        status.lanes_used, status.lanes_limit
    );
    lines.extend(theme.heading("Running", &summary));
    if status.running.is_empty() && status.waiting.is_empty() {
        lines.push(format!(
            "    {}  {}",
            theme.badge(Badge::Ok),
            theme.dim("idle, nobody waiting")
        ));
        return;
    }
    for slot in &status.running {
        let left = format!(
            "  {}  {}",
            theme.badge(Badge::Live),
            theme.bold(&sanitize(&slot.task))
        );
        let right = slot_meta(&sanitize(&slot.who), slot.pid);
        lines.push(format!("  {}", theme.spread(&left, &theme.dim(&right))));
    }
    if status.waiting.is_empty() {
        lines.push(format!("    {}", theme.dim("nobody waiting")));
    } else {
        for slot in &status.waiting {
            let left = format!(
                "  {}  {}",
                theme.badge(Badge::Wait),
                theme.bold(&sanitize(&slot.task))
            );
            let right = slot_meta(&sanitize(&slot.who), slot.pid);
            lines.push(format!("  {}", theme.spread(&left, &theme.dim(&right))));
        }
    }
}

fn render_disk(theme: &Theme, status: &StatusReport, lines: &mut Vec<String>) {
    lines.extend(theme.heading("Disk", &disk_summary(status)));
    if let (Some(used_mb), Some(limit_gb)) = (status.disk.used_mb, status.disk.limit_gb) {
        let pct = if limit_gb == 0 {
            100
        } else {
            (used_mb * 100) / (limit_gb * 1024)
        };
        let bar_w = if theme.width < 72 { 16 } else { 26 };
        let filled = ((pct.min(100) as usize) * bar_w) / 100;
        let color = if pct >= 90 {
            Color::Red
        } else if pct >= 75 {
            Color::Yellow
        } else {
            Color::Green
        };
        let bar = if theme.color {
            format!(
                "{}{}",
                theme.fg(&"━".repeat(filled), color),
                theme.dim(&"─".repeat(bar_w - filled))
            )
        } else {
            format!("[{}{}]", "#".repeat(filled), "-".repeat(bar_w - filled))
        };
        let folders = folder_list(status);
        let pct_str = theme.fg_bold(&format!("{pct:>3}%"), color);
        if theme.width >= 78 && !folders.is_empty() {
            lines.push(format!("    {bar}  {pct_str}   {}", theme.dim(&folders)));
        } else {
            lines.push(format!("    {bar}  {pct_str}"));
            if !folders.is_empty() {
                lines.push(format!("    {}", theme.dim(&folders)));
            }
        }
    } else {
        let folders = folder_list(status);
        if !folders.is_empty() {
            lines.push(format!("    {}", theme.dim(&folders)));
        }
    }
}

fn render_storage(theme: &Theme, status: &StatusReport, lines: &mut Vec<String>) {
    let base = status.vms.iter().filter(|v| !v.is_wob).count();
    let wob_vms = status.vms.iter().filter(|v| v.is_wob).count();
    let summary = format!(
        "{base} base, {}, {}",
        plural(wob_vms, "wob VM"),
        plural(status.builds.len(), "wob build")
    );
    lines.extend(theme.heading("VMs and builds", &summary));
    let all: Vec<&Entry> = status.vms.iter().chain(status.builds.iter()).collect();
    if all.is_empty() {
        lines.push(format!("    {}", theme.dim("none yet")));
        return;
    }
    let name_w = if theme.width < 72 { 26 } else { 28 };
    for entry in all {
        let name = truncate_str(&entry.name, name_w, "...");
        let gap = " ".repeat(name_w.saturating_sub(measure_text_width(&name)));
        let size = format!("{:>7}", size_text(entry.size_mb));
        let when = format!("{:>8}", age(entry.age_secs));
        if theme.width >= 78 {
            let detail_w = theme
                .line_width()
                .saturating_sub(2 + name_w + 2 + 7 + 2 + 8 + 2);
            let detail = truncate_str(&entry.detail, detail_w, "...");
            lines.push(format!(
                "    {}{gap}  {size}  {}  {}",
                theme.bold(&name),
                theme.dim(&when),
                theme.dim(&detail)
            ));
        } else {
            lines.push(format!(
                "    {}{gap}  {size}  {}",
                theme.bold(&name),
                theme.dim(&when)
            ));
        }
    }
}

fn render_runs(theme: &Theme, status: &StatusReport, lines: &mut Vec<String>) {
    lines.extend(theme.heading("Last 10 runs", ""));
    if status.runs.is_empty() {
        lines.push(format!("    {}", theme.dim("no runs logged yet")));
        return;
    }
    let badge_w: usize = if status.runs.iter().any(|r| r.state == RunState::NoResult) {
        11
    } else if status.runs.iter().any(|r| r.state == RunState::Unknown) {
        9
    } else {
        6
    };
    for run in &status.runs {
        let badge = match run.state {
            RunState::Pass => Badge::Pass,
            RunState::Fail => Badge::Fail,
            RunState::NoResult => Badge::NoResult,
            RunState::Running => Badge::Live,
            RunState::Unknown => Badge::Unknown,
        };
        let pill = theme.badge(badge);
        let gap = " ".repeat(badge_w.saturating_sub(measure_text_width(&pill)));
        let left = format!("  {pill}{gap}  {}", theme.bold(&run.task));
        let dur = if run.state == RunState::Unknown && run.seconds == 0 {
            "?".into()
        } else {
            duration(run.seconds)
        };
        let right = format!("{dur:>6}  {:>7}", age(run.age_secs));
        lines.push(format!(
            "  {}",
            theme.leader_line(&left, &theme.dim(&right))
        ));
    }
}

fn disk_summary(status: &StatusReport) -> String {
    let mut parts = Vec::new();
    match (status.disk.used_mb, status.disk.limit_gb) {
        (Some(mb), Some(limit)) => {
            let when = status
                .disk
                .used_age_secs
                .map(|s| format!(" ({})", age(s)))
                .unwrap_or_default();
            parts.push(format!("{} of {limit} GB limit{when}", size_text(mb)));
        }
        (None, Some(limit)) => parts.push(format!("limit {limit} GB")),
        (Some(mb), None) => parts.push(format!("{} used", size_text(mb))),
        (None, None) => {}
    }
    if let Some(free) = status.disk.free_gb {
        parts.push(format!("{free} GB free"));
    }
    if parts.is_empty() {
        "unknown".into()
    } else {
        parts.join(", ")
    }
}

fn folder_list(status: &StatusReport) -> String {
    status
        .disk
        .folders
        .iter()
        .map(|(name, mb)| format!("{name} {}", size_text(*mb)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn size_text(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", mb as f64 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}

fn slot_meta(who: &str, pid: u32) -> String {
    match (!who.is_empty(), pid > 0) {
        (true, true) => format!("{who}  pid {pid}"),
        (true, false) => who.to_owned(),
        (false, true) => format!("pid {pid}"),
        (false, false) => String::new(),
    }
}

fn plural(n: usize, singular: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {singular}s")
    }
}

fn age(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s ago"),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}
