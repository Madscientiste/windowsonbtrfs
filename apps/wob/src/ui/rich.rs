use std::{sync::Mutex, thread::sleep, time::Duration};

use console::{Term, style, truncate_str};
use indicatif::{ProgressBar, ProgressStyle};

use super::{
    Ui,
    theme::{Badge, Theme, duration, sanitize},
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
}

impl Default for Rich {
    fn default() -> Self {
        Self {
            theme: Theme::for_terminal(),
            live: Mutex::new(None),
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
            Event::Started { task, .. } => *self.live.lock().unwrap() = Some(Live::new(task)),
            Event::Output { line, .. } => {
                let clean = sanitize(line);
                if let Some(live) = self.live.lock().unwrap().as_mut() {
                    live.push(&clean);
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
                println!(
                    "  {}",
                    theme.leader_line(&left, &theme.dim(&duration(*seconds)))
                );
                if !*ok {
                    for line in tail.unwrap_or_default() {
                        println!("  {}  {line}", theme.dim("│"));
                    }
                    println!("  {}  {}", theme.dim("log"), theme.dim(log));
                    if let Some(cmd) = rerun {
                        println!("  {}  {}", theme.dim("again"), theme.accent(cmd));
                    }
                }
            }
            Event::Check(check) => {
                let badge = match check.status {
                    Status::Ok => Badge::Ok,
                    Status::Warning => Badge::Warn,
                    Status::Failed => Badge::Fail,
                };
                println!(
                    "  {}  {:<16}  {}",
                    theme.badge(badge),
                    check.name,
                    theme.dim(&check.detail)
                );
                if let Some(fix) = &check.fix {
                    println!("    {} {fix}", theme.accent("fix"));
                }
                // Lets the eye follow the list.
                sleep(Duration::from_millis(35));
            }
            Event::Item { name, summary, .. } => {
                println!(
                    "  {} {}",
                    theme.accent(&format!("{name:<24}")),
                    theme.dim(summary)
                );
            }
            Event::Group { name, summary } => {
                println!(
                    "\n  {}  {}\n  {}",
                    theme.accent_bold(name),
                    theme.dim(summary),
                    theme.rule(0)
                );
            }
            Event::Skipped { task, reason } => {
                let left = format!("{}  {}", theme.badge(Badge::Skip), theme.bold(task));
                println!("  {}", theme.leader_line(&left, &theme.dim(reason)));
            }
            Event::Result { text } => {
                println!();
                for line in text.lines() {
                    println!("{}", sanitize(line));
                }
            }
            Event::Verdict(report) => {
                let badge = match report.verdict {
                    Verdict::Proven => Badge::Proven,
                    Verdict::Unclear => Badge::Unclear,
                    Verdict::StillFails | Verdict::FailsNow => Badge::Fail,
                    _ => Badge::NotProven,
                };
                println!("  {}  {}", theme.badge(badge), report.lines().join("\n   "));
            }
            Event::Summary { ok, message } => {
                let badge = theme.badge(if *ok { Badge::Pass } else { Badge::Fail });
                println!("\n  {badge}  {}", theme.bold(message));
            }
            Event::Error { message } => {
                if let Some(live) = self.live.lock().unwrap().take() {
                    live.bar.finish_and_clear();
                    for line in live.tail {
                        eprintln!("  {}  {line}", theme.dim("│"));
                    }
                }
                eprintln!("  {}  {message}", theme.badge(Badge::Fail));
            }
        }
    }
}
