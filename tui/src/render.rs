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
        let Some(link) = Link::parse(&reference[1]) else {
            return Ok(None);
        };
        Ok(resolve(db, &link)?.map(|(_, entry)| entry))
    }
}

#[derive(Debug, Clone)]
pub struct Document {
    pub body: String,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub label: String,
    pub word: String,
    pub grammar: String,
    pub number: String,
    pub sense: String,
}

impl Link {
    fn parse(markup: &str) -> Option<Self> {
        let word = plain(content(re!(r"(?s)<x(?:\s[^>]*)?>(.*?)</x>"), markup));
        if word.is_empty() || word.contains(['?', '*']) {
            return None;
        }
        let (grammar, number) = qualifiers(markup);
        let sense = re!(r"(?s)<xs(?:\s[^>]*)?>(.*?)</xs>")
            .captures_iter(markup)
            .map(|item| plain(&item[1]))
            .collect();
        Some(Self {
            label: plain(markup),
            word,
            grammar,
            number,
            sense,
        })
    }
}

pub fn target(db: &Connection, link: &Link) -> Result<Option<Hit>> {
    Ok(resolve(db, link)?.map(|(hit, _)| hit))
}

fn resolve(db: &Connection, link: &Link) -> Result<Option<(Hit, Entry)>> {
    let Link {
        word,
        grammar: pos,
        number,
        ..
    } = link;
    let mut candidates = Vec::new();
    let mut ids = HashSet::new();
    let hits = match lookup::search(db, word) {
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
        if (pos.is_empty() || *pos == p) && (number.is_empty() || *number == n) {
            candidates.push((hit, entry));
        }
    }
    let word = word.to_lowercase();
    let exact = |(_, e): &(Hit, Entry)| e.headword.to_lowercase() == word;
    if candidates.iter().any(exact) {
        candidates.retain(exact);
    }
    Ok(if candidates.len() == 1 {
        candidates.pop()
    } else {
        None
    })
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sections {
    pub forms: bool,
    pub etymology: bool,
    pub quotations: bool,
}

fn quotation(fragment: &str, interactive: bool, lines: &mut Vec<String>) {
    let spaced = re!(r">(<(?:qd|a|w|lc|qt)(?:\s|>))").replace_all(fragment, "> $1");
    // Only the source's qt element contains the quoted words. Dates,
    // titles and locations belong outside the quotation marks.
    let text = if interactive {
        let marked = re!(r"(?s)<qt(?:\s[^>]*)?>(.*?)</qt>").replace_all(&spaced, "“$1”");
        plain(&marked)
    } else {
        plain(&spaced)
    };
    if !text.is_empty() {
        lines.push(format!("  Quotation: {text}"));
    }
}

fn quotations(content: &str, interactive: bool, lines: &mut Vec<String>) {
    // A group can have citations outside its individual quotation tags.
    let mut previous = 0;
    for quote in re!(r"(?s)<q(?:\s[^>]*)?>(.*?)</q>").captures_iter(content) {
        let item = quote.get(0).unwrap();
        quotation(&content[previous..item.start()], interactive, lines);
        quotation(&quote[1], interactive, lines);
        previous = item.end();
    }
    quotation(&content[previous..], interactive, lines);
}

// Each section is consumed as a unit so nested quotation text cannot bleed
// into definitions. The original markup is SGML-like, not well-formed XML.
fn section_body(
    db: &Connection,
    entry: &Entry,
    passage: Option<&Passage>,
    enabled: Sections,
) -> Result<String> {
    let (start, markup) = passage.map_or((0, entry.markup.as_str()), |p| {
        (p.start, &entry.markup[p.start..p.end])
    });
    let sections = re!(
        r"(?s)<hg(?:\s[^>]*)?>.*?</hg>|<etym(?:\s[^>]*)?>.*?</etym>|<vfl(?:\s[^>]*)?>.*?</vfl>|<qp(?:\s[^>]*)?>.*?</qp>|<q(?:\s[^>]*)?>.*?</q>|<pr(?:\s[^>]*)?>.*?</pr>|<ph(?:\s[^>]*)?>.*?</ph>"
    );
    // Sequence numbers belong to the whole entry, even inside an interior passage.
    let ph = re!(r"<ph(?:\s[^>]*)?>[^<]*</ph>");
    let mut forms = ph.find_iter(&entry.markup).enumerate().peekable();
    let mut body = String::new();
    let mut previous = 0;
    for section in sections.find_iter(markup) {
        body.push_str(&markup[previous..section.start()]);
        previous = section.end();
        let block = section.as_str();
        if (enabled.forms && block.starts_with("<vfl"))
            || (enabled.etymology && block.starts_with("<etym"))
        {
            let mut pos = 0;
            for form in ph.find_iter(block) {
                body.push_str(&block[pos..form.start()]);
                let offset = start + section.start() + form.start();
                while forms.peek().is_some_and(|(_, m)| m.start() < offset) {
                    forms.next();
                }
                let (seq, _) = forms
                    .next_if(|(_, m)| m.start() == offset)
                    .ok_or_else(|| anyhow::anyhow!("Missing pronunciation at byte {offset}"))?;
                let ipa: String = db
                    .prepare_cached(
                        "SELECT ipa FROM pronunciations WHERE entry_id = ? AND seq = ?",
                    )?
                    .query_row((entry.id, seq), |row| row.get(0))?;
                body.push_str(&format!("/{ipa}/"));
                pos = form.end();
            }
            body.push_str(&block[pos..]);
        } else if enabled.quotations && block.starts_with("<q") {
            body.push_str(block);
        } else {
            body.push(' ');
        }
    }
    body.push_str(&markup[previous..]);
    Ok(body)
}

fn definitions(
    db: &Connection,
    entry: &Entry,
    passage: Option<&Passage>,
    enabled: Sections,
    lines: &mut Vec<String>,
    links: Option<&mut Vec<Link>>,
) -> Result<()> {
    let body = section_body(db, entry, passage, enabled)?;
    // Number references after section filtering and passage selection. Inserting
    // markup earlier would invalidate the CD byte offsets used to resolve them.
    let interactive = links.is_some();
    let body = if let Some(links) = links {
        re!(r"(?s)<xr(?:\s[^>]*)?>(.*?)</xr>").replace_all(
            &body,
            |reference: &regex::Captures<'_>| {
                if let Some(link) = Link::parse(&reference[1]) {
                    links.push(link);
                    format!("{} [{}]", &reference[0], links.len())
                } else {
                    reference[0].to_owned()
                }
            },
        )
    } else {
        body.as_str().into()
    };
    let body = re!(r"^(<(?:e|ve)(?:\s[^>]*)?>)\s*\.(\s|<|$)").replace(&body, "$1$2");
    let mut scope: Vec<(&str, &str)> = Vec::new();
    let mut previous = 0;
    let variant = re!(r"^<ve(?:\s|>)").is_match(&body);
    let items = re!(
        r"(?s)(?P<derivatives><db(?:\s[^>]*)?>)|<(?P<closing>/?)(?P<sense>s\d[a-z]*)(?:\s[^>]*)?>|<vfl(?:\s[^>]*)?>(?P<forms>.*?)</vfl>|<etym(?:\s[^>]*)?>(?P<etym>.*?)</etym>|<qp(?:\s[^>]*)?>(?P<group>.*?)</qp>|<q(?:\s[^>]*)?>(?P<quote>.*?)</q>"
    );
    for tag in items.captures_iter(&body) {
        if (!interactive && tag.name("derivatives").is_some())
            || (variant && tag.name("sense").is_some())
        {
            continue;
        }
        let item = tag.get(0).unwrap();
        let text = plain(&body[previous..item.start()]);
        if !text.is_empty() && text != "." {
            let mut line = String::new();
            let mut after_number = false;
            for &(_, label) in &scope {
                if label.is_empty() {
                    continue;
                }
                let subletter = label.len() == 1 && label.as_bytes()[0].is_ascii_lowercase();
                if !line.is_empty() && !(after_number && subletter) {
                    line.push_str(". ");
                }
                line.push_str(label);
                after_number = label.bytes().all(|b| b.is_ascii_digit());
            }
            if !line.is_empty() {
                line.push_str(". ");
            }
            line.push_str(&text);
            lines.push(line);
        }
        previous = item.end();
        if tag.name("derivatives").is_some() {
            lines.push("Derivatives".into());
            continue;
        }
        if let Some(forms) = tag.name("forms") {
            let text = plain(forms.as_str());
            if text.starts_with("Form:") || text.starts_with("Forms:") {
                lines.push(text);
            } else if !text.is_empty() {
                lines.push(format!("Forms: {text}"));
            }
            continue;
        }
        if let Some(etym) = tag.name("etym") {
            let text = if interactive {
                // Preserve cited forms as visible boundaries even on monochrome terminals.
                let marked =
                    re!(r"(?s)<cf(?:\s[^>]*)?>(.*?)</cf>").replace_all(etym.as_str(), "‹$1›");
                plain(&marked)
            } else {
                plain(etym.as_str())
            };
            if !text.is_empty() {
                lines.push(format!("Etymology: {text}"));
            }
            continue;
        }
        if let Some(group) = tag.name("group") {
            quotations(group.as_str(), interactive, lines);
            continue;
        }
        if let Some(quote) = tag.name("quote") {
            quotation(quote.as_str(), interactive, lines);
            continue;
        }
        let name = tag.name("sense").unwrap().as_str();
        if tag["closing"].is_empty() {
            let label = content(re!(r"\snum=([^\s>]+)"), item.as_str()).trim_matches(['\'', '"']);
            scope.push((name, label));
        } else if let Some(index) = scope.iter().rposition(|(n, _)| *n == name) {
            scope.truncate(index);
        }
    }
    let trailing = plain(&body[previous..]);
    if !trailing.is_empty() && trailing != "." {
        lines.push(trailing);
    }
    Ok(())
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
    render_with(db, hit, Sections::default())
}

pub fn render_with(db: &Connection, hit: &Hit, sections: Sections) -> Result<String> {
    render_body(db, hit, sections, None)
}

pub fn document(db: &Connection, hit: &Hit, sections: Sections) -> Result<Document> {
    let mut links = Vec::new();
    let body = render_body(db, hit, sections, Some(&mut links))?;
    Ok(Document { body, links })
}

fn render_body(
    db: &Connection,
    hit: &Hit,
    sections: Sections,
    mut links: Option<&mut Vec<Link>>,
) -> Result<String> {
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
            definitions(db, &entry, Some(&p), sections, &mut lines, links)?;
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
            definitions(db, &entry, None, sections, &mut lines, links.as_deref_mut())?;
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
    fn quotation_marks_exclude_the_citation_and_trailing_notes() {
        let mut lines = Vec::new();
        quotations(
            "<q><qd>1800</qd><w>Journal</w><lc>p. 4</lc><qt>One <il>small</il> bell.</qt> (note)</q><q>Reference only.</q>",
            true,
            &mut lines,
        );
        assert_eq!(
            lines,
            [
                "  Quotation: 1800 Journal p. 4 “One small bell.” (note)",
                "  Quotation: Reference only."
            ]
        );
    }

    #[test]
    fn links_follow_visible_sections_and_resolve_only_unique_targets() {
        let db = fixture();
        db.execute_batch("
            INSERT INTO entries VALUES
            (1,'moonbell','<e><etym>From <xr><x>bell</x></xr>.</etym><s4 num=3>See <xr><x>bell</x> <ps>n.<hm>2</hm></ps> <xs>1</xs> <xs>a</xs></xr>.</s4><qp><q><xr><x>bell</x></xr></q></qp><db>Hence <sub>bellish.</sub></db></e>'),
            (2,'bell','<e><hg><ps>n.<hm>1</hm></ps></hg>First.</e>'),
            (3,'bell','<e><hg><ps>n.<hm>2</hm></ps></hg>Second.</e>');
            INSERT INTO headwords VALUES (0,'MOONBELL','moonbell',0,1,1),
                (1,'BELL','bell',0,2,2),(2,'BELL','bell',0,3,3);
        ").unwrap();
        let hit = &lookup::search(&db, "moonbell").unwrap()[0];
        let brief = document(&db, hit, Sections::default()).unwrap();
        assert_eq!(
            brief.body,
            "moonbell\n3. See bell n.2 1 a [1].\nDerivatives\nHence bellish."
        );
        assert_eq!(brief.links.len(), 1);
        assert_eq!(brief.links[0].sense, "1a");
        assert_eq!(target(&db, &brief.links[0]).unwrap().unwrap().entry_id, 3);
        let full = document(
            &db,
            hit,
            Sections {
                forms: false,
                etymology: true,
                quotations: true,
            },
        )
        .unwrap();
        assert_eq!(full.links.len(), 3);
        assert!(full.body.contains("bell n.2 1 a [2]"));
        assert!(target(&db, &full.links[0]).unwrap().is_none());
        assert!(!show(&db, "moonbell").contains("Derivatives"));
    }

    #[test]
    #[ignore = "requires local SQLite build"]
    fn sunbeam_reference() {
        let db = Connection::open_with_flags(
            "../build/sqlite/oed.db",
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let hit = &lookup::search(&db, "sunbeam").unwrap()[0];
        let doc = document(&db, hit, Sections::default()).unwrap();
        let expanded = document(
            &db,
            hit,
            Sections {
                etymology: true,
                quotations: true,
                forms: false,
            },
        )
        .unwrap();
        assert!(expanded.body.contains("‹sun(n)béam›"));
        assert!(expanded.body.contains("(Laud MS.) “Her "));
        assert!(doc.body.contains("\nDerivatives\n"));
        let ray = doc.links.iter().find(|link| link.word == "ray").unwrap();
        assert_eq!(ray.sense, "1a");
        assert_eq!(target(&db, ray).unwrap().unwrap().entry_id, 38383593);
    }

    #[test]
    fn subletters_stay_with_their_number_across_siblings() {
        let entry = Entry {
            id: 1,
            headword: "moonbell".into(),
            markup: "<e><s3 num=I><s4 num=12><s5 num=a>First.</s5><s5 num=b>Second.</s5><s5 num=c><s6 num=ii>Third.</s6></s5></s4><s4 num=13>Next.</s4></s3></e>".into(),
        };
        let mut lines = Vec::new();
        definitions(
            &fixture(),
            &entry,
            None,
            Sections::default(),
            &mut lines,
            None,
        )
        .unwrap();
        assert_eq!(
            lines,
            [
                "I. 12a. First.",
                "I. 12b. Second.",
                "I. 12c. ii. Third.",
                "I. 13. Next."
            ]
        );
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
            "† moonbell\nIPA /a/\nIPA /i/ (rare, n.)\n1a. It's [31mone &mystery.\n2. Second."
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
    fn optional_sections_keep_sense_order_and_preserve_quotation_groups() {
        let db = fixture();
        let markup = "<e><vfl>Form: moonbel</vfl><etym>From <ph>a</ph>.</etym>\
            <s4 num=1>First.<qp><q><qd>1800</qd><a>Writer</a><qt>Example.</qt></q>\
            Citation.<q>Second example.</q></qp>More.</s4><s4 num=2>Next.<q>Last.</q></s4></e>";
        db.execute("INSERT INTO entries VALUES(1,'moonbell',?)", [markup])
            .unwrap();
        db.execute_batch(
            "INSERT INTO headwords VALUES(0,'MOONBELL','moonbell',0,1,1);
                          INSERT INTO pronunciations VALUES(1,0,'ɑ',NULL);",
        )
        .unwrap();
        let hit = &lookup::search(&db, "moonbell").unwrap()[0];
        for mask in 0..8 {
            let sections = Sections {
                forms: mask & 1 != 0,
                etymology: mask & 2 != 0,
                quotations: mask & 4 != 0,
            };
            let mut expected = vec!["moonbell"];
            if sections.forms {
                expected.push("Form: moonbel");
            }
            if sections.etymology {
                expected.push("Etymology: From /ɑ/.");
            }
            if sections.quotations {
                expected.extend([
                    "1. First.",
                    "  Quotation: 1800 Writer Example.",
                    "  Quotation: Citation.",
                    "  Quotation: Second example.",
                    "1. More.",
                    "2. Next.",
                    "  Quotation: Last.",
                ]);
            } else {
                expected.extend(["1. First. More.", "2. Next."]);
            }
            assert_eq!(
                render_with(&db, hit, sections).unwrap(),
                expected.join("\n")
            );
        }
    }

    #[test]
    fn passage_inline_ipa_uses_parent_entry_sequence_numbers() {
        let db = fixture();
        let markup = "<e><etym><ph>a</ph></etym><sub><bl>two</bl><vfl>twe <ph>b</ph></vfl><etym><ph>c</ph></etym></sub></e>";
        db.execute("INSERT INTO entries VALUES(1,'parent',?)", [markup])
            .unwrap();
        db.execute_batch("INSERT INTO headwords VALUES(0,'TWO','two',1,1,5);
                          INSERT INTO pronunciations VALUES(1,0,'ɑ',NULL),(1,1,'β',NULL),(1,2,'ç',NULL);").unwrap();
        let start = markup.find("<bl>").unwrap();
        db.execute(
            "INSERT INTO entry_locators VALUES(1,5,?,?)",
            (start, start + 4),
        )
        .unwrap();
        let hit = &lookup::search(&db, "two").unwrap()[0];
        let mut sections = Sections {
            etymology: true,
            ..Sections::default()
        };
        assert_eq!(
            render_with(&db, hit, sections).unwrap(),
            "two (in parent)\ntwo\nEtymology: /ç/"
        );
        sections.forms = true;
        assert_eq!(
            render_with(&db, hit, sections).unwrap(),
            "two (in parent)\ntwo\nForms: twe /β/\nEtymology: /ç/"
        );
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
