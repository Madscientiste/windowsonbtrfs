use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{Write, stdout},
    sync::Mutex,
};

use super::{Ui, theme::duration};
use crate::{
    commands::status::{RunState, StatusReport},
    event::{Event, Status},
};

/// Compact text without colours or movement, for logs and pipes.
#[derive(Default)]
pub struct Plain {
    tasks: Mutex<HashMap<String, (String, Vec<String>)>>,
}

impl Plain {
    fn write_stdout(block: &str) {
        let mut out = stdout().lock();
        let _ = out.write_all(block.as_bytes());
        let _ = out.flush();
    }

    fn dump_pending(&self) {
        let pending: Vec<_> = self.tasks.lock().unwrap().drain().collect();
        if pending.is_empty() {
            return;
        }
        let mut block = String::new();
        for (task, (log, lines)) in pending {
            let _ = writeln!(block, "{task}: interrupted");
            for line in lines {
                let _ = writeln!(block, "  {line}");
            }
            if !log.is_empty() {
                let _ = writeln!(block, "  log: {log}");
            }
        }
        Self::write_stdout(&block);
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        self.dump_pending();
    }
}

impl Ui for Plain {
    fn emit(&self, event: &Event) {
        match event {
            Event::Started { task, log } => {
                self.tasks
                    .lock()
                    .unwrap()
                    .insert((*task).to_owned(), ((*log).to_owned(), Vec::new()));
                Self::write_stdout(&format!("{task}: started (log: {log})\n"));
            }
            Event::Output { task, line } => {
                if !line.trim().is_empty() {
                    self.tasks
                        .lock()
                        .unwrap()
                        .entry((*task).to_owned())
                        .or_default()
                        .1
                        .push((*line).to_owned());
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            } => {
                let lines = self
                    .tasks
                    .lock()
                    .unwrap()
                    .remove(*task)
                    .map_or_default(|(_, lines)| lines);
                let time = duration(*seconds);
                let mut block = String::new();
                if *ok {
                    let _ = writeln!(block, "{task}: passed in {time} (log: {log})");
                    for line in lines.iter().filter(|line| line.starts_with("known: ")) {
                        let _ = writeln!(block, "  {line}");
                    }
                } else {
                    let _ = writeln!(block, "{task}: FAILED in {time}");
                    for line in lines {
                        let _ = writeln!(block, "  {line}");
                    }
                    let _ = writeln!(block, "  log: {log}");
                    if let Some(cmd) = rerun {
                        let _ = writeln!(block, "  again: {cmd}");
                    }
                }
                Self::write_stdout(&block);
            }
            Event::Check(check) => {
                let word = match check.status {
                    Status::Ok => "ok",
                    Status::Warning => "warning",
                    Status::Failed => "FAILED",
                };
                let mut block = format!("{:<8} {:<16} {}\n", word, check.name, check.detail);
                if let Some(fix) = &check.fix {
                    let _ = writeln!(block, "{:<8} fix: {fix}", "");
                }
                Self::write_stdout(&block);
            }
            Event::Item { name, summary, .. } => {
                Self::write_stdout(&format!("{name:<24} {summary}\n"))
            }
            Event::Group { name, summary } => Self::write_stdout(&format!("{name}: {summary}\n")),
            Event::Skipped { task, reason } => {
                Self::write_stdout(&format!("{task}: skipped, {reason}\n"))
            }
            Event::Result { text } => Self::write_stdout(&format!("\n{text}\n")),
            Event::Verdict(report) => {
                Self::write_stdout(&format!("{}\n", report.lines().join("\n")))
            }
            Event::Status(report) => {
                Self::write_stdout(&format!("{}\n", status_lines(report).join("\n")))
            }
            Event::Summary { ok, message } => {
                let word = if *ok { "PASS" } else { "FAIL" };
                Self::write_stdout(&format!("{word}  {message}\n"));
            }
            Event::Hint { text } => Self::write_stdout(&format!("next: {text}\n")),
            Event::Error { message } => {
                self.dump_pending();
                eprintln!("error: {message}");
            }
        }
    }
}

pub fn status_lines(status: &StatusReport) -> Vec<String> {
    let mut lines = vec![format!(
        "lanes: {} of {} used, {} waiting",
        status.lanes_used,
        status.lanes_limit,
        status.waiting.len()
    )];
    for run in &status.runs {
        let word = match run.state {
            RunState::Pass => "PASS",
            RunState::Fail => "FAIL",
            RunState::Running => "LIVE",
            RunState::Unknown => "UNKNOWN",
        };
        lines.push(format!("  {word}  {}", run.task));
    }
    lines
}
