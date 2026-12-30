//! Shows a report in a terminal, in the style of `wob`.

use console::{Color, Style, measure_text_width};

use crate::{
    facts::Fact,
    report::{Entry, Loader, Outcome, Report},
};

/// How many starts the short list shows.
const RECENT: usize = 5;
const LABEL: usize = 14;

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub width: usize,
    pub color: bool,
}

impl Screen {
    /// The answer, then the start that it is about, then the last few starts.
    pub fn one(&self, report: &Report) -> String {
        let mut lines = self.answer(report);
        if let Some(entry) = report.about.and_then(|ago| report.starts.get(ago)) {
            lines.extend(self.details(entry));
        }
        if report.starts.len() > 1 {
            lines.extend(self.table(&report.starts[..report.starts.len().min(RECENT)]));
            lines.push(self.dim(
                "  See all of them with --list, and one of them with --start and its number.",
            ));
        }
        lines.push(self.time_zone(report));
        lines.extend(self.missing(report));
        finish(lines)
    }

    pub fn list(&self, report: &Report) -> String {
        let mut lines = self.table(&report.starts);
        lines.push(self.time_zone(report));
        lines.extend(self.missing(report));
        finish(lines)
    }

    fn time_zone(&self, report: &Report) -> String {
        self.dim(&format!("  All times are in {}.", report.time_zone))
    }

    fn answer(&self, report: &Report) -> Vec<String> {
        let pill = self.pill(report.outcome);
        let indent = measure_text_width(&pill) + 4;
        let mut lines = vec![String::new()];
        for (i, part) in self.wrap(&report.answer, indent).into_iter().enumerate() {
            let start = if i == 0 {
                format!("  {pill}  ")
            } else {
                " ".repeat(indent)
            };
            lines.push(start + &self.paint(&part, Style::new().bold()));
        }
        for part in report.note.iter().flat_map(|note| self.wrap(note, indent)) {
            lines.push(" ".repeat(indent) + &part);
        }
        lines
    }

    fn details(&self, entry: &Entry) -> Vec<String> {
        let began = entry.began.as_deref().unwrap_or("at an unknown time");
        let ago = match entry.ago {
            0 => "the last start".into(),
            1 => "1 start ago".into(),
            n => format!("{n} starts ago"),
        };
        let mut lines = self.heading(&format!("Start of {began}"), &ago);
        match &entry.loader {
            Some(loader) => lines.extend(self.loader(loader)),
            None => lines.extend(self.row("Boot loader", "its log has nothing about this start")),
        }
        if entry.woke {
            lines.extend(self.row("Windows", "went on from hibernation"));
        }
        if !entry.crash_parameters.is_empty() {
            lines.extend(self.row("Crash details", &entry.crash_parameters.join(", ")));
        }
        let (usual, new): (Vec<_>, Vec<_>) = entry.problems.iter().partition(|p| p.usual);
        lines.extend(self.facts("Problems", &new, "none that Windows wrote down"));
        if !usual.is_empty() {
            lines.extend(self.facts("As usual", &usual, ""));
            lines.push(self.dim(&format!(
                "{}The last good start had these too.",
                " ".repeat(LABEL + 4)
            )));
        }
        if let Some(since) = &entry.changes_since
            && (entry.outcome != Outcome::Good || !entry.changes.is_empty())
        {
            let changes: Vec<_> = entry.changes.iter().collect();
            lines.extend(self.facts("What changed", &changes, "nothing that Windows wrote down"));
            lines.push(self.dim(&format!(
                "{}Since the last good start, {since}.",
                " ".repeat(LABEL + 4)
            )));
        }
        lines
    }

    fn loader(&self, loader: &Loader) -> Vec<String> {
        let facts = [
            ("start", Some(loader.number.to_string())),
            ("version", loader.version.clone()),
            ("Secure Boot", loader.secure_boot.clone()),
            ("choice", loader.choice.clone()),
            ("options", loader.options.clone()),
            ("started by", loader.started_by.clone()),
        ];
        let facts: Vec<_> = facts
            .into_iter()
            .filter_map(|(name, value)| Some(format!("{name} {}", value?)))
            .collect();
        let mut lines = self.row("Boot loader", &facts.join(", "));
        for step in &loader.steps {
            let text = format!("{:7.2} s  {}", step.seconds, step.text);
            lines.push(format!("{}{text}", " ".repeat(LABEL + 4)));
        }
        for error in &loader.errors {
            lines.extend(self.row("", &format!("a step failed: {error}")));
        }
        if loader.last_line_cut {
            lines.push(format!(
                "{}The next line is only half written.",
                " ".repeat(LABEL + 4)
            ));
        }
        lines
    }

    fn facts(&self, label: &str, facts: &[&Fact], none: &str) -> Vec<String> {
        if facts.is_empty() {
            return self.row(label, none);
        }
        let texts = facts.iter().map(|fact| {
            let time = fact
                .time
                .as_deref()
                .and_then(|t| t.get(5..16))
                .unwrap_or("");
            let times = if fact.times > 1 {
                format!(" ({} times)", fact.times)
            } else {
                String::new()
            };
            format!("{time}  {}{times}", fact.text)
        });
        texts
            .enumerate()
            .flat_map(|(i, text)| self.row(if i == 0 { label } else { "" }, &text))
            .collect()
    }

    fn table(&self, starts: &[Entry]) -> Vec<String> {
        let mut lines = self.heading("Starts", "the newest first, 0 is the last one");
        for entry in starts {
            let pill = self.pill(entry.outcome);
            let began = entry.began.as_deref().unwrap_or("unknown time");
            let before = format!("  {:>3}  {began:<19}  {pill}  ", entry.ago);
            let indent = measure_text_width(&before);
            for (i, part) in self.wrap(&entry.short, indent).into_iter().enumerate() {
                lines.push(if i == 0 {
                    before.clone() + &part
                } else {
                    " ".repeat(indent) + &part
                });
            }
        }
        lines
    }

    fn missing(&self, report: &Report) -> Vec<String> {
        if report.missing.is_empty() {
            return vec![];
        }
        let mut lines = self.heading("What we could not read", "");
        for text in &report.missing {
            lines.extend(
                self.wrap(text, 2)
                    .into_iter()
                    .map(|part| format!("  {part}")),
            );
        }
        lines
    }

    fn heading(&self, title: &str, more: &str) -> Vec<String> {
        let line = if self.color { "\u{2500}" } else { "-" };
        let title = self.paint(title, Style::new().cyan().bold());
        vec![
            String::new(),
            format!("  {title}  {}", self.dim(more))
                .trim_end()
                .to_owned(),
            format!("  {}", self.dim(&line.repeat(self.line_width() - 2))),
        ]
    }

    fn row(&self, label: &str, text: &str) -> Vec<String> {
        let parts = self.wrap(text, LABEL + 4).into_iter().enumerate();
        let label = |i| if i == 0 { label } else { "" };
        parts
            .map(|(i, part)| format!("  {}  {part}", self.dim(&format!("{:<LABEL$}", label(i)))))
            .collect()
    }

    /// All pills have the same width, so the words behind them line up.
    fn pill(&self, outcome: Outcome) -> String {
        let (word, fg, bg) = match outcome {
            Outcome::Good => ("  OK   ", Color::Black, Color::Green),
            Outcome::Crashed => ("CRASHED", Color::White, Color::Red),
            Outcome::Stopped => ("STOPPED", Color::White, Color::Red),
            Outcome::Menu => (" MENU  ", Color::Black, Color::Yellow),
            Outcome::Unknown => ("UNCLEAR", Color::Black, Color::Yellow),
        };
        if self.color {
            self.paint(&format!(" {word} "), Style::new().fg(fg).bg(bg).bold())
        } else {
            format!("[{word}]")
        }
    }

    fn dim(&self, text: &str) -> String {
        self.paint(text, Style::new().dim())
    }

    fn paint(&self, text: &str, style: Style) -> String {
        style.force_styling(self.color).apply_to(text).to_string()
    }

    fn line_width(&self) -> usize {
        self.width.clamp(60, 96)
    }

    fn wrap(&self, text: &str, indent: usize) -> Vec<String> {
        let width = self.line_width().saturating_sub(indent).max(20);
        let mut lines = vec![String::new()];
        for word in text.split_whitespace() {
            let Some(line) = lines.last_mut() else { break };
            if !line.is_empty() && measure_text_width(line) + 1 + measure_text_width(word) > width {
                lines.push(word.to_owned());
            } else {
                line.push_str(if line.is_empty() { "" } else { " " });
                line.push_str(word);
            }
        }
        lines
    }
}

fn finish(lines: Vec<String>) -> String {
    let lines: Vec<_> = lines.iter().map(|line| line.trim_end()).collect();
    lines.join("\n") + "\n"
}
