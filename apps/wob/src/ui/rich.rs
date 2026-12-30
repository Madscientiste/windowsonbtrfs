use std::{
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

use console::{Color, measure_text_width, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

use super::{
    Ui, prove, status,
    theme::{Badge, KvStyle, Theme, duration, sanitize, wrap},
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
            live.bar.set_prefix(self.live_header(&live.task, seconds));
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
            Event::Started { task, log } => {
                state.started_at.get_or_insert_with(Instant::now);
                let bar = self.make_bar(task);
                state.active.push(LiveTask {
                    task: (*task).to_owned(),
                    log: (*log).to_owned(),
                    bar,
                    complaint: None,
                    total_lines: 0,
                    tail: Vec::new(),
                });
                self.refresh_bars(&state.active);
            }
            Event::Output { task, line } => {
                let clean = sanitize(line);
                if clean.trim().is_empty() {
                    return;
                }
                if let Some(live) = state.active.iter_mut().find(|l| l.task == *task) {
                    live.total_lines += 1;
                    if live.complaint.is_none() {
                        live.complaint = complaint_line(&clean);
                    }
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
                    .position(|l| l.task == *task)
                    .map(|pos| {
                        let live = state.active.remove(pos);
                        live.bar.finish_and_clear();
                        self.multi.remove(&live.bar);
                        live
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
                let mut lines = vec![String::new()];
                lines.extend(text.lines().map(sanitize));
                self.emit_lines(&lines);
            }
            Event::Verdict(report) => {
                state.saw_verdict = true;
                self.emit_lines(&prove::render(theme, report));
            }
            Event::Status(report) => {
                self.emit_lines(&status::render(theme, report));
            }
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
                    self.emit_lines(&failure_block(
                        theme,
                        &live.task,
                        0,
                        Some(&live),
                        &live.log,
                        None,
                    ));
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
        return theme.kv_styled("  ", name, 12, summary, KvStyle::Normal);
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
    lines.extend(theme.kv_styled(&format!("  {rail}  "), "next", 4, hint, KvStyle::Accent));
    lines.push(format!("  {}", theme.fg("╰─", Color::Red)));
    lines
}

fn error_hint(message: &str) -> &'static str {
    if message.contains("no test named") {
        "wob test"
    } else if message.contains("no VM named") {
        "wob vm list"
    } else if message.contains("over the limit") || message.contains("of the disk is free") {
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
