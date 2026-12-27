/// The number in a line such as "[====    12.3%    ]", or "12 percent completed".
pub fn percent(line: &str) -> Option<u32> {
    let end = line.find('%').or_else(|| line.find(" percent"))?;
    let start = line[..end]
        .rfind(|c: char| !c.is_ascii_digit() && c != '.')
        .map_or(0, |i| i + 1);
    line[start..end]
        .parse::<f32>()
        .ok()
        .map(|percent| percent as u32)
}

#[cfg(test)]
mod tests {
    use super::percent;

    #[test]
    fn progress_is_read_from_the_tools_lines() {
        assert_eq!(percent("[=====      12.3%                ] "), Some(12));
        assert_eq!(percent("100 percent completed."), Some(100));
        assert_eq!(percent("The operation completed successfully."), None);
        assert_eq!(percent("% of nothing"), None);
    }
}
