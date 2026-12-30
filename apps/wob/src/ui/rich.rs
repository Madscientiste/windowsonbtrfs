use std::{sync::Mutex, thread::sleep, time::Duration};

use console::{Term, measure_text_width, style, truncate_str};
use indicatif::{ProgressBar, ProgressStyle};

use super::{
    Ui,
    theme::{Badge, Theme, duration, wrap},
};
use crate::{
    event::{Event, Status},
    verdict::Verdict,
};

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "];
const TAIL: usize = 6;

/// Colours and a live view, for a person at a terminal.
pub struct Rich {
    theme: Theme,
    live: Mutex<Option<Live>>,
    #[cfg(test)]
    captured: Mutex<Option<Vec<String>>>,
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
            live: Mutex::new(None),
            #[cfg(test)]
            captured: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn captured(theme: Theme) -> Self {
        Self {
            theme,
            live: Mutex::new(None),
            captured: Mutex::new(Some(Vec::new())),
        }
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> String {
        self.captured
            .lock()
            .unwrap()
            .as_deref()
            .unwrap_or_default()
            .join("\n")
    }

    fn emit_lines(&self, lines: &[String]) {
        #[cfg(test)]
        if let Some(buf) = self.captured.lock().unwrap().as_mut() {
            buf.extend(lines.iter().cloned());
            return;
        }
        for line in lines {
            println!("{line}");
        }
    }
}

/// The running task, with its last few lines of output below it.
struct Live {
    bar: ProgressBar,
    tail: Vec<String>,
}

impl Live {
    fn new(task: &str) -> Self {
        let bar = ProgressBar::new_spinner().with_prefix(task.to_owned());
        bar.set_style(
            ProgressStyle::with_template("{spinner:.cyan} {prefix:.bold} {elapsed:.dim}{msg}")
                .expect("the template is valid")
                .tick_strings(FRAMES),
        );
        bar.enable_steady_tick(Duration::from_millis(80));
        Self {
            bar,
            tail: Vec::new(),
        }
    }

    fn push(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        if self.tail.len() == TAIL {
            self.tail.remove(0);
        }
        self.tail.push(line.to_owned());
        let width = usize::from(Term::stdout().size().1).saturating_sub(5);
        let lines = self.tail.iter().map(|line| {
            format!(
                "\n  {} {}",
                style("│").dim(),
                style(truncate_str(line, width, "...")).dim()
            )
        });
        self.bar.set_message(lines.collect::<String>());
    }
}

impl Ui for Rich {
    fn emit(&self, event: &Event) {
        let theme = &self.theme;
        match event {
            Event::Started { task } => *self.live.lock().unwrap() = Some(Live::new(task)),
            Event::Output { line, .. } => {
                if let Some(live) = self.live.lock().unwrap().as_mut() {
                    live.push(line);
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            } => {
                let tail = self.live.lock().unwrap().take().map(|live| {
                    live.bar.finish_and_clear();
                    live.tail
                });
                let badge = theme.badge(if *ok { Badge::Pass } else { Badge::Fail });
                let left = format!("{badge}  {}", theme.bold(task));
                let mut lines = vec![format!(
                    "  {}",
                    theme.leader_line(&left, &theme.dim(&duration(*seconds)))
                )];
                if !*ok {
                    for line in tail.unwrap_or_default() {
                        lines.push(format!("  {}  {line}", theme.dim("│")));
                    }
                    lines.push(format!("  {}  {}", theme.dim("log"), theme.dim(log)));
                    if let Some(cmd) = rerun {
                        lines.push(format!("  {}  {}", theme.dim("again"), theme.accent(cmd)));
                    }
                }
                self.emit_lines(&lines);
            }
            Event::Check(check) => {
                let badge = match check.status {
                    Status::Ok => Badge::Ok,
                    Status::Warning => Badge::Warn,
                    Status::Failed => Badge::Fail,
                };
                let gap = " ".repeat(16usize.saturating_sub(measure_text_width(check.name)));
                let mut lines = vec![format!(
                    "  {}  {}{gap}  {}",
                    theme.badge(badge),
                    theme.bold(check.name),
                    theme.dim(&check.detail)
                )];
                if let Some(fix) = &check.fix {
                    lines.push(format!("          {}  {fix}", theme.accent("fix")));
                }
                self.emit_lines(&lines);
                sleep(Duration::from_millis(35));
            }
            Event::Item {
                kind,
                name,
                summary,
            } => self.emit_lines(&format_item(theme, kind, name, summary)),
            Event::Group { name, summary } => self.emit_lines(&format_group(theme, name, summary)),
            Event::Skipped { task, reason } => {
                let left = format!("{}  {}", theme.badge(Badge::Skip), theme.bold(task));
                self.emit_lines(&[format!(
                    "  {}",
                    theme.leader_line(&left, &theme.dim(reason))
                )]);
            }
            Event::Result { text } => {
                let mut lines = vec![String::new()];
                lines.extend(text.lines().map(str::to_owned));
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
                let badge = theme.badge(Badge::Fail);
                eprintln!("  {badge}  {}", theme.bold(message));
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
    } else if kind == "test" {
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
