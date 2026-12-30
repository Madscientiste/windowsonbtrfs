use std::{sync::Mutex, thread::sleep, time::Duration};

use console::{Color, measure_text_width, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

use super::{
    Ui,
    theme::{Badge, KvStyle, Theme, duration, sanitize, wrap},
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
            live.bar.set_prefix(self.live_header(&live.task, seconds));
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
        if lines.is_empty() {
            return;
        }
        if !self.multi.is_hidden() {
            let _ = self.multi.println(lines.join("\n"));
        } else {
            lines.iter().for_each(|line| println!("{line}"));
        }
    }

    fn live_header(&self, task: &str, seconds: u64) -> String {
        let (left, right) = (self.theme.bold(task), self.theme.dim(&duration(seconds)));
        let budget = self.theme.line_width().saturating_sub(8);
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

    fn refresh_bars(&self, active: &[LiveTask]) {
        let max_tail = if active.len() <= 1 { 4 } else { 2 };
        let inner_w = self.theme.line_width().saturating_sub(8);
        for live in active {
            let start = live.tail.len().saturating_sub(max_tail);
            let msg: String = live.tail[start..]
                .iter()
                .map(|l| {
                    format!(
                        "\n    {}     {}",
                        self.theme.rail(None),
                        self.theme.dim(&truncate_str(l.trim(), inner_w, "..."))
                    )
                })
                .collect();
            live.bar.set_message(msg);
            if !self.steady_tick {
                live.bar.tick();
            }
        }
    }

    fn make_bar(&self, task: &str) -> ProgressBar {
        let bar = self
            .multi
            .add(ProgressBar::new_spinner().with_prefix(self.theme.bold(task)));
        let frames: Vec<String> = FRAMES.iter().map(|f| self.theme.accent(f)).collect();
        let refs: Vec<&str> = frames.iter().map(String::as_str).collect();
        let tpl = if self.steady_tick {
            "    {spinner}     {prefix}  {elapsed}{msg}"
        } else {
            "    {spinner}     {prefix}{msg}"
        };
        bar.set_style(
            ProgressStyle::with_template(tpl)
                .unwrap()
                .tick_strings(&refs),
        );
        if self.steady_tick {
            bar.enable_steady_tick(Duration::from_millis(80));
        } else {
            bar.set_prefix(self.live_header(task, 0));
            bar.tick();
        }
        bar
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
            Event::Started { task, log } => {
                let bar = self.make_bar(task);
                active.push(LiveTask {
                    task: (*task).to_owned(),
                    log: (*log).to_owned(),
                    bar,
                    complaint: None,
                    total_lines: 0,
                    tail: Vec::new(),
                });
                self.refresh_bars(&active);
            }
            Event::Output { task, line } => {
                let clean = sanitize(line);
                if clean.trim().is_empty() {
                    return;
                }
                if let Some(live) = active.iter_mut().find(|l| l.task == *task) {
                    live.total_lines += 1;
                    if live.complaint.is_none() {
                        live.complaint = complaint_line(&clean);
                    }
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
                let live = active.iter().position(|l| l.task == *task).map(|pos| {
                    let live = active.remove(pos);
                    live.bar.finish_and_clear();
                    self.multi.remove(&live.bar);
                    live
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
            Event::Check(check) => {
                let badge = match check.status {
                    Status::Ok => Badge::Ok,
                    Status::Warning => Badge::Warn,
                    Status::Failed => Badge::Fail,
                };
                let mut lines = vec![format!(
                    "  {}  {:<16}  {}",
                    theme.badge(badge),
                    check.name,
                    theme.dim(&check.detail)
                )];
                if let Some(fix) = &check.fix {
                    lines.push(format!("          {}  {fix}", theme.accent("fix")));
                }
                self.emit_lines(&lines);
                if self.steady_tick {
                    sleep(Duration::from_millis(35));
                }
            }
            Event::Item { name, summary, .. } => self.emit_lines(&[format!(
                "  {} {}",
                theme.accent(&format!("{name:<24}")),
                theme.dim(summary)
            )]),
            Event::Group { name, summary } => self.emit_lines(&theme.heading(name, summary)),
            Event::Skipped { task, reason } => {
                let left = format!("{}  {}", theme.badge(Badge::Skip), theme.bold(task));
                self.emit_lines(&[format!(
                    "  {}",
                    theme.leader_line(&left, &theme.dim(reason))
                )]);
            }
            Event::Result { text } => {
                let mut lines = vec![String::new()];
                lines.extend(text.lines().map(sanitize));
                self.emit_lines(&lines);
            }
            Event::Verdict(report) => {
                let badge = match report.verdict {
                    Verdict::Proven => Badge::Proven,
                    Verdict::Unclear => Badge::Unclear,
                    Verdict::StillFails | Verdict::FailsNow => Badge::Fail,
                    _ => Badge::NotProven,
                };
                self.emit_lines(&[format!(
                    "  {}  {}",
                    theme.badge(badge),
                    report.lines().join("\n          ")
                )]);
            }
            Event::Summary { ok, message } => {
                let badge = theme.badge(if *ok { Badge::Pass } else { Badge::Fail });
                self.emit_lines(&[String::new(), format!("  {badge}  {}", theme.bold(message))]);
            }
            Event::Error { message } => {
                for live in active.drain(..) {
                    live.bar.finish_and_clear();
                    self.multi.remove(&live.bar);
                    self.emit_lines(&failure_block(
                        theme,
                        &live.task,
                        0,
                        Some(&live),
                        &live.log,
                        None,
                    ));
                }
                let wrapped = wrap(message, theme.line_width().saturating_sub(8));
                let mut lines = vec![format!(
                    "  {}  {}",
                    theme.badge(Badge::Fail),
                    theme.bold(&wrapped[0])
                )];
                lines.extend(wrapped[1..].iter().map(|part| format!("          {part}")));
                if self.steady_tick {
                    lines.iter().for_each(|line| eprintln!("{line}"));
                } else {
                    self.emit_lines(&lines);
                }
            }
        }
    }
}

fn failure_block(
    theme: &Theme,
    task: &str,
    seconds: u64,
    live: Option<&LiveTask>,
    log: &str,
    rerun: Option<&str>,
) -> Vec<String> {
    let left = format!("{}  {}", theme.badge(Badge::Fail), theme.bold(task));
    let rail = theme.rail(Some(Color::Red));
    let prefix = format!("  {rail}  ");
    let inner_w = theme.line_width().saturating_sub(3);
    let mut lines = vec![
        format!(
            "  {}",
            theme.leader_line(&left, &theme.dim(&duration(seconds)))
        ),
        format!("  {rail}"),
    ];
    let tail = live.map_or(&[][..], |l| l.tail.as_slice());
    let total_lines = live.map_or(0, |l| l.total_lines);
    let fallback = tail
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| verdict::clean(l));
    let complaint = live
        .and_then(|l| l.complaint.as_deref())
        .or(fallback.as_deref());
    if let Some(msg) = complaint {
        let shown = strip_fail_prefix(msg);
        lines.extend(
            wrap(shown, inner_w)
                .into_iter()
                .map(|p| format!("{prefix}{}", theme.fg_bold(&p, Color::Red))),
        );
    }
    let details: Vec<&String> = tail
        .iter()
        .filter(|l| complaint.is_none_or(|m| verdict::clean(l) != m))
        .collect();
    let omitted = total_lines
        .saturating_sub(usize::from(complaint.is_some()))
        .saturating_sub(details.len());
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
        lines.extend(details.iter().map(|l| {
            format!(
                "{prefix}{}",
                theme.dim(&truncate_str(l.trim(), inner_w, "..."))
            )
        }));
    }
    lines.push(format!("  {rail}"));
    if !log.is_empty() {
        lines.extend(theme.kv_styled(&prefix, "log", 5, log, KvStyle::Dim));
    }
    if let Some(cmd) = rerun {
        lines.extend(theme.kv_styled(&prefix, "again", 5, cmd, KvStyle::Accent));
    }
    lines.push(format!("  {}", theme.fg("╰─", Color::Red)));
    lines.push(String::new());
    lines
}

fn complaint_line(line: &str) -> Option<String> {
    (verdict::is_failure_line(line) || line.contains("error:"))
        .then(|| verdict::clean(line))
        .filter(|line| !line.is_empty())
}

pub(crate) fn strip_fail_prefix(text: &str) -> &str {
    let rest = text
        .strip_prefix("FAIL:")
        .or_else(|| text.strip_prefix("FAIL "))
        .unwrap_or(text)
        .trim_start();
    if rest.is_empty() { text } else { rest }
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct MemTerm {
    width: u16,
    inner: std::sync::Arc<Mutex<(Vec<String>, usize)>>,
}

#[cfg(test)]
impl MemTerm {
    fn new(width: u16) -> Self {
        Self {
            width,
            inner: std::sync::Arc::new(Mutex::new((Vec::new(), 0))),
        }
    }
    fn text(&self) -> String {
        let (lines, _) = &*self.inner.lock().unwrap();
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
        self.width
    }
    fn height(&self) -> u16 {
        200
    }
    fn move_cursor_up(&self, n: usize) -> std::io::Result<()> {
        let mut s = self.inner.lock().unwrap();
        s.1 = s.1.saturating_sub(n);
        Ok(())
    }
    fn move_cursor_down(&self, n: usize) -> std::io::Result<()> {
        self.inner.lock().unwrap().1 += n;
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
        let mut s = self.inner.lock().unwrap();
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
        let mut s = self.inner.lock().unwrap();
        if text != "\r"
            && s.0
                .get(s.1)
                .is_some_and(|cur| measure_text_width(cur) >= usize::from(self.width))
        {
            s.1 += 1;
        }
        for ch in text.chars() {
            let row = s.1;
            if row >= s.0.len() {
                s.0.resize(row + 1, String::new());
            }
            match ch {
                '\r' => s.0[row].clear(),
                '\n' => s.1 += 1,
                _ => s.0[row].push(ch),
            }
        }
        Ok(())
    }
}
