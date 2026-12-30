use std::{
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

use console::{Color, measure_text_width, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressState, ProgressStyle};

use super::{
    Ui, prove,
    theme::{Badge, Theme, duration, sanitize, wrap},
};
use crate::{
    event::{Event, Status},
    verdict,
};

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "];
const KEEP_TAIL: usize = 6;

/// Colours, layout and live concurrent tasks, for a person at a terminal.
pub struct Rich {
    theme: Theme,
    multi: MultiProgress,
    steady_tick: bool,
    #[cfg(test)]
    mem: Option<MemTerm>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    active: Vec<LiveTask>,
    failed: Vec<(String, Option<String>)>,
    seconds: u64,
    saw_verdict: bool,
    started_at: Option<Instant>,
}

struct LiveTask {
    task: String,
    log: String,
    rerun: Option<String>,
    started: Instant,
    bar: ProgressBar,
    complaint: Option<String>,
    total_lines: usize,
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
            // Draw on stdout so redirecting stderr (2>/dev/null) never hides the screen.
            multi: MultiProgress::with_draw_target(ProgressDrawTarget::stdout()),
            steady_tick: true,
            #[cfg(test)]
            mem: None,
            state: Mutex::new(State::default()),
        }
    }

    #[cfg(test)]
    pub fn captured(theme: Theme) -> Self {
        let mem = MemTerm::new(theme.width as u16);
        let target = ProgressDrawTarget::term_like_with_hz(Box::new(mem.clone()), u8::MAX);
        Self {
            theme,
            multi: MultiProgress::with_draw_target(target),
            steady_tick: false,
            mem: Some(mem),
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
            .iter()
            .find(|l| l.task == task)
        {
            live.bar.set_length(seconds);
            live.bar.tick();
        }
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> String {
        if let Some(last) = self.state.lock().unwrap().active.last() {
            sleep(Duration::from_millis(10));
            last.bar.tick();
        }
        self.mem.as_ref().map_or_default(MemTerm::text)
    }

    fn emit_lines(&self, lines: &[String]) {
        if !lines.is_empty() {
            if self.multi.is_hidden() {
                lines.iter().for_each(|l| println!("{l}"));
            } else {
                let _ = self.multi.println(lines.join("\n"));
            }
        }
    }

    fn refresh_bars(&self, active: &[LiveTask]) {
        let max_tail = if active.len() <= 1 { 4 } else { 2 };
        let (w, rail) = (
            self.theme.line_width().saturating_sub(8),
            self.theme.rail(None),
        );
        for live in active {
            let start = live.tail.len().saturating_sub(max_tail);
            let mut msg = String::new();
            for l in &live.tail[start..] {
                msg.push_str(&format!(
                    "\n    {rail}     {}",
                    self.theme.dim(&truncate_str(l.trim(), w, "..."))
                ));
            }
            live.bar.set_message(msg);
            if !self.steady_tick {
                live.bar.tick();
            }
        }
    }

    fn make_bar(&self, task: &str) -> ProgressBar {
        let bar = self.multi.add(ProgressBar::new_spinner());
        let frames: Vec<String> = FRAMES.iter().map(|f| self.theme.accent(f)).collect();
        let refs: Vec<&str> = frames.iter().map(String::as_str).collect();
        let (theme, name) = (self.theme, task.to_owned());
        // One layout for both real terminals and tests: time sits at the right edge.
        let style = ProgressStyle::with_template("    {spinner}     {header}{msg}")
            .unwrap()
            .tick_strings(&refs)
            .with_key(
                "header",
                move |s: &ProgressState, w: &mut dyn std::fmt::Write| {
                    let secs = s.len().unwrap_or_else(|| s.elapsed().as_secs());
                    let _ = write!(w, "{}", live_header(&theme, &name, secs));
                },
            );
        bar.set_style(style);
        if self.steady_tick {
            bar.enable_steady_tick(Duration::from_millis(80));
        } else {
            bar.tick();
        }
        bar
    }
}

fn live_header(theme: &Theme, task: &str, seconds: u64) -> String {
    let (left, right, budget) = (
        theme.bold(task),
        theme.dim(&duration(seconds)),
        theme.line_width().saturating_sub(8),
    );
    let (lw, rw) = (measure_text_width(&left), measure_text_width(&right));
    if lw + rw + 2 <= budget {
        format!("{left}{}{right}", " ".repeat(budget - lw - rw))
    } else {
        format!(
            "{}  {right}",
            truncate_str(&left, budget.saturating_sub(rw + 2), "...")
        )
    }
}

fn matches_task(live: &LiveTask, task: &str, log: &str) -> bool {
    if log.is_empty() || live.log.is_empty() {
        live.task == task
    } else {
        live.log == log
    }
}

impl Drop for Rich {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            for live in state.active.drain(..) {
                live.bar.finish_and_clear();
                self.multi.remove(&live.bar);
            }
        }
    }
}

impl Ui for Rich {
    fn emit(&self, event: &Event) {
        let mut state = self.state.lock().unwrap();
        let theme = &self.theme;
        match event {
            Event::Started { task, log, rerun } => {
                state.started_at.get_or_insert_with(Instant::now);
                state.active.push(LiveTask {
                    task: (*task).to_owned(),
                    log: (*log).to_owned(),
                    rerun: rerun.map(str::to_owned),
                    started: Instant::now(),
                    bar: self.make_bar(task),
                    complaint: None,
                    total_lines: 0,
                    tail: Vec::new(),
                });
                self.refresh_bars(&state.active);
            }
            Event::Output { task, log, line } => {
                let clean = sanitize(line);
                if !clean.trim().is_empty()
                    && let Some(live) = state.active.iter_mut().find(|l| matches_task(l, task, log))
                {
                    live.total_lines += 1;
                    live.complaint = live.complaint.take().or_else(|| complaint_line(&clean));
                    if live.tail.len() == KEEP_TAIL {
                        live.tail.remove(0);
                    }
                    live.tail.push(clean);
                    self.refresh_bars(&state.active);
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            } => {
                let live = state
                    .active
                    .iter()
                    .position(|l| matches_task(l, task, log))
                    .map(|i| {
                        let l = state.active.remove(i);
                        l.bar.finish_and_clear();
                        self.multi.remove(&l.bar);
                        l
                    });
                state.seconds += *seconds;
                let base_task = task.strip_suffix(" again").unwrap_or(task);
                let lines = if *ok {
                    state.failed.retain(|(name, _)| name != base_task);
                    let left = format!("{}  {}", theme.badge(Badge::Pass), theme.bold(task));
                    vec![format!(
                        "  {}",
                        theme.leader_line(&left, &theme.dim(&duration(*seconds)))
                    )]
                } else {
                    if !state.failed.iter().any(|(name, _)| name == base_task) {
                        state
                            .failed
                            .push((base_task.to_owned(), rerun.map(str::to_owned)));
                    }
                    failure_block(theme, task, *seconds, live.as_ref(), log, *rerun)
                };
                self.emit_lines(&lines);
                self.refresh_bars(&state.active);
            }
            Event::Check(c) => {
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
                self.emit_lines(&lines);
                if self.steady_tick {
                    sleep(Duration::from_millis(35));
                }
            }
            Event::Item {
                kind,
                name,
                summary,
            } => self.emit_lines(&format_item(theme, kind, name, summary)),
            Event::Group { name, summary } => self.emit_lines(&theme.heading(name, summary)),
            Event::Skipped { task, reason } => {
                let left = format!("{}  {}", theme.badge(Badge::Skip), theme.bold(task));
                self.emit_lines(&[format!(
                    "  {}",
                    theme.leader_line(&left, &theme.dim(reason))
                )]);
            }
            Event::Result { text } => {
                let lines: Vec<_> = std::iter::once(String::new())
                    .chain(text.lines().map(sanitize))
                    .collect();
                self.emit_lines(&lines);
            }
            Event::Verdict(report) => {
                state.saw_verdict = true;
                self.emit_lines(&prove::render(theme, report));
            }
            Event::Status(r) => self.emit_lines(&[format!(
                "  lanes: {} of {} used, {} waiting",
                r.lanes_used,
                r.lanes_limit,
                r.waiting.len()
            )]),
            Event::Summary { ok, message } => {
                if self.steady_tick
                    && let Some(started) = state.started_at
                {
                    state.seconds = started.elapsed().as_secs();
                }
                self.emit_lines(&format_summary(theme, &state, *ok, message));
                state.failed.clear();
                state.seconds = 0;
                state.started_at = None;
            }
            Event::Hint { text } => {
                let lines = vec![
                    String::new(),
                    format!("  {}  {}", theme.dim("next"), theme.accent_bold(text)),
                ];
                self.emit_lines(&lines);
            }
            Event::Error { message } => {
                for live in state.active.drain(..) {
                    live.bar.finish_and_clear();
                    self.multi.remove(&live.bar);
                    let secs = live.started.elapsed().as_secs();
                    let block = failure_block(
                        theme,
                        &live.task,
                        secs,
                        Some(&live),
                        &live.log,
                        live.rerun.as_deref(),
                    );
                    self.emit_lines(&block);
                }
                let lines = error_block(theme, message);
                if self.steady_tick {
                    lines.iter().for_each(|line| eprintln!("{line}"));
                } else {
                    self.emit_lines(&lines);
                }
            }
        }
    }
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
        return theme.kv_prose("  ", name, 12, summary);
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
    secs: u64,
    live: Option<&LiveTask>,
    log: &str,
    rerun: Option<&str>,
) -> Vec<String> {
    let left = format!("{}  {}", theme.badge(Badge::Fail), theme.bold(task));
    let rail = theme.rail(Some(Color::Red));
    let (prefix, w) = (format!("  {rail}  "), theme.line_width().saturating_sub(3));
    let head = format!(
        "  {}",
        theme.leader_line(&left, &theme.dim(&duration(secs)))
    );
    let mut lines = vec![head, format!("  {rail}")];
    let tail = live.map_or(&[][..], |l| l.tail.as_slice());
    let fallback = tail
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| verdict::clean(l));
    let complaint = live
        .and_then(|l| l.complaint.as_deref())
        .or(fallback.as_deref());
    if let Some(msg) = complaint {
        for p in wrap(strip_fail_prefix(msg), w) {
            lines.push(format!("{prefix}{}", theme.fg_bold(&p, Color::Red)));
        }
    }
    let details: Vec<_> = tail
        .iter()
        .filter(|l| complaint.is_none_or(|m| verdict::clean(l) != m))
        .collect();
    let shown_count = details.len() + usize::from(complaint.is_some());
    let omitted = live
        .map_or(0, |l| l.total_lines)
        .saturating_sub(shown_count);
    if omitted > 0 || !details.is_empty() {
        if complaint.is_some() {
            lines.push(format!("  {rail}"));
        }
        if omitted > 0 {
            let word = if omitted == 1 { "line" } else { "lines" };
            lines.push(format!(
                "{prefix}{}",
                theme.dim(&format!("... {omitted} earlier {word} in log"))
            ));
        }
        for l in details {
            lines.push(format!(
                "{prefix}{}",
                theme.dim(&truncate_str(l.trim(), w, "..."))
            ));
        }
    }
    lines.push(format!("  {rail}"));
    if !log.is_empty() {
        lines.push(theme.kv_line(&prefix, "log", 5, log, false));
    }
    if let Some(cmd) = rerun {
        lines.push(theme.kv_line(&prefix, "again", 5, cmd, true));
    }
    lines.extend([format!("  {}", theme.fg("╰─", Color::Red)), String::new()]);
    lines
}

fn format_summary(theme: &Theme, state: &State, ok: bool, message: &str) -> Vec<String> {
    let mut lines = vec![String::new(), format!("  {}", theme.rule(0)), String::new()];
    let badge = if state.saw_verdict && ok {
        Badge::Proven
    } else if ok {
        Badge::Pass
    } else {
        Badge::Fail
    };
    let head = format!("{}  {}", theme.badge(badge), theme.bold(message));
    if state.seconds > 0 && !state.saw_verdict {
        lines.push(format!(
            "  {}",
            theme.spread(&head, &theme.dim(&duration(state.seconds)))
        ));
    } else {
        lines.push(format!("  {head}"));
    }
    if !state.failed.is_empty() && !state.saw_verdict {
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
    lines
}

fn complaint_line(line: &str) -> Option<String> {
    let bad = verdict::is_failure_line(line) || line.contains("error:");
    bad.then(|| verdict::clean(line)).filter(|l| !l.is_empty())
}

pub(crate) fn strip_fail_prefix(text: &str) -> &str {
    let r = text
        .strip_prefix("FAIL:")
        .or_else(|| text.strip_prefix("FAIL "));
    match r.map(str::trim_start) {
        Some(rest) if !rest.is_empty() => rest,
        _ => text,
    }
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
    } else if message.contains("over the limit") || message.contains("of the disk is free") {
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

#[cfg(test)]
#[derive(Clone, Debug)]
struct MemTerm(u16, std::sync::Arc<Mutex<(Vec<String>, usize)>>);

#[cfg(test)]
impl MemTerm {
    fn new(width: u16) -> Self {
        Self(width, std::sync::Arc::new(Mutex::new((Vec::new(), 0))))
    }
    fn text(&self) -> String {
        let (lines, _) = &*self.1.lock().unwrap();
        let end = lines
            .iter()
            .rposition(|l| !l.trim().is_empty())
            .map_or(0, |i| i + 1);
        lines[..end]
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
impl indicatif::TermLike for MemTerm {
    fn width(&self) -> u16 {
        self.0
    }
    fn height(&self) -> u16 {
        200
    }
    fn move_cursor_up(&self, n: usize) -> std::io::Result<()> {
        let mut s = self.1.lock().unwrap();
        s.1 = s.1.saturating_sub(n);
        Ok(())
    }
    fn move_cursor_down(&self, n: usize) -> std::io::Result<()> {
        self.1.lock().unwrap().1 += n;
        Ok(())
    }
    fn move_cursor_right(&self, _: usize) -> std::io::Result<()> {
        Ok(())
    }
    fn move_cursor_left(&self, _: usize) -> std::io::Result<()> {
        Ok(())
    }
    fn write_line(&self, text: &str) -> std::io::Result<()> {
        self.write_str(text)?;
        self.write_str("\n")
    }
    fn clear_line(&self) -> std::io::Result<()> {
        let mut s = self.1.lock().unwrap();
        let r = s.1;
        if r < s.0.len() {
            s.0[r].clear();
        }
        Ok(())
    }
    fn flush(&self) -> std::io::Result<()> {
        Ok(())
    }
    fn write_str(&self, text: &str) -> std::io::Result<()> {
        let mut s = self.1.lock().unwrap();
        if text != "\r"
            && s.0
                .get(s.1)
                .is_some_and(|c| measure_text_width(c) >= usize::from(self.0))
        {
            s.1 += 1;
        }
        for ch in text.chars() {
            let r = s.1;
            if r >= s.0.len() {
                s.0.resize(r + 1, String::new());
            }
            match ch {
                '\r' => s.0[r].clear(),
                '\n' => s.1 += 1,
                _ => s.0[r].push(ch),
            }
        }
        Ok(())
    }
}
