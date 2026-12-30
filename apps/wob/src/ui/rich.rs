use std::{
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

use console::{Color, measure_text_width, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};

use super::{
    Ui, prove, status,
    theme::{Badge, Theme, duration, wrap},
};
use crate::event::{Event, Status};

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "];
const KEEP_TAIL: usize = 6;

/// Colours, layout and live concurrent tasks, for a person at a terminal.
pub struct Rich {
    theme: Theme,
    multi: Option<MultiProgress>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    active: Vec<LiveTask>,
    passed: usize,
    failed: Vec<(String, Option<String>)>,
    skipped: usize,
    seconds: u64,
    saw_verdict: bool,
    started_at: Option<Instant>,
    captured: Vec<String>,
}

struct LiveTask {
    task: String,
    #[cfg(test)]
    elapsed_override: Option<u64>,
    bar: Option<ProgressBar>,
    complaint: Option<String>,
    tail: Vec<String>,
}

impl Default for Rich {
    fn default() -> Self {
        Self::new(Theme::for_terminal())
    }
}

impl Rich {
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            multi: Some(MultiProgress::new()),
            state: Mutex::new(State::default()),
        }
    }

    #[cfg(test)]
    pub fn captured(theme: Theme) -> Self {
        Self {
            theme,
            multi: None,
            state: Mutex::new(State::default()),
        }
    }

    #[cfg(test)]
    pub fn set_elapsed(&self, task: &str, seconds: u64) {
        if let Some(live) = self
            .state
            .lock()
            .unwrap()
            .active
            .iter_mut()
            .find(|l| l.task == task)
        {
            live.elapsed_override = Some(seconds);
        }
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> String {
        let state = self.state.lock().unwrap();
        let mut lines = state.captured.clone();
        if !state.active.is_empty() {
            let max_tail = visible_tail(state.active.len());
            if !lines.is_empty() {
                lines.push(String::new());
            }
            for (i, live) in state.active.iter().enumerate() {
                if i > 0 {
                    lines.push(String::new());
                }
                let frame = FRAMES[(i * 2) % (FRAMES.len() - 1)];
                // Column 10 aligns the task name with the PASS/FAIL/SKIP rows above.
                let left = format!(
                    "  {}     {}",
                    self.theme.accent(frame),
                    self.theme.bold(&live.task)
                );
                let right = self
                    .theme
                    .dim(&duration(live.elapsed_override.unwrap_or(0)));
                lines.push(format!("  {}", self.theme.spread(&left, &right)));
                let inner_w = self.theme.line_width().saturating_sub(8);
                let start = live.tail.len().saturating_sub(max_tail);
                for line in &live.tail[start..] {
                    let cut = truncate_str(line.trim(), inner_w, "...");
                    lines.push(format!(
                        "    {}     {}",
                        self.theme.rail(None),
                        self.theme.dim(&cut)
                    ));
                }
            }
        }
        lines.join("\n")
    }

    fn emit_lines(&self, state: &mut State, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        if let Some(multi) = &self.multi {
            // One atomic print avoids redrawing active spinners between lines of a block.
            let _ = multi.println(lines.join("\n"));
        } else {
            state.captured.extend(lines.iter().cloned());
        }
    }

    fn refresh_bars(&self, state: &State) {
        let max_tail = visible_tail(state.active.len());
        let inner_w = self.theme.line_width().saturating_sub(8);
        for live in &state.active {
            let Some(bar) = &live.bar else { continue };
            let start = live.tail.len().saturating_sub(max_tail);
            let msg: String = live.tail[start..]
                .iter()
                .map(|line| {
                    let cut = truncate_str(line.trim(), inner_w, "...");
                    format!(
                        "\n    {}     {}",
                        self.theme.rail(None),
                        self.theme.dim(&cut)
                    )
                })
                .collect();
            bar.set_message(msg);
        }
    }

    fn make_bar(&self, task: &str) -> Option<ProgressBar> {
        let multi = self.multi.as_ref()?;
        let bar = multi.add(ProgressBar::new_spinner().with_prefix(task.to_owned()));
        let template = if self.theme.color {
            "    {spinner:.cyan}     {prefix:.bold}  {elapsed:.dim}{msg}"
        } else {
            "    {spinner}     {prefix}  {elapsed}{msg}"
        };
        bar.set_style(
            ProgressStyle::with_template(template)
                .unwrap()
                .tick_strings(FRAMES),
        );
        bar.enable_steady_tick(Duration::from_millis(80));
        Some(bar)
    }
}

impl Drop for Rich {
    fn drop(&mut self) {
        if let Some(multi) = &self.multi
            && let Ok(mut state) = self.state.lock()
        {
            for live in state.active.drain(..) {
                if let Some(bar) = live.bar {
                    bar.finish_and_clear();
                    multi.remove(&bar);
                }
            }
        }
    }
}

fn visible_tail(active_count: usize) -> usize {
    if active_count <= 1 { 4 } else { 2 }
}

impl Ui for Rich {
    fn emit(&self, event: &Event) {
        let mut state = self.state.lock().unwrap();
        let theme = &self.theme;
        match event {
            Event::Started { task } => {
                state.started_at.get_or_insert_with(Instant::now);
                let bar = self.make_bar(task);
                state.active.push(LiveTask {
                    task: (*task).to_owned(),
                    #[cfg(test)]
                    elapsed_override: None,
                    bar,
                    complaint: None,
                    tail: Vec::new(),
                });
                self.refresh_bars(&state);
            }
            Event::Output { task, line } => {
                if line.trim().is_empty() {
                    return;
                }
                if let Some(live) = state.active.iter_mut().find(|l| l.task == *task) {
                    if live.complaint.is_none() {
                        live.complaint = complaint_line(line);
                    }
                    if live.tail.len() == KEEP_TAIL {
                        live.tail.remove(0);
                    }
                    live.tail.push((*line).to_owned());
                    self.refresh_bars(&state);
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            } => {
                let (complaint, tail) = match state.active.iter().position(|l| l.task == *task) {
                    Some(pos) => {
                        let live = state.active.remove(pos);
                        if let (Some(multi), Some(bar)) = (&self.multi, live.bar) {
                            bar.finish_and_clear();
                            multi.remove(&bar);
                        }
                        (live.complaint, live.tail)
                    }
                    None => (None, Vec::new()),
                };
                state.seconds += *seconds;
                let lines = if *ok {
                    state.passed += 1;
                    let left = format!("{}  {}", theme.badge(Badge::Pass), theme.bold(task));
                    vec![format!(
                        "  {}",
                        theme.leader_line(&left, &theme.dim(&duration(*seconds)))
                    )]
                } else if crate::stop::requested() {
                    let left = format!("{}  {}", theme.badge(Badge::Skip), theme.bold(task));
                    vec![format!(
                        "  {}",
                        theme.leader_line(&left, &theme.dim("stopped"))
                    )]
                } else {
                    state
                        .failed
                        .push(((*task).to_owned(), rerun.map(str::to_owned)));
                    failure_block(
                        theme,
                        task,
                        *seconds,
                        complaint.as_deref(),
                        &tail,
                        log,
                        *rerun,
                    )
                };
                self.emit_lines(&mut state, &lines);
                self.refresh_bars(&state);
            }
            Event::Check(check) => {
                let badge = match check.status {
                    Status::Ok => Badge::Ok,
                    Status::Warning => Badge::Warn,
                    Status::Failed => Badge::Fail,
                };
                let name_w: usize = if theme.width < 72 { 14 } else { 16 };
                let gap = " ".repeat(name_w.saturating_sub(measure_text_width(check.name)));
                let detail_w = theme.line_width().saturating_sub(8 + name_w + 2);
                let wrapped = wrap(&check.detail, detail_w);
                let mut lines = vec![format!(
                    "  {}  {}{gap}  {}",
                    theme.badge(badge),
                    theme.bold(check.name),
                    theme.dim(&wrapped[0])
                )];
                let cont = " ".repeat(10 + name_w + 2);
                for part in &wrapped[1..] {
                    lines.push(format!("{cont}{}", theme.dim(part)));
                }
                if let Some(fix) = &check.fix {
                    let fix_w = theme.line_width().saturating_sub(13);
                    let wrapped = wrap(fix, fix_w);
                    lines.push(format!("          {}  {}", theme.accent("fix"), wrapped[0]));
                    for part in &wrapped[1..] {
                        lines.push(format!("               {part}"));
                    }
                }
                self.emit_lines(&mut state, &lines);
                if self.multi.is_some() {
                    sleep(Duration::from_millis(35));
                }
            }
            Event::Item {
                kind,
                name,
                summary,
            } => {
                self.emit_lines(&mut state, &format_item(theme, kind, name, summary));
            }
            Event::Group { name, summary } => {
                self.emit_lines(&mut state, &format_group(theme, name, summary));
            }
            Event::Skipped { task, reason } => {
                state.skipped += 1;
                let left = format!("{}  {}", theme.badge(Badge::Skip), theme.bold(task));
                let line = format!("  {}", theme.leader_line(&left, &theme.dim(reason)));
                self.emit_lines(&mut state, &[line]);
            }
            Event::Result { text } => {
                let mut lines = vec![String::new()];
                lines.extend(text.lines().map(str::to_owned));
                self.emit_lines(&mut state, &lines);
            }
            Event::Verdict(report) => {
                state.saw_verdict = true;
                self.emit_lines(&mut state, &prove::render(theme, report));
            }
            Event::Status(report) => {
                self.emit_lines(&mut state, &status::render(theme, report));
            }
            Event::Summary { ok, message } => {
                if self.multi.is_some()
                    && let Some(started) = state.started_at
                {
                    state.seconds = started.elapsed().as_secs();
                }
                let lines = format_summary(theme, &state, *ok, message);
                self.emit_lines(&mut state, &lines);
                state.passed = 0;
                state.failed.clear();
                state.skipped = 0;
                state.seconds = 0;
                state.started_at = None;
            }
            Event::Hint { text } => {
                let lines = vec![
                    String::new(),
                    format!("  {}  {}", theme.dim("next"), theme.accent_bold(text)),
                ];
                self.emit_lines(&mut state, &lines);
            }
            Event::Error { message } => {
                let lines = error_block(theme, message);
                if self.multi.is_some() {
                    lines.iter().for_each(|line| eprintln!("{line}"));
                } else {
                    state.captured.extend(lines);
                }
            }
        }
    }
}

fn format_group(theme: &Theme, name: &str, summary: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    let budget = theme.line_width();
    if summary.is_empty() {
        lines.push(format!("  {}", theme.accent_bold(name)));
    } else if measure_text_width(name) + 2 + measure_text_width(summary) <= budget {
        lines.push(format!(
            "  {}  {}",
            theme.accent_bold(name),
            theme.dim(summary)
        ));
    } else {
        lines.push(format!("  {}", theme.accent_bold(name)));
        for part in wrap(summary, budget) {
            lines.push(format!("  {}", theme.dim(&part)));
        }
    }
    lines.push(format!("  {}", theme.rule(0)));
    lines
}

fn format_item(theme: &Theme, kind: &str, name: &str, summary: &str) -> Vec<String> {
    if kind == "queue" {
        return vec![format!(
            "  {}  {}  {}",
            theme.badge(Badge::Warn),
            theme.bold(name),
            theme.dim(summary)
        )];
    }
    if kind == "driver" {
        return theme.kv(2, name, 12, summary);
    }
    let (indent, name_col) = if theme.width < 72 {
        (2, 18)
    } else if matches!(kind, "test" | "vm") {
        (4, 22)
    } else {
        (2, 22)
    };
    let pad = " ".repeat(indent);
    let desc_w = theme
        .line_width()
        .saturating_sub(indent - Theme::MARGIN + name_col + 2);
    if measure_text_width(name) >= name_col || desc_w < 20 {
        let mut lines = vec![format!("{pad}{}", theme.bold(name))];
        let sub = " ".repeat(indent + 2);
        let sub_w = theme
            .line_width()
            .saturating_sub(indent + 2 - Theme::MARGIN);
        lines.extend(
            wrap(summary, sub_w)
                .into_iter()
                .map(|p| format!("{sub}{}", theme.dim(&p))),
        );
        return lines;
    }
    let wrapped = wrap(summary, desc_w);
    let gap = " ".repeat(name_col - measure_text_width(name));
    let cont = " ".repeat(indent + name_col + 2);
    let mut lines = vec![format!(
        "{pad}{}{gap}  {}",
        theme.bold(name),
        theme.dim(&wrapped[0])
    )];
    lines.extend(
        wrapped[1..]
            .iter()
            .map(|p| format!("{cont}{}", theme.dim(p))),
    );
    lines
}

fn failure_block(
    theme: &Theme,
    task: &str,
    seconds: u64,
    complaint: Option<&str>,
    tail: &[String],
    log: &str,
    rerun: Option<&str>,
) -> Vec<String> {
    let left = format!("{}  {}", theme.badge(Badge::Fail), theme.bold(task));
    let rail = theme.rail(Some(Color::Red));
    let inner_w = theme.line_width().saturating_sub(3);
    let mut lines = vec![
        format!(
            "  {}",
            theme.leader_line(&left, &theme.dim(&duration(seconds)))
        ),
        format!("  {rail}"),
    ];
    let fallback = tail
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| clean_line(l));
    let complaint = complaint.or(fallback.as_deref());
    if let Some(msg) = complaint {
        let shown = strip_fail_prefix(msg);
        lines.extend(
            wrap(shown, inner_w)
                .into_iter()
                .map(|p| format!("  {rail}  {}", theme.fg_bold(&p, Color::Red))),
        );
    }
    let details: Vec<&String> = tail
        .iter()
        .filter(|line| complaint.is_none_or(|msg| clean_line(line) != msg))
        .collect();
    if !details.is_empty() {
        if complaint.is_some() {
            lines.push(format!("  {rail}"));
        }
        let start = details.len().saturating_sub(6);
        for line in &details[start..] {
            lines.push(format!(
                "  {rail}  {}",
                theme.dim(&truncate_str(line.trim(), inner_w, "..."))
            ));
        }
    }
    lines.push(format!("  {rail}"));
    for (label, value, accent) in [
        Some(("log  ", log, false)),
        rerun.map(|c| ("again", c, true)),
    ]
    .into_iter()
    .flatten()
    {
        let wrapped = wrap(value, inner_w.saturating_sub(label.len() + 2));
        let fmt = |text: &str| {
            if accent {
                theme.accent_bold(text)
            } else {
                theme.dim(text)
            }
        };
        lines.push(format!(
            "  {rail}  {}  {}",
            theme.dim(label),
            fmt(&wrapped[0])
        ));
        let pad = " ".repeat(label.len() + 2);
        lines.extend(
            wrapped[1..]
                .iter()
                .map(|p| format!("  {rail}  {pad}{}", fmt(p))),
        );
    }
    lines.push(format!("  {}", theme.fg("╰─", Color::Red)));
    lines.push(String::new());
    lines
}

fn format_summary(theme: &Theme, state: &State, ok: bool, message: &str) -> Vec<String> {
    let mut lines = vec![String::new(), format!("  {}", theme.rule(0)), String::new()];
    let has_tasks = state.passed > 0 || !state.failed.is_empty() || state.skipped > 0;
    if has_tasks && !state.saw_verdict {
        let mut parts = Vec::new();
        if state.passed > 0 {
            parts.push(theme.fg_bold(&format!("{} passed", state.passed), Color::Green));
        }
        if !state.failed.is_empty() {
            parts.push(theme.fg_bold(&format!("{} failed", state.failed.len()), Color::Red));
        }
        if state.skipped > 0 {
            parts.push(theme.fg_bold(&format!("{} skipped", state.skipped), Color::Yellow));
        }
        let badge = theme.badge(if ok { Badge::Pass } else { Badge::Fail });
        let left = format!("{badge}  {}", parts.join(", "));
        lines.push(format!(
            "  {}",
            theme.spread(&left, &theme.dim(&duration(state.seconds)))
        ));
        if !state.failed.is_empty() {
            lines.push(String::new());
            lines.push(format!("  {}", theme.dim("Failed:")));
            let name_w = state
                .failed
                .iter()
                .map(|(n, _)| measure_text_width(n.strip_prefix("test ").unwrap_or(n)))
                .max()
                .unwrap_or(8)
                .clamp(8, 22);
            for (name, rerun) in &state.failed {
                let short = name.strip_prefix("test ").unwrap_or(name);
                match rerun {
                    Some(cmd) if theme.width >= 72 => {
                        let gap = " ".repeat(name_w.saturating_sub(measure_text_width(short)));
                        lines.push(format!(
                            "    {}{gap}  {}",
                            theme.bold(short),
                            theme.accent_bold(cmd)
                        ));
                    }
                    Some(cmd) => {
                        lines.push(format!("    {}", theme.bold(short)));
                        lines.push(format!("      {}", theme.accent_bold(cmd)));
                    }
                    None => lines.push(format!("    {}", theme.bold(short))),
                }
            }
        }
    } else {
        let badge = if state.saw_verdict && ok {
            Badge::Proven
        } else if ok {
            Badge::Pass
        } else {
            Badge::Fail
        };
        lines.push(format!("  {}  {}", theme.badge(badge), theme.bold(message)));
    }
    lines
}

fn complaint_line(line: &str) -> Option<String> {
    ["FAIL", "Windows crashed", "exit-error", "error:"]
        .iter()
        .any(|word| line.contains(word))
        .then(|| clean_line(line))
        .filter(|line| !line.is_empty())
}

fn clean_line(line: &str) -> String {
    let clean = line.split_whitespace().collect::<Vec<_>>().join(" ");
    clean.strip_prefix("error: ").unwrap_or(&clean).to_owned()
}

pub(crate) fn strip_fail_prefix(text: &str) -> &str {
    let rest = text
        .strip_prefix("FAIL:")
        .or_else(|| text.strip_prefix("FAIL "))
        .unwrap_or(text)
        .trim_start();
    if rest.is_empty() { text } else { rest }
}

fn error_block(theme: &Theme, message: &str) -> Vec<String> {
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
    for part in &wrapped[1..] {
        lines.push(format!("  {rail}       {}", theme.bold(part)));
    }
    let hint = error_hint(message);
    lines.push(format!("  {rail}"));
    let inner_w = theme.line_width().saturating_sub(9);
    let hint_lines = wrap(hint, inner_w);
    lines.push(format!(
        "  {rail}  {}  {}",
        theme.dim("next"),
        theme.accent_bold(&hint_lines[0])
    ));
    for part in &hint_lines[1..] {
        lines.push(format!("  {rail}        {}", theme.accent_bold(part)));
    }
    lines.push(format!("  {}", theme.fg("╰─", Color::Red)));
    lines
}

fn error_hint(message: &str) -> &'static str {
    if message.contains("no test named") {
        "wob test"
    } else if message.contains("no VM named") {
        "wob vm list"
    } else if message == "stopped"
        || message.contains("over the limit")
        || message.contains("of the disk is free")
    {
        "wob status"
    } else if message.contains("nothing to prove") {
        "change system/driver or system/bootloader, then run wob prove again"
    } else if message.contains("not in the Windows on btrfs repository") {
        "cd into a checkout of windows-on-btrfs"
    } else if message.contains("not in your branch") {
        "git log --oneline -n 10"
    } else if message.contains("Windows did not run the driver") {
        "wob test NAME --mine"
    } else {
        "wob --help"
    }
}
