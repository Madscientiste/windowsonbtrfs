use std::{cell::RefCell, thread::sleep, time::Duration};

use console::{Term, style, truncate_str};
use indicatif::{ProgressBar, ProgressStyle};

use super::{Ui, duration, verdict_lines};
use crate::{
    event::{Event, Status},
    verdict::Verdict,
};

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "];
const TAIL: usize = 6;

/// Colours and a live view, for a person at a terminal.
#[derive(Default)]
pub struct Rich {
    live: RefCell<Option<Live>>,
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
        match event {
            Event::Started { task } => *self.live.borrow_mut() = Some(Live::new(task)),
            Event::Output { line } => {
                if let Some(live) = self.live.borrow_mut().as_mut() {
                    live.push(line);
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
            } => {
                let tail = self.live.take().map(|live| {
                    live.bar.finish_and_clear();
                    live.tail
                });
                println!(
                    "{} {} {}",
                    mark(*ok),
                    style(task).bold(),
                    style(duration(*seconds)).dim()
                );
                for line in tail.unwrap_or_default() {
                    println!("  {} {line}", style("│").dim());
                }
                println!("  {} {}", style("log").dim(), style(log).dim());
            }
            Event::Check(check) => {
                let mark = match check.status {
                    Status::Ok => style("ok").green(),
                    Status::Warning => style("! ").yellow(),
                    Status::Failed => style("no").red(),
                };
                println!(
                    "  {} {:<16} {}",
                    mark.bold(),
                    check.name,
                    style(&check.detail).dim()
                );
                if let Some(fix) = &check.fix {
                    println!("    {} {fix}", style("fix").cyan());
                }
                // Lets the eye follow the list.
                sleep(Duration::from_millis(35));
            }
            Event::Item { name, summary, .. } => {
                println!(
                    "  {} {}",
                    style(format!("{name:<40}")).cyan(),
                    style(summary).dim()
                );
            }
            Event::Group { name, summary } => {
                println!("\n{} {}", style(name).bold(), style(summary).dim());
            }
            Event::Skipped { task, reason } => {
                println!(
                    "{} {} {}",
                    style("-").yellow().bold(),
                    style(task).bold(),
                    style(reason).dim()
                );
            }
            Event::Result { text } => println!("\n{text}"),
            Event::Verdict {
                test,
                verdict,
                before,
                now,
                ntfs,
            } => {
                let lines = verdict_lines(test, *verdict, before, now, *ntfs);
                println!(
                    "{} {}",
                    mark(*verdict == Verdict::Proven),
                    lines.join("\n   ")
                );
            }
            Event::Summary { ok, message } => println!("\n{} {}", mark(*ok), style(message).bold()),
            Event::Error { message } => eprintln!("{} {message}", style("no").red().bold()),
        }
    }
}

fn mark(ok: bool) -> console::StyledObject<&'static str> {
    if ok {
        style("ok").green().bold()
    } else {
        style("no").red().bold()
    }
}
