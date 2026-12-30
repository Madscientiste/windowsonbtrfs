use std::{collections::HashMap, sync::Mutex};

use super::{Ui, status, theme::duration};
use crate::event::{Event, Status};

/// Compact text without colours or movement, for logs and pipes.
#[derive(Default)]
pub struct Plain {
    tasks: Mutex<HashMap<String, Vec<String>>>,
}

impl Ui for Plain {
    fn emit(&self, event: &Event) {
        match event {
            Event::Started { task } => {
                self.tasks
                    .lock()
                    .unwrap()
                    .insert((*task).to_owned(), Vec::new());
            }
            Event::Output { task, line } => {
                if !line.trim().is_empty() {
                    self.tasks
                        .lock()
                        .unwrap()
                        .entry((*task).to_owned())
                        .or_default()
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
                let lines = self.tasks.lock().unwrap().remove(*task).unwrap_or_default();
                let time = duration(*seconds);
                if *ok {
                    println!("{task}: passed in {time}");
                    for line in lines.iter().filter(|line| line.starts_with("known: ")) {
                        println!("  {line}");
                    }
                } else {
                    println!("{task}: FAILED in {time}");
                    for line in lines {
                        println!("  {line}");
                    }
                    println!("  log: {log}");
                    if let Some(cmd) = rerun {
                        println!("  again: {cmd}");
                    }
                }
            }
            Event::Check(check) => {
                let word = match check.status {
                    Status::Ok => "ok",
                    Status::Warning => "warning",
                    Status::Failed => "FAILED",
                };
                println!("{:<8} {:<16} {}", word, check.name, check.detail);
                if let Some(fix) = &check.fix {
                    println!("{:<8} fix: {fix}", "");
                }
            }
            Event::Item { name, summary, .. } => println!("{name:<24} {summary}"),
            Event::Group { name, summary } => println!("{name}: {summary}"),
            Event::Skipped { task, reason } => println!("{task}: skipped, {reason}"),
            Event::Result { text } => println!("\n{text}"),
            Event::Verdict(report) => println!("{}", report.lines().join("\n")),
            Event::Status(report) => {
                for line in status::render_plain(report) {
                    println!("{line}");
                }
            }
            Event::Summary { ok, message } => {
                let word = if *ok { "PASS" } else { "FAIL" };
                println!("{word}  {message}");
            }
            Event::Hint { text } => println!("next: {text}"),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
