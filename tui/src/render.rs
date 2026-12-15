//! Interpret the legacy tagged text only for the selected Word List row.
//! Keep offsets in bytes until the final conversion to display text.
use std::{collections::HashSet, sync::LazyLock};

use anyhow::Result;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension};
use unicode_normalization::UnicodeNormalization;

use crate::{
    entities::decode,
    lookup::{self, Hit},
};

macro_rules! re {
    ($pattern:literal) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*RE
    }};
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn plain(markup: &str) -> String {
    let text = re!(r"<[^>]+>|&smm?\.").replace_all(markup, "");
    clean(&decode(&text))
}

fn visible(markup: &str, stored: &str) -> String {
    if !stored.contains(['\'', '"']) {
        return stored.to_owned();
    }
    let mut forms = HashSet::new();
    for form in re!(r"(?s)<(?:hw|bl|vf)(?:\s[^>]*)?>(.*?)</(?:hw|bl|vf)>").captures_iter(markup) {
        let form = re!(r"(?s)<hm>.*?</hm>").replace_all(&form[1], "");
        if clean(&decode(&re!(r"<[^>]+>").replace_all(&form, ""))) == stored {
            forms.insert(plain(&form));
        }
    }
    if forms.len() == 1 {
        forms.into_iter().next().unwrap()
    } else {
        stored.to_owned()
    }
}

fn content<'a>(re: &Regex, markup: &'a str) -> &'a str {
    re.captures(markup)
        .and_then(|c| c.get(1))
        .map_or("", |m| m.as_str())
}

fn qualifiers(markup: &str) -> (String, String) {
    let grammar = content(re!(r"(?s)<ps(?:\s[^>]*)?>(.*?)</ps>"), markup);
    let hm = re!(r"(?s)<hm(?:\s[^>]*)?>(.*?)</hm>");
    let number = content(hm, grammar);
    (
        plain(&hm.replace_all(grammar, "")),
        plain(if number.is_empty() {
            content(hm, markup)
        } else {
            number
        }),
    )
}

struct Entry {
    id: i64,
    headword: String,
    markup: String,
}

impl Entry {
    fn load(db: &Connection, id: i64) -> Result<Self> {
        Ok(db.query_row(
            "SELECT headword, markup FROM entries WHERE entry_id = ?",
            [id],
            |row| {
                Ok(Self {
                    id,
                    headword: row.get(0)?,
                    markup: row.get(1)?,
                })
            },
        )?)
    }

    fn grammar(&self) -> (String, String) {
        qualifiers(content(
            re!(r"(?s)<hg(?:\s[^>]*)?>(.*?)</hg>"),
            &self.markup,
        ))
    }

    fn title(&self) -> String {
        let (pos, number) = self.grammar();
        let mut title = visible(&self.markup, &self.headword);
        let suffix = format!("{pos} {number}");
        if !suffix.trim().is_empty() {
            title.push_str(", ");
            title.push_str(suffix.trim());
        }
        title
    }

    fn reference(&self, db: &Connection) -> Result<Option<Entry>> {
        if !re!(r"^<ve(?:\s|>)").is_match(&self.markup) {
            return Ok(None);
        }
        let mut refs = re!(r"(?s)<xr(?:\s[^>]*)?>(.*?)</xr>").captures_iter(&self.markup);
        let (Some(reference), None) = (refs.next(), refs.next()) else {
            return Ok(None);
        };
        let word = plain(content(re!(r"(?s)<x(?:\s[^>]*)?>(.*?)</x>"), &reference[1]));
        if word.is_empty() || word.contains(['?', '*']) {
            return Ok(None);
        }
        let (pos, number) = qualifiers(&reference[1]);
        let mut candidates = Vec::new();
        let mut ids = HashSet::new();
        let hits = match lookup::search(db, &word) {
            Ok(hits) => hits,
            Err(error) if error.is::<rusqlite::Error>() => return Err(error),
            Err(_) => return Ok(None), // The reference might not fold to a search key.
        };
        for hit in hits {
            if hit.is_variant || !ids.insert(hit.entry_id) {
                continue;
            }
            let entry = Entry::load(db, hit.entry_id)?;
            let (p, n) = entry.grammar();
            if (pos.is_empty() || pos == p) && (number.is_empty() || number == n) {
                candidates.push(entry);
            }
        }
        let word = word.to_lowercase();
        let exact = |e: &Entry| e.headword.to_lowercase() == word;
        if candidates.iter().any(exact) {
            candidates.retain(exact);
        }
        Ok(if candidates.len() == 1 {
            candidates.pop()
        } else {
            None
        })
    }
}

// Each section is consumed as a unit so nested quotation text cannot bleed
// into definitions. The original markup is SGML-like, not well-formed XML.
fn definitions(markup: &str, lines: &mut Vec<String>) {
    let sections = re!(
        r"(?s)<hg(?:\s[^>]*)?>.*?</hg>|<etym(?:\s[^>]*)?>.*?</etym>|<vfl(?:\s[^>]*)?>.*?</vfl>|<qp(?:\s[^>]*)?>.*?</qp>|<q(?:\s[^>]*)?>.*?</q>|<pr(?:\s[^>]*)?>.*?</pr>|<ph(?:\s[^>]*)?>.*?</ph>"
    );
    let body = sections.replace_all(markup, " ");
    let body = re!(r"^(<(?:e|ve)(?:\s[^>]*)?>)\s*\.(\s|<|$)").replace(&body, "$1$2");
    let mut scope: Vec<(&str, &str)> = Vec::new();
    let mut previous = 0;
    if !re!(r"^<ve(?:\s|>)").is_match(&body) {
        for tag in re!(r"<(/?)(s\d[a-z]*)(?:\s[^>]*)?>").captures_iter(&body) {
            let item = tag.get(0).unwrap();
            let text = plain(&body[previous..item.start()]);
            if !text.is_empty() && text != "." {
                let mut line = String::new();
                for (_, label) in &scope {
                    if !label.is_empty() {
                        line.push_str(label);
                        line.push_str(". ");
                    }
                }
                line.push_str(&text);
                lines.push(line);
            }
            previous = item.end();
            let name = tag.get(2).unwrap().as_str();
            if tag[1].is_empty() {
                let label =
                    content(re!(r"\snum=([^\s>]+)"), item.as_str()).trim_matches(['\'', '"']);
                scope.push((name, label));
            } else if let Some(index) = scope.iter().rposition(|(n, _)| *n == name) {
                scope.truncate(index);
            }
        }
    }
    let trailing = plain(&body[previous..]);
    if !trailing.is_empty() && trailing != "." {
        lines.push(trailing);
    }
}

#[derive(Debug, PartialEq)]
struct Passage {
    start: usize,
    label: usize,
    end: usize,
}

fn passage_at(markup: &str, start: usize, end: usize) -> Option<Passage> {
    if start >= end || end > markup.len() || !markup.is_char_boundary(start) {
        return None;
    }
    let bold = re!(r"<bl(?:\s[^>]*)?>");
    let label = bold.find_at(markup, start)?;
    let next = bold
        .find_at(markup, label.end())
        .map_or(markup.len(), |m| m.start());
    if label.start() >= end || next < end {
        return None;
    }

    let sub = re!(r"</?sub(?:\s[^>]*)?>");
    let mut stack = Vec::new();
    for tag in sub.find_iter(&markup[..label.start()]) {
        if tag.as_str().starts_with("</") {
            stack.pop();
        } else {
            stack.push(tag.start());
        }
    }
    if let Some(&start) = stack.last() {
        let mut depth = 1;
        for tag in sub.find_iter(&markup[label.end()..]) {
            depth += if tag.as_str().starts_with("</") {
                -1
            } else {
                1
            };
            if depth == 0 {
                return Some(Passage {
                    start,
                    label: label.start(),
                    end: label.end() + tag.end(),
                });
            }
        }
        return None;
    }
    // A label outside a subentry can only be shown up to the next boundary.
    let after = label.end() + markup[label.end()..next].find("</bl>")? + "</bl>".len();
    let boundary = re!(r"</?(?:bl|sub|s[0-7][a-z]*|sg|sn|db|cb|q|qp|e|ve)(?:\s[^>]*)?>")
        .find_at(markup, after)?;
    Some(Passage {
        start: label.start(),
        label: label.start(),
        end: boundary.start(),
    })
}

// The database stores IPA for every <ph> in document order. Select just
// the pronunciation groups in the headword or attached to this bold label.
fn pronunciations(
    db: &Connection,
    entry: &Entry,
    passage: Option<&Passage>,
    lines: &mut Vec<String>,
) -> Result<()> {
    let markup = &entry.markup;
    let (start, group_text) = if let Some(p) = passage {
        // Only a <pr> immediately following the selected <bl> inside <sub>
        // belongs to that label. Ignore other forms in the same passage.
        if p.start == p.label {
            return Ok(());
        }
        let Some(group) = re!(r"(?s)^<bl(?:\s[^>]*)?>.*?</bl>[^<]*(<pr(?:\s[^>]*)?>.*?</pr>)")
            .captures(&markup[p.label..p.end])
            .and_then(|c| c.get(1))
        else {
            return Ok(());
        };
        (p.label + group.start(), group.as_str())
    } else {
        let Some(group) = re!(r"(?s)<hg(?:\s[^>]*)?>(.*?)</hg>")
            .captures(markup)
            .and_then(|c| c.get(1))
        else {
            return Ok(());
        };
        (group.start(), group.as_str())
    };
    let ph = re!(r"<ph(?:\s[^>]*)?>[^<]*</ph>");
    let mut forms = ph.find_iter(markup).enumerate().peekable();
    let mut statement = db
        .prepare_cached("SELECT ipa, context FROM pronunciations WHERE entry_id = ? AND seq = ?")?;
    for group in re!(r"(?s)<pr(?:\s[^>]*)?>.*?</pr>").find_iter(group_text) {
        let mut usage = String::new();
        for item in re!(r"(?s)<ph(?:\s[^>]*)?>[^<]*</ph>|<la(?:\s[^>]*)?>(.*?)</la>")
            .captures_iter(group.as_str())
        {
            if let Some(label) = item.get(1) {
                usage = plain(label.as_str());
                continue;
            }
            let offset = start + group.start() + item.get(0).unwrap().start();
            while forms.peek().is_some_and(|(_, m)| m.start() < offset) {
                forms.next();
            }
            let Some((seq, _)) = forms.next_if(|(_, m)| m.start() == offset) else {
                continue;
            };
            let data = statement
                .query_row((entry.id, seq), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })
                .optional()?;
            if let Some((ipa, context)) = data {
                let context = if passage.is_some() {
                    ""
                } else {
                    context.as_deref().unwrap_or("")
                };
                let labels = [usage.as_str(), context]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut line = format!("IPA /{ipa}/");
                if !labels.is_empty() {
                    line.push_str(&format!(" ({labels})"));
                }
                lines.push(line);
            }
        }
    }
    Ok(())
}

pub fn render(db: &Connection, hit: &Hit) -> Result<String> {
    let mut entry = Entry::load(db, hit.entry_id)?;
    let mut lines = Vec::new();
    let spelling = visible(&entry.markup, &hit.spelling);
    let label = hit.label.replacen(&hit.spelling, &spelling, 1);
    if hit.is_variant {
        lines.push(format!("{label} (in {})", entry.title()));
        let bounds = db.query_row(
            "SELECT byte_start, byte_end FROM entry_locators WHERE entry_id = ? AND locator = ?",
            [hit.entry_id, hit.locator], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some(p) = bounds.and_then(|(a, b)| passage_at(&entry.markup, a, b)) {
            pronunciations(db, &entry, Some(&p), &mut lines)?;
            definitions(&entry.markup[p.start..p.end], &mut lines);
        } else {
            lines.push(format!(
                "Passage unavailable at CD locator 0x{:08x}.",
                hit.locator
            ));
        }
    } else {
        let status = if re!(r"^<(?:e|ve)\s(?:[^>]*\s)?st=obs(?:\s|>)").is_match(&entry.markup) {
            "† "
        } else {
            ""
        };
        if spelling == visible(&entry.markup, &entry.headword) {
            lines.push(format!("{status}{label}"));
        } else {
            lines.push(format!("{label} → {status}{}", entry.title()));
        }
        let mut seen = HashSet::from([entry.id]);
        loop {
            pronunciations(db, &entry, None, &mut lines)?;
            definitions(&entry.markup, &mut lines);
            let Some(next) = entry.reference(db)? else {
                break;
            };
            if !seen.insert(next.id) {
                break;
            }
            lines.push(format!("See {}", next.title()));
            entry = next;
        }
    }
    // Include labels and database-supplied IPA in the terminal safety check.
    for line in &mut lines {
        line.retain(|c| !c.is_control());
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "
            CREATE TABLE entries(entry_id INTEGER, headword, markup);
            CREATE TABLE headwords(row INTEGER, key, display, is_variant, entry_id, locator);
            CREATE TABLE entry_locators(entry_id, locator, byte_start, byte_end);
            CREATE TABLE pronunciations(entry_id, seq, ipa, context);
        ",
        )
        .unwrap();
        db
    }

    fn show(db: &Connection, query: &str) -> String {
        let hits = lookup::search(db, query).unwrap();
        render(db, &hits[0]).unwrap()
    }

    #[test]
    fn heading_and_senses_preserve_usage_and_literal_apostrophes() {
        let db = fixture();
        let markup = "<e st=obs><hg><hw>&sm.moonbell</hw><pr><ph>a</ph><la>rare</la><ph>i</ph></pr></hg>. \
            <etym>Hidden <pr><ph>e</ph></pr></etym><s4 num=1><s5 num='a'>It's \x1b[31mone &mystery.</s5>\
            <qp><q>Hidden too.</q></qp></s4><s4 num=2>Second.</s4></e>";
        db.execute(
            "INSERT INTO entries VALUES (1, ?1, ?2)",
            ("'moonbell", markup),
        )
        .unwrap();
        db.execute_batch(
            "
            INSERT INTO headwords VALUES(0,'MOONBELL','''moonbell',0,1,1);
            INSERT INTO pronunciations VALUES(1,0,'a',NULL),(1,1,'i','n.'),(1,2,'e',NULL);
        ",
        )
        .unwrap();
        assert_eq!(
            show(&db, "moonbell"),
            "† moonbell\nIPA /a/\nIPA /i/ (rare, n.)\n1. a. It's [31mone &mystery.\n2. Second."
        );
        assert_eq!(visible("<hw>'tis</hw>", "'tis"), "'tis");
    }

    #[test]
    fn interior_selects_only_the_anchored_subentry_and_its_ipa() {
        let db = fixture();
        let markup = "<e><hg><hw>parent</hw><pr><ph>a</ph></pr></hg>Parent gloss.\
            <sub><bl>one</bl><pr><ph>i</ph></pr>, <bl>two</bl><pr><la>rare</la><ph>o</ph></pr> Shared gloss.</sub>\
            <sub><bl>three</bl> Unrelated.</sub></e>";
        db.execute("INSERT INTO entries VALUES (1,'parent',?)", [markup])
            .unwrap();
        db.execute_batch(
            "
            INSERT INTO headwords VALUES(0,'TWO','two',1,1,10);
            INSERT INTO pronunciations VALUES(1,0,'a',NULL),(1,1,'i','one'),(1,2,'o','two');
        ",
        )
        .unwrap();
        assert_eq!(
            show(&db, "two"),
            "two (in parent)\nPassage unavailable at CD locator 0x0000000a."
        );
        let start = markup.find("<bl>two").unwrap();
        db.execute(
            "INSERT INTO entry_locators VALUES(1,10,?,?)",
            (start - 2, start + 2),
        )
        .unwrap();
        assert_eq!(
            show(&db, "two"),
            "two (in parent)\nIPA /o/ (rare)\none , two Shared gloss."
        );
        assert!(passage_at(markup, 0, markup.len()).is_none());
    }

    #[test]
    fn unwrapped_label_stops_before_neighbor() {
        let markup = "<s4><bl>first</bl> First gloss. <bl>second</bl> Second gloss.</s4>";
        let p = passage_at(markup, 4, 5).unwrap();
        assert_eq!(&markup[p.start..p.end], "<bl>first</bl> First gloss. ");
    }

    #[test]
    fn references_require_unique_qualified_targets_and_stop_at_cycles() {
        let db = fixture();
        db.execute_batch("
            INSERT INTO headwords VALUES(0,'ONE','one',0,1,1),(1,'TWO','two',0,2,2),(2,'TWO','two',0,3,3);
            INSERT INTO entries VALUES
            (1,'one','<ve>See <xr><x>two</x></xr></ve>'),
            (2,'two','<e><hg><ps>n.<hm>1</hm></ps></hg>Wrong.</e>'),
            (3,'two','<ve><hg><ps>n.<hm>2</hm></ps></hg>See <xr><x>one</x></xr></ve>');
        ").unwrap();
        assert_eq!(show(&db, "one"), "one\nSee two");
        db.execute("UPDATE entries SET markup = '<ve>See <xr><x>two</x> <ps>n.<hm>2</hm></ps></xr></ve>' WHERE entry_id=1",[]).unwrap();
        assert_eq!(show(&db, "one"), "one\nSee two n.2\nSee two, n. 2\nSee one");
    }
}
