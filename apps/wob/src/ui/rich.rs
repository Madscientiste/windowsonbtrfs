use std::{
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

use console::{Color, measure_text_width, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressState, ProgressStyle};

use super::{
    Ui,
    theme::{Badge, Theme, duration, sanitize, wrap},
};
use crate::{
    event::{Event, Status},
    verdict::{self, Verdict},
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
    active: Mutex<Vec<LiveTask>>,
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
            active: Mutex::new(Vec::new()),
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
            active: Mutex::new(Vec::new()),
        }
    }

    #[cfg(test)]
    pub fn set_elapsed(&self, task: &str, seconds: u64) {
        if let Some(live) = self.active.lock().unwrap().iter().find(|l| l.task == task) {
            live.bar.set_length(seconds);
            live.bar.tick();
        }
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> String {
        if let Some(last) = self.active.lock().unwrap().last() {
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
        if let Ok(mut active) = self.active.lock() {
            for live in active.drain(..) {
                live.bar.finish_and_clear();
                self.multi.remove(&live.bar);
            }
        }
    }
}

impl Ui for Rich {
    fn emit(&self, event: &Event) {
        let mut active = self.active.lock().unwrap();
        let theme = &self.theme;
        match event {
            Event::Started { task, log, rerun } => {
                active.push(LiveTask {
                    task: (*task).to_owned(),
                    log: (*log).to_owned(),
                    rerun: rerun.map(str::to_owned),
                    started: Instant::now(),
                    bar: self.make_bar(task),
                    complaint: None,
                    total_lines: 0,
                    tail: Vec::new(),
                });
                self.refresh_bars(&active);
            }
            Event::Output { task, log, line } => {
                let clean = sanitize(line);
                if !clean.trim().is_empty()
                    && let Some(live) = active.iter_mut().find(|l| matches_task(l, task, log))
                {
                    live.total_lines += 1;
                    live.complaint = live.complaint.take().or_else(|| complaint_line(&clean));
                    if live.tail.len() == KEEP_TAIL {
                        live.tail.remove(0);
                    }
                    live.tail.push(clean);
                    self.refresh_bars(&active);
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            } => {
                let live = active
                    .iter()
                    .position(|l| matches_task(l, task, log))
                    .map(|i| {
                        let l = active.remove(i);
                        l.bar.finish_and_clear();
                        self.multi.remove(&l.bar);
                        l
                    });
                let lines = if *ok {
                    let left = format!("{}  {}", theme.badge(Badge::Pass), theme.bold(task));
                    vec![format!(
                        "  {}",
                        theme.leader_line(&left, &theme.dim(&duration(*seconds)))
                    )]
                } else {
                    failure_block(theme, task, *seconds, live.as_ref(), log, *rerun)
                };
                self.emit_lines(&lines);
                self.refresh_bars(&active);
            }
            Event::Check(c) => {
                let b = match c.status {
                    Status::Ok => Badge::Ok,
                    Status::Warning => Badge::Warn,
                    Status::Failed => Badge::Fail,
                };
                let mut lines = vec![format!(
                    "  {}  {:<16}  {}",
                    theme.badge(b),
                    c.name,
                    theme.dim(&c.detail)
                )];
                if let Some(fix) = &c.fix {
                    lines.push(format!("          {}  {fix}", theme.accent("fix")));
                }
                self.emit_lines(&lines);
                if self.steady_tick {
                    sleep(Duration::from_millis(35));
                }
            }
            Event::Item { name, summary, .. } => {
                self.emit_lines(&[format!(
                    "  {} {}",
                    theme.accent(&format!("{name:<24}")),
                    theme.dim(summary)
                )]);
            }
            Event::Group { name, summary } => {
                self.emit_lines(&[format!(
                    "\n  {}  {}\n  {}",
                    theme.accent_bold(name),
                    theme.dim(summary),
                    theme.rule(0)
                )]);
            }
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
            Event::Verdict(r) => {
                let b = match r.verdict {
                    Verdict::Proven => Badge::Proven,
                    Verdict::Unclear => Badge::Unclear,
                    Verdict::StillFails | Verdict::FailsNow => Badge::Fail,
                    _ => Badge::NotProven,
                };
                self.emit_lines(&[format!(
                    "  {}  {}",
                    theme.badge(b),
                    r.lines().join("\n          ")
                )]);
            }
            Event::Summary { ok, message } => {
                let b = theme.badge(if *ok { Badge::Pass } else { Badge::Fail });
                self.emit_lines(&[format!("\n  {b}  {}", theme.bold(message))]);
            }
            Event::Error { message } => {
                for live in active.drain(..) {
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
                let msg = format!("  {}  {}", theme.badge(Badge::Fail), theme.bold(message));
                if self.steady_tick {
                    eprintln!("{msg}");
                } else {
                    self.emit_lines(&[msg]);
                }
            }
        }
    }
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
