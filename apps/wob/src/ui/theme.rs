use console::{Color, Style, Term, measure_text_width, strip_ansi_codes, truncate_str};

/// Visual rules shared by every terminal screen of `wob`.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub width: usize,
    pub color: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Pass,
    Fail,
    NoResult,
    Skip,
    Warn,
    Ok,
    Live,
    Wait,
    Unknown,
    Proven,
    NotProven,
    Unclear,
}

impl Theme {
    pub const MARGIN: usize = 2;

    pub fn for_terminal() -> Self {
        let cols = usize::from(Term::stdout().size().1);
        let width = if cols == 0 { 80 } else { cols.clamp(60, 200) };
        Self::new(width, console::colors_enabled())
    }

    pub fn new(width: usize, color: bool) -> Self {
        Self {
            width: width.clamp(60, 200),
            color,
        }
    }

    /// Caps line width so wide terminals stay calm and easy to scan.
    pub fn line_width(&self) -> usize {
        self.width.min(96).saturating_sub(Self::MARGIN)
    }

    fn paint(&self, text: &str, style: Style) -> String {
        style.force_styling(self.color).apply_to(text).to_string()
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint(text, Style::new().bold())
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint(text, Style::new().dim())
    }

    pub fn accent(&self, text: &str) -> String {
        self.paint(text, Style::new().cyan())
    }

    pub fn accent_bold(&self, text: &str) -> String {
        self.paint(text, Style::new().cyan().bold())
    }

    pub fn fg(&self, text: &str, color: Color) -> String {
        self.paint(text, Style::new().fg(color))
    }

    pub fn fg_bold(&self, text: &str, color: Color) -> String {
        self.paint(text, Style::new().fg(color).bold())
    }

    pub fn rail(&self, color: Option<Color>) -> String {
        color.map_or_else(|| self.dim("│"), |c| self.fg("│", c))
    }

    /// Status word on a coloured pill, or bracketed in `NO_COLOR` mode with the same width.
    pub fn badge(&self, badge: Badge) -> String {
        let (word, fg, bg) = match badge {
            Badge::Pass => ("PASS", Color::Black, Color::Green),
            Badge::Fail => ("FAIL", Color::White, Color::Red),
            Badge::NoResult => ("NO RESULT", Color::Black, Color::Yellow),
            Badge::Skip => ("SKIP", Color::Black, Color::Yellow),
            Badge::Warn => ("WARN", Color::Black, Color::Yellow),
            Badge::Ok => (" OK ", Color::Black, Color::Green),
            Badge::Live => ("LIVE", Color::Black, Color::Cyan),
            Badge::Wait => ("WAIT", Color::Black, Color::Yellow),
            Badge::Unknown => ("UNKNOWN", Color::Black, Color::Yellow),
            Badge::Proven => ("PROVEN", Color::Black, Color::Green),
            Badge::NotProven => ("NOT PROVEN", Color::Black, Color::Yellow),
            Badge::Unclear => ("UNCLEAR", Color::Black, Color::Yellow),
        };
        if self.color {
            self.paint(&format!(" {word} "), Style::new().fg(fg).bg(bg).bold())
        } else {
            format!("[{word}]")
        }
    }

    pub fn rule(&self, indent: usize) -> String {
        self.dim(&"─".repeat(self.line_width().saturating_sub(indent)))
    }

    pub fn heading(&self, title: &str, summary: &str) -> Vec<String> {
        let (mut lines, budget) = (vec![String::new()], self.line_width());
        if summary.is_empty() {
            lines.push(format!("  {}", self.accent_bold(title)));
        } else if measure_text_width(title) + 2 + measure_text_width(summary) <= budget {
            lines.push(format!(
                "  {}  {}",
                self.accent_bold(title),
                self.dim(summary)
            ));
        } else {
            lines.push(format!("  {}", self.accent_bold(title)));
            lines.extend(
                wrap(summary, budget)
                    .into_iter()
                    .map(|p| format!("  {}", self.dim(&p))),
            );
        }
        lines.push(format!("  {}", self.rule(0)));
        lines
    }

    pub fn leader_line(&self, left: &str, right: &str) -> String {
        self.spread_line(left, right, Some('.'))
    }

    pub fn spread(&self, left: &str, right: &str) -> String {
        self.spread_line(left, right, None)
    }

    fn spread_line(&self, left: &str, right: &str, fill: Option<char>) -> String {
        let (lw, rw, budget) = (
            measure_text_width(left),
            measure_text_width(right),
            self.line_width(),
        );
        if let Some(ch) = fill
            && lw + rw + 4 <= budget
        {
            return format!(
                "{left} {} {right}",
                self.dim(&ch.to_string().repeat(budget - lw - rw - 2))
            );
        }
        if lw + rw + 2 <= budget {
            return format!("{left}{}{right}", " ".repeat(budget - lw - rw));
        }
        format!(
            "{}  {right}",
            truncate_str(left, budget.saturating_sub(rw + 2), "...")
        )
    }

    /// Prints a label and value on one logical line so commands and paths stay copyable.
    pub fn kv_line(
        &self,
        prefix: &str,
        label: &str,
        label_w: usize,
        value: &str,
        accent: bool,
    ) -> String {
        let rendered = if accent {
            self.accent_bold(value)
        } else {
            self.dim(value)
        };
        format!(
            "{prefix}{}  {rendered}",
            self.dim(&format!("{label:<label_w$}"))
        )
    }

    /// Wraps prose values next to a fixed-width label (never use for commands or paths).
    pub fn kv_prose(&self, prefix: &str, label: &str, label_w: usize, value: &str) -> Vec<String> {
        let val_w = self
            .line_width()
            .saturating_sub(measure_text_width(prefix).saturating_sub(Self::MARGIN) + label_w + 2);
        let wrapped = wrap(value, val_w);
        let pad = " ".repeat(label_w + 2);
        let mut lines = vec![format!(
            "{prefix}{}  {}",
            self.dim(&format!("{label:<label_w$}")),
            wrapped[0]
        )];
        lines.extend(wrapped[1..].iter().map(|p| format!("{prefix}{pad}{p}")));
        lines
    }
}

pub fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        _ => format!("{}m {:02}s", seconds / 60, seconds % 60),
    }
}

/// Strips ANSI escapes and control codes from untrusted test output before printing.
pub fn sanitize(text: &str) -> String {
    strip_ansi_codes(text)
        .chars()
        .filter_map(|c| match c {
            '\t' | '\n' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Wraps plain text on word boundaries to fit `width` columns.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let (width, mut lines, mut cur) = (width.max(12), Vec::new(), String::new());
    for word in text.split_whitespace() {
        if !cur.is_empty() && measure_text_width(&cur) + 1 + measure_text_width(word) <= width {
            cur.push(' ');
            cur.push_str(word);
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        let mut rest = word;
        while measure_text_width(rest) > width {
            let cut = rest
                .char_indices()
                .take_while(|&(i, c)| measure_text_width(&rest[..i + c.len_utf8()]) <= width)
                .last()
                .map_or(rest.len(), |(i, c)| i + c.len_utf8());
            lines.push(rest[..cut.max(1)].to_owned());
            rest = &rest[cut.max(1)..];
        }
        cur.push_str(rest);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}
