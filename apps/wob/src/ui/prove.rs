use console::{Color, measure_text_width};

use super::{
    rich::strip_fail_prefix,
    theme::{Badge, Theme, wrap},
};
use crate::verdict::{Report, Runs, Verdict};

/// Width of the widest verdict badge (` NOT PROVEN ` / `[NOT PROVEN]`), so test names line up.
const BADGE_COL: usize = 12;

/// Renders one `wob prove` verdict as a side-by-side driver table.
pub fn render(theme: &Theme, report: &Report) -> Vec<String> {
    let (badge, headline) = verdict_copy(report);
    let badge_str = theme.badge(badge);
    let gap = " ".repeat(BADGE_COL.saturating_sub(measure_text_width(&badge_str)));
    let mut lines = vec![
        String::new(),
        format!("  {badge_str}{gap}  {}", theme.bold(&report.test)),
    ];
    for part in wrap(headline, theme.line_width()) {
        let line = if report.verdict == Verdict::Proven {
            theme.dim(&part)
        } else {
            part
        };
        lines.push(format!("  {line}"));
    }
    lines.push(String::new());

    let indent = if theme.width < 72 { 2 } else { 4 };
    let pad = " ".repeat(indent);
    let (driver_w, result_w) = (11, 11);
    let detail_w = theme
        .line_width()
        .saturating_sub(indent - Theme::MARGIN + driver_w + 2 + result_w + 2);

    lines.push(format!(
        "{pad}{}  {}  {}",
        theme.dim(&format!("{:<driver_w$}", "Driver")),
        theme.dim(&format!("{:<result_w$}", "Result")),
        theme.dim("Detail")
    ));
    lines.push(format!("{pad}{}", theme.rule(indent - Theme::MARGIN)));

    let mut rows: Vec<(&str, &Runs)> =
        vec![("old driver", &report.before), ("your driver", &report.now)];
    if let Some(ntfs) = &report.ntfs {
        rows.push(("NTFS", ntfs));
    }

    let cont = " ".repeat(indent + driver_w + 2 + result_w + 2);
    for (driver, runs) in rows {
        let (cell, cell_w, is_fail) = side_result(theme, runs);
        let gap = " ".repeat(result_w.saturating_sub(cell_w));
        let detail = match runs.reason.as_deref() {
            Some(reason) if is_fail => strip_fail_prefix(reason),
            Some(reason) => reason,
            None if runs.runs > 1 => "all passed",
            None => "passed",
        };
        let wrapped = wrap(detail, detail_w);
        let first = if runs.reason.is_none() {
            theme.dim(&wrapped[0])
        } else {
            wrapped[0].clone()
        };
        lines.push(format!("{pad}{driver:<driver_w$}  {cell}{gap}  {first}"));
        lines.extend(wrapped[1..].iter().map(|part| format!("{cont}{part}")));
    }

    if report.verdict != Verdict::Proven {
        lines.push(String::new());
        for (label, runs) in [
            Some(("log old ", &report.before)),
            Some(("log your", &report.now)),
            report.ntfs.as_ref().map(|r| ("log ntfs", r)),
        ]
        .into_iter()
        .flatten()
        {
            if !runs.log.is_empty() {
                lines.extend(dim_kv(theme, indent, label, &runs.log));
            }
        }
        let mut cmd = format!("wob prove {}", report.test);
        if report.ntfs.is_some() {
            cmd.push_str(" --ntfs");
        }
        lines.extend(accent_kv(theme, indent, "again", &cmd));
    }
    lines
}

fn verdict_copy(report: &Report) -> (Badge, &'static str) {
    match report.verdict {
        Verdict::Proven if report.ntfs.is_some() => (
            Badge::Proven,
            "Failed on the old driver, passed on yours and on NTFS",
        ),
        Verdict::Proven => (Badge::Proven, "Failed on the old driver, passed on yours"),
        Verdict::ProvesNothing => (
            Badge::NotProven,
            "Passed on both drivers, so this test proves nothing",
        ),
        Verdict::FailedSometimes => (Badge::NotProven, "The old driver also passed sometimes"),
        Verdict::StillFails => (Badge::Fail, "Still fails on your driver"),
        Verdict::FailsNow => (Badge::Fail, "Passed on the old driver, now fails on yours"),
        Verdict::FailsOnNtfs => (Badge::NotProven, "Fails on NTFS too, so check the test"),
        Verdict::Unclear => (Badge::Unclear, "A run ended without a clear answer"),
    }
}

fn side_result(theme: &Theme, runs: &Runs) -> (String, usize, bool) {
    let (label, color, is_fail) = if runs.unclear > 0 || runs.runs == 0 {
        ("UNCLEAR", Color::Yellow, false)
    } else if runs.passed == runs.runs {
        ("PASS", Color::Green, false)
    } else {
        ("FAIL", Color::Red, true)
    };
    let text = if runs.runs > 1 {
        format!("{label} {}/{}", runs.passed, runs.runs)
    } else {
        label.to_owned()
    };
    let width = measure_text_width(&text);
    (theme.fg_bold(&text, color), width, is_fail)
}

fn dim_kv(theme: &Theme, indent: usize, label: &str, value: &str) -> Vec<String> {
    styled_kv(theme, indent, label, value, false)
}

fn accent_kv(theme: &Theme, indent: usize, label: &str, value: &str) -> Vec<String> {
    styled_kv(theme, indent, label, value, true)
}

fn styled_kv(theme: &Theme, indent: usize, label: &str, value: &str, accent: bool) -> Vec<String> {
    let pad = " ".repeat(indent);
    let label_w = 8;
    let val_w = theme
        .line_width()
        .saturating_sub(indent - Theme::MARGIN + label_w + 2);
    let wrapped = wrap(value, val_w);
    let fmt = |text: &str| {
        if accent {
            theme.accent_bold(text)
        } else {
            theme.dim(text)
        }
    };
    let mut lines = vec![format!(
        "{pad}{}  {}",
        theme.dim(&format!("{label:<label_w$}")),
        fmt(&wrapped[0])
    )];
    let cont = " ".repeat(indent + label_w + 2);
    lines.extend(
        wrapped[1..]
            .iter()
            .map(|part| format!("{cont}{}", fmt(part))),
    );
    lines
}
