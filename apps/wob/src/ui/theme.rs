use console::{Color, Style, Term, measure_text_width, truncate_str};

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
    Skip,
    Warn,
    Ok,
    Live,
    Wait,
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
            Badge::Skip => ("SKIP", Color::Black, Color::Yellow),
            Badge::Warn => ("WARN", Color::Black, Color::Yellow),
            Badge::Ok => (" OK ", Color::Black, Color::Green),
            Badge::Live => ("LIVE", Color::Black, Color::Cyan),
            Badge::Wait => ("WAIT", Color::Black, Color::Yellow),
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

    pub fn leader_line(&self, left: &str, right: &str) -> String {
        self.spread_line(left, right, Some('.'))
    }

    pub fn spread(&self, left: &str, right: &str) -> String {
        self.spread_line(left, right, None)
    }

    fn spread_line(&self, left: &str, right: &str, fill: Option<char>) -> String {
        let lw = measure_text_width(left);
        let rw = measure_text_width(right);
        let budget = self.line_width();
        if let Some(ch) = fill
            && lw + rw + 4 <= budget
        {
            let dots = ch.to_string().repeat(budget - lw - rw - 2);
            return format!("{left} {} {right}", self.dim(&dots));
        }
        if lw + rw + 2 <= budget {
            return format!("{left}{}{right}", " ".repeat(budget - lw - rw));
        }
        let cut = truncate_str(left, budget.saturating_sub(rw + 2), "...");
        format!("{cut}  {right}")
    }

    pub fn kv(&self, indent: usize, label: &str, label_w: usize, value: &str) -> Vec<String> {
        let pad = " ".repeat(indent);
        let val_w = self
            .line_width()
            .saturating_sub(indent - Self::MARGIN + label_w + 2);
        let wrapped = wrap(value, val_w);
        let mut lines = vec![format!(
            "{pad}{}  {}",
            self.dim(&format!("{label:<label_w$}")),
            wrapped[0]
        )];
        let cont = " ".repeat(indent + label_w + 2);
        lines.extend(wrapped[1..].iter().map(|part| format!("{cont}{part}")));
        lines
    }
}

pub fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        _ => format!("{}m {:02}s", seconds / 60, seconds % 60),
    }
}

/// Wraps plain text on word boundaries to fit `width` columns.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(12);
    let (mut lines, mut cur) = (Vec::new(), String::new());
    for word in text.split_whitespace() {
        let w = measure_text_width(word);
        if !cur.is_empty() && measure_text_width(&cur) + 1 + w <= width {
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
                .take_while(|&(i, ch)| measure_text_width(&rest[..i + ch.len_utf8()]) <= width)
                .last()
                .map_or(rest.len(), |(i, ch)| i + ch.len_utf8());
            let (head, tail) = rest.split_at(cut.max(1));
            lines.push(head.to_owned());
            rest = tail;
        }
        cur.push_str(rest);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}
