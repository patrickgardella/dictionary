//! Read Word List metadata independently of the (much larger) entry markup.
use anyhow::{Result, bail, ensure};
use rusqlite::Connection;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Debug, Clone)]
pub struct Hit {
    pub row: i64,
    pub spelling: String,
    pub entry_id: i64,
    pub locator: i64,
    pub is_variant: bool,
    pub label: String,
}

// Match extract/build_db.py fold_search_key. In the Word List, lowercase
// ASCII a–i are digits. Never use case-insensitive comparison on these keys.
fn fold(text: &str) -> Result<String> {
    // The first opening parenthesis after the last closer starts a secondary suffix.
    let start = text.rfind(')').map_or(0, |i| i + 1);
    let end = text[start..].find('(').map_or(text.len(), |i| start + i);
    let mut key = String::new();
    for c in text[..end].nfd().flat_map(char::to_lowercase) {
        match c {
            '*' | '?' => key.push(c),
            'a'..='z' => key.push(c.to_ascii_uppercase()),
            '0'..='9' => key.push((b'`' + (c as u8 - b'0')) as char),
            'æ' => key.push_str("AE"),
            'œ' => key.push_str("OE"),
            'ð' | 'þ' => key.push_str("TH"),
            'ø' => key.push('O'),
            'ᵹ' => key.push('G'),
            'ȝ' | 'ψ' => key.push('Y'),
            'ʳ' | '℞' | '®' => key.push('R'),
            'α' => key.push('A'),
            'β' => key.push('B'),
            'π' | '£' => key.push('P'),
            'ζ' => key.push('Z'),
            '©' => key.push('C'),
            _ if c.is_ascii_punctuation()
                || c.is_whitespace()
                || is_combining_mark(c)
                || "°†´‖‐‑–—‘’“”…".contains(c) => {}
            _ => bail!("Unsupported search character U+{:04X}", c as u32),
        }
    }
    ensure!(!key.is_empty(), "Enter a headword or wildcard pattern");
    Ok(key)
}

// The low bit of the first byte does not affect the Word List label (1010:83ce).
fn label(spelling: &str, qualifier: Option<[u8; 2]>) -> String {
    const QUALIFIERS: [&str; 18] = [
        "", "phr", "n", "vbln", "pron", "a", "ppla", "v", "pple", "adv", "prep", "conj",
        "particle", "int", "cform", "stem", "prefix", "suffix",
    ];
    let Some([code, number]) = qualifier else {
        return spelling.to_owned();
    };
    let mut code = code & 0xfe;
    let mut result = String::new();
    if code > 0x53 {
        code -= 0x24;
        result.push('»');
    }
    result.push_str(spelling);
    if (0x32..=0x52).contains(&code) {
        result.push(' ');
        result.push_str(QUALIFIERS[((code - 0x30) / 2) as usize]);
    }
    if number != b'a' {
        result.push(' ');
        result.push_str(&(i16::from(number) - i16::from(b'a')).to_string());
    }
    result
}

pub fn search(db: &Connection, query: &str) -> Result<Vec<Hit>> {
    let mut hits = Vec::new();
    batches(db, query, |batch| {
        hits.extend(batch);
        true
    })?;
    Ok(hits)
}

/// Stream one ordered query. Returning false drops the SQLite cursor immediately.
pub fn batches(db: &Connection, query: &str, send: impl FnMut(Vec<Hit>) -> bool) -> Result<()> {
    ordered_batches(db, query, false, send)
}

pub fn ordered_batches(
    db: &Connection,
    query: &str,
    original: bool,
    mut send: impl FnMut(Vec<Hit>) -> bool,
) -> Result<()> {
    const SIZE: usize = 128;
    let display: String = query.trim().nfc().collect();
    let key = fold(&display)?;
    let operator = if display.contains(['*', '?']) {
        "GLOB"
    } else {
        "="
    };
    let (field, join) = if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='word_list_labels')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        ("l.qualifier", "LEFT JOIN word_list_labels l ON l.row=h.row")
    } else {
        ("NULL", "")
    };
    let order = if original {
        "h.row"
    } else {
        "h.is_variant, (h.display = ?2) DESC, h.row"
    };
    let mut stmt = db.prepare_cached(&format!(
        "SELECT h.row, h.display, h.entry_id, h.locator, h.is_variant, {field}
         FROM headwords h {join}
         WHERE h.key {operator} ?1
         ORDER BY {order}"
    ))?;
    let mut rows = if original {
        stmt.query([key])?
    } else {
        stmt.query([key, display])?
    };
    let mut hits = Vec::with_capacity(SIZE);
    while let Some(row) = rows.next()? {
        let spelling: String = row.get(1)?;
        hits.push(Hit {
            row: row.get(0)?,
            label: label(&spelling, row.get(5)?),
            spelling,
            entry_id: row.get(2)?,
            locator: row.get(3)?,
            is_variant: row.get(4)?,
        });
        if hits.len() == SIZE {
            if !send(hits) {
                return Ok(());
            }
            hits = Vec::with_capacity(SIZE);
        }
    }
    if !hits.is_empty() {
        send(hits);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_weights() {
        assert_eq!(fold("Æ-Œ Ð Þ Ø").unwrap(), "AEOETHTHO");
        assert_eq!(fold("a‑b’s [a]?*").unwrap(), "ABSA?*");
        assert_eq!(fold("0123456789a").unwrap(), "`abcdefghiA");
        assert_eq!(fold("a(b)c (note(extra").unwrap(), "ABC");
        assert_eq!(fold("ᵹȝÞ℞ʳ‖āc\u{327}i\u{323}").unwrap(), "GYTHRRACI");
        assert!(fold("😀").unwrap_err().to_string().contains("U+1F600"));
        assert!(fold(" - ").is_err());
    }

    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE headwords(row INTEGER PRIMARY KEY, display TEXT, key TEXT, entry_id INTEGER, locator INTEGER, is_variant INTEGER);
        INSERT INTO headwords VALUES(1,'café','CAFE',10,11,1),(2,'cafe','CAFE',10,10,0),(3,'café','CAFE',20,20,0);
        CREATE TABLE word_list_labels(row INTEGER PRIMARY KEY, qualifier BLOB);
        INSERT INTO word_list_labels VALUES(1,X'5863'),(2,X'3562');").unwrap();
        db
    }

    #[test]
    fn ranked_metadata_keeps_shared_entries_and_homographs() {
        let db = fixture();
        let rows = |query| {
            search(&db, query)
                .unwrap()
                .into_iter()
                .map(|hit| hit.row)
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(" cafe\u{301} "), [3, 2, 1]);
        assert_eq!(rows("cafe"), [2, 3, 1]);
        assert_eq!(rows("c?f*"), [2, 3, 1]);
        assert!(rows("c?f").is_empty());
        let hits = search(&db, "cafe").unwrap();
        assert_eq!(hits[0].label, "cafe n 1");
        assert_eq!(hits[2].label, "»café n 2");
        assert_eq!(hits[2].entry_id, hits[0].entry_id);
        assert_eq!(hits[2].locator, 11);
    }

    #[test]
    fn broad_search_can_stop_after_first_batch() {
        let db = fixture();
        db.execute_batch(
            "DROP TABLE word_list_labels;
           WITH RECURSIVE n(x) AS (VALUES(4) UNION ALL SELECT x+1 FROM n WHERE x<500)
           INSERT INTO headwords SELECT x,'test','TEST',x,x,0 FROM n;",
        )
        .unwrap();
        let mut received = 0;
        batches(&db, "*", |batch| {
            received += batch.len();
            false
        })
        .unwrap();
        assert!(received > 0 && received < 500);
        assert_eq!(search(&db, "*").unwrap().len(), 500);
    }
}
