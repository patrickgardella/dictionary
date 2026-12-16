//! Match a citation before wrapping removes repeated parent labels.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, PartialEq, Eq)]
pub enum Miss {
    Ambiguous,
    Missing,
}

/// Return the zero-based source line. Different subsenses of the same requested
/// parent are one destination, but different omitted parts are not.
pub fn resolve<'a>(lines: impl Iterator<Item = &'a str>, sense: &str) -> Result<usize, Miss> {
    static PARTS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:(?:[A-Z]|[IVXLCDM]+)\. )+").unwrap());
    let citation = format!("{sense}. ");
    let required = PARTS.find(&citation).map_or("", |m| m.as_str());
    let tail = citation[required.len()..].trim_end_matches(". ");
    if sense.is_empty() {
        return Err(Miss::Missing);
    }
    let mut found = None;
    for (index, line) in lines.enumerate().skip(1) {
        let parts = PARTS.find(line).map_or("", |m| m.as_str());
        let mut labels = parts.split_terminator(". ");
        let mut matched = 0;
        for label in required.split_terminator(". ") {
            if !labels.any(|part| part == label) {
                break;
            }
            matched += label.len() + 2;
        }
        if matched != required.len() {
            continue;
        }
        let group = if tail.is_empty() {
            // A reference to a whole part may open at its first child.
            &parts[..parts.len() - labels.map(|s| s.len() + 2).sum::<usize>()]
        } else {
            let Some(rest) = line[parts.len()..].strip_prefix(tail) else {
                continue;
            };
            if !(rest.starts_with(". ")
                || (tail.ends_with(|c: char| c.is_ascii_digit())
                    && rest.starts_with(|c: char| c.is_ascii_lowercase())
                    && rest[1..].starts_with(". ")))
            {
                continue;
            }
            parts
        };
        match found {
            Some((_, old)) if old != group => return Err(Miss::Ambiguous),
            None => found = Some((index, group)),
            _ => {}
        }
    }
    found.map(|(index, _)| index).ok_or(Miss::Missing)
}
