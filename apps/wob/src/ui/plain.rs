use super::{Ui, duration, verdict_lines};
use crate::event::{Event, Status};

/// Text without colours or movement, for logs and pipes.
pub struct Plain;

impl Ui for Plain {
    fn emit(&self, event: &Event) {
        match event {
            Event::Started { task } => println!("{task}: started"),
            Event::Output { line } => println!("  {line}"),
            Event::Finished {
                task,
                ok,
                seconds,
                log,
            } => {
                let word = if *ok { "passed" } else { "FAILED" };
                println!("{task}: {word} in {}\nlog: {log}", duration(*seconds));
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
            Event::Item { name, summary, .. } => println!("{name:<40} {summary}"),
            Event::Group { name, summary } => println!("{name}: {summary}"),
            Event::Skipped { task, reason } => println!("{task}: skipped, {reason}"),
            Event::Result { text } => println!("\n{text}"),
            Event::Verdict {
                test,
                verdict,
                before,
                now,
                ntfs,
            } => {
                for line in verdict_lines(test, *verdict, before, now, *ntfs) {
                    println!("{line}");
                }
            }
            Event::Summary { message, .. } => println!("{message}"),
            Event::Error { message } => eprintln!("error: {message}"),
        }
    }
}
