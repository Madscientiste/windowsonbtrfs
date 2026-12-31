//! Keeps personal details out of the report. Only values that `facts` picked get here, and each one is cleaned again.

use crate::{event::Event, starts::EVENT_LOG};

/// The names of this computer and of the people who use it.
#[derive(Clone, Debug, Default)]
pub struct Private {
    names: Vec<String>,
}

/// Accounts of Windows itself. They say nothing about a person.
const SYSTEM_NAMES: &[&str] = &[
    "all users",
    "default",
    "default user",
    "defaultuser0",
    "local service",
    "localhost",
    "network service",
    "nt authority",
    "public",
    "system",
    "window manager",
];

impl Private {
    pub fn add(&mut self, name: &str) {
        // "computer.home.lan" is also known as "computer", and "Marie Dupont" as "Marie".
        if SYSTEM_NAMES.contains(&name.trim().to_lowercase().as_str()) {
            return;
        }
        let host = name.split('.').next().unwrap_or_default();
        for name in name.split(' ').chain([name, host]) {
            let name = name.trim().to_lowercase();
            if name.chars().count() > 1
                && !SYSTEM_NAMES.contains(&name.as_str())
                && !self.names.contains(&name)
            {
                self.names.push(name);
            }
        }
        // "john smith" has to go before "john".
        self.names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    }

    pub fn learn(&mut self, events: &[Event]) {
        for event in events {
            let fields: &[&str] = match (event.source.as_str(), event.id) {
                ("User32", 1074) => &["param2", "param7"],
                (EVENT_LOG, 6011) => &["1", "2"],
                _ => continue,
            };
            for value in fields.iter().filter_map(|field| event.get(field)) {
                value.split('\\').for_each(|name| self.add(name));
            }
        }
    }

    pub fn clean(&self, text: &str) -> String {
        let mut rest: String = text
            .chars()
            .map(|c| if changes_the_screen(c) { ' ' } else { c })
            .collect();
        if let Some(at) = personal_path(&rest) {
            rest.truncate(at);
            rest.push_str("(a path)");
        }
        let mut words: Vec<String> = Vec::new();
        for word in rest.split_whitespace() {
            let before = words.last().map(String::as_str).unwrap_or_default();
            words.push(if is_version(before, word) {
                word.to_owned()
            } else {
                clean_word(word)
            });
        }
        self.without_names(&words.join(" "))
    }

    fn without_names(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for name in &self.names {
            let mut from = 0;
            while let Some((start, end)) = find(&text[from..], name) {
                let (start, end) = (from + start, from + end);
                let inside = text[..start].ends_with(char::is_alphanumeric)
                    || text[end..].starts_with(char::is_alphanumeric);
                // A short name such as "al" is also a part of many words.
                if inside && name.chars().count() < 4 {
                    from = end;
                } else {
                    text.replace_range(start..end, "(name)");
                    from = start + "(name)".len();
                }
            }
        }
        text
    }
}

/// Control codes can colour or erase text in a terminal, and the others can make a text run backwards.
fn changes_the_screen(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Windows Update names a driver as "Intel - Display - 31.0.101.21", which looks like an address.
fn is_version(before: &str, word: &str) -> bool {
    let before = before.trim_start_matches('(').to_lowercase();
    let number = word.trim_matches(['(', ')']);
    let public =
        |ip: std::net::Ipv4Addr| !ip.is_private() && !ip.is_link_local() && !ip.is_loopback();
    ["-", "version", "update"].contains(&before.as_str()) && number.parse().is_ok_and(public)
}

/// Finds a lowercase name in a text, whatever its case there.
fn find(text: &str, name: &str) -> Option<(usize, usize)> {
    text.char_indices().find_map(|(start, _)| {
        let mut wanted = name.chars().peekable();
        for (at, c) in text[start..].char_indices() {
            if wanted.peek().is_none() {
                return Some((start, start + at));
            }
            if !c.to_lowercase().all(|c| wanted.next() == Some(c)) {
                return None;
            }
        }
        wanted.peek().is_none().then_some((start, text.len()))
    })
}

/// Where a path begins that is not one of Windows itself. A path can hold spaces, so nobody knows where it ends.
fn personal_path(text: &str) -> Option<usize> {
    text.char_indices().map(|(at, _)| at).find(|&at| {
        let rest = text[at..].to_lowercase().replace('/', "\\");
        let new_word =
            !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '\\' || c == '/');
        let drive = rest.as_bytes().get(1) == Some(&b':') && rest.as_bytes().get(2) == Some(&b'\\');
        let path = if drive { &rest[2..] } else { &rest };
        let own = ["\\windows\\", "\\efi\\", "\\systemroot\\", "\\driver\\"]
            .iter()
            .any(|own| path.starts_with(own));
        new_word && path.starts_with('\\') && path.len() > 1 && !own
    })
}

/// A word can hold more than one value, such as "KEY=1234,5678".
fn clean_word(word: &str) -> String {
    let parts = word.split_inclusive(|c| "=,;()[]{}<>\"'|".contains(c));
    let clean = parts.map(|part| {
        // Windows adds the account to the names of some services, such as "CDPUserSvc_S-1-5-21-1-2-3-1001".
        if let Some(at) = part.to_ascii_lowercase().find("_s-1-") {
            let (name, account) = part.split_at(at + 1);
            let end = account.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
            return format!("{}(account){end}", clean_word(name));
        }
        let bare = part.trim_matches(|c: char| c.is_ascii_punctuation() && c != ':');
        what_it_is(bare).map_or_else(|| part.to_owned(), |what| part.replace(bare, what))
    });
    clean.collect()
}

fn what_it_is(word: &str) -> Option<&'static str> {
    let hex = |c: char| c.is_ascii_hexdigit();
    let groups = |separator: char| word.split(separator).collect::<Vec<_>>();
    let all = |groups: &[&str], len: usize, ok: fn(char) -> bool| {
        groups.iter().all(|g| g.len() == len && g.chars().all(ok))
    };
    let (dashes, colons) = (groups('-'), groups(':'));
    if word.contains('@') && word.contains('.') {
        return Some("(mail)");
    }
    if word.len() > 6 && word.to_uppercase().starts_with("S-1-") {
        return Some("(account)");
    }
    let mac = |groups: &[&str]| groups.len() == 6 && all(groups, 2, |c| c.is_ascii_hexdigit());
    let v4 = |ip: &str| ip.parse::<std::net::Ipv4Addr>().is_ok();
    let address = v4(word) || (colons.len() == 2 && v4(colons[0]));
    if address || mac(&dashes) || mac(&colons) || word.parse::<std::net::Ipv6Addr>().is_ok() {
        return Some("(address)");
    }
    let product_key = dashes.len() == 5 && all(&dashes, 5, |c| c.is_ascii_alphanumeric());
    let recovery_key = dashes.len() == 8 && all(&dashes, 6, |c| c.is_ascii_digit());
    if product_key || recovery_key || (word.len() >= 32 && word.chars().all(|c| hex(c) || c == '-'))
    {
        return Some("(key)");
    }
    None
}
