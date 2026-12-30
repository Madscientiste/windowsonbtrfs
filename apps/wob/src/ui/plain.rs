use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{IsTerminal, Write, stdout},
    sync::Mutex,
};

use super::{
    Ui,
    theme::{duration, sanitize},
};
use crate::event::{Event, Status};

type Pending = (String, Option<String>, Vec<String>);

/// Compact text without colours or movement, for logs, pipes, and `TERM=dumb`.
#[derive(Default)]
pub struct Plain {
    tasks: Mutex<HashMap<String, Pending>>,
}

impl Plain {
    fn write_stdout(block: &str) {
        let mut out = stdout().lock();
        let _ = out.write_all(block.as_bytes());
        let _ = out.flush();
    }

    fn clean(text: &str) -> String {
        if stdout().is_terminal() {
            sanitize(text)
        } else {
            text.to_owned()
        }
    }

    fn dump_pending(&self) {
        let pending: Vec<_> = self.tasks.lock().unwrap().drain().collect();
        if pending.is_empty() {
            return;
        }
        let mut block = String::new();
        for (log, (task, rerun, lines)) in pending {
            let _ = writeln!(block, "{task}: interrupted");
            for line in lines {
                let _ = writeln!(block, "  {line}");
            }
            if !log.is_empty() {
                let _ = writeln!(block, "  log: {log}");
            }
            if let Some(cmd) = rerun {
                let _ = writeln!(block, "  again: {cmd}");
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
            Event::Started { task, log, rerun } => {
                let key = if log.is_empty() { *task } else { *log };
                self.tasks.lock().unwrap().insert(
                    key.to_owned(),
                    ((*task).to_owned(), rerun.map(str::to_owned), Vec::new()),
                );
                Self::write_stdout(&format!("{task}: started (log: {log})\n"));
            }
            Event::Output { task, log, line } => {
                let line = Self::clean(line);
                if !line.trim().is_empty() {
                    let key = if log.is_empty() { *task } else { *log };
                    self.tasks
                        .lock()
                        .unwrap()
                        .entry(key.to_owned())
                        .or_insert_with(|| ((*task).to_owned(), None, Vec::new()))
                        .2
                        .push(line);
                }
            }
            Event::Finished {
                task,
                ok,
                seconds,
                log,
                rerun,
            } => {
                let key = if log.is_empty() { *task } else { *log };
                let lines = self
                    .tasks
                    .lock()
                    .unwrap()
                    .remove(key)
                    .map_or_default(|p| p.2);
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
                let mut block = format!("{word:<8} {:<16} {}\n", check.name, check.detail);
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
            Event::Result { text } => {
                let body: Vec<_> = text.lines().map(Self::clean).collect();
                Self::write_stdout(&format!("\n{}\n", body.join("\n")));
            }
            Event::Verdict(report) => {
                Self::write_stdout(&format!("{}\n", report.lines().join("\n")))
            }
            Event::Status(r) => Self::write_stdout(&format!(
                "lanes: {} of {} used, {} waiting, {} runs\n",
                r.lanes_used,
                r.lanes_limit,
                r.waiting.len(),
                r.runs.len()
            )),
            Event::Summary { ok, message } => Self::write_stdout(&format!(
                "{}  {message}\n",
                if *ok { "PASS" } else { "FAIL" }
            )),
            Event::Hint { text } => Self::write_stdout(&format!("next: {text}\n")),
            Event::Error { message } => {
                self.dump_pending();
                eprintln!("error: {message}");
            }
        }
    }
}
