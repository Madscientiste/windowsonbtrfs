use std::{collections::HashMap, sync::Mutex};

use super::{Ui, theme::duration};
use crate::{
    commands::status::{RunState, StatusReport},
    event::{Event, Status},
};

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
                for line in status_lines(report) {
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

pub fn status_lines(status: &StatusReport) -> Vec<String> {
    let mut lines = vec![format!(
        "lanes: {} of {} used, {} waiting",
        status.lanes_used,
        status.lanes_limit,
        status.waiting.len()
    )];
    for slot in &status.running {
        lines.push(format!("  running: {} (pid {})", slot.task, slot.pid));
    }
    for slot in &status.waiting {
        lines.push(format!("  waiting: {}", slot.task));
    }
    let mut disk = Vec::new();
    match (status.disk.used_mb, status.disk.limit_gb) {
        (Some(mb), Some(limit)) => {
            disk.push(format!("{:.1} GB of {limit} GB limit", mb as f64 / 1024.0))
        }
        (None, Some(limit)) => disk.push(format!("limit {limit} GB")),
        (Some(mb), None) => disk.push(format!("{:.1} GB used", mb as f64 / 1024.0)),
        (None, None) => {}
    }
    if let Some(free) = status.disk.free_gb {
        disk.push(format!("{free} GB free"));
    }
    lines.push(format!(
        "disk: {}",
        if disk.is_empty() {
            "unknown".into()
        } else {
            disk.join(", ")
        }
    ));
    lines.push(format!(
        "storage: {} VMs, {} wob builds",
        status.vms.len(),
        status.builds.len()
    ));
    for run in &status.runs {
        let word = match run.state {
            RunState::Pass => "PASS",
            RunState::Fail => "FAIL",
            RunState::Running => "LIVE",
        };
        lines.push(format!(
            "  {word}  {} ({})",
            run.task,
            duration(run.seconds)
        ));
    }
    lines
}
