//! Optional local verification. Never print entry text on assertion failure.
use oed_tui::{lookup, render};
use rusqlite::{Connection, OpenFlags};
use std::{process::Command, time::Instant};

#[test]
#[ignore = "requires the extracted SQLite database and Python CLI"]
fn compare_cli() -> anyhow::Result<()> {
    let db =
        Connection::open_with_flags("../build/sqlite/oed.db", OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut queries = vec![
        "dictionary",
        "Oxford",
        "quark",
        "café",
        "cafe",
        "qu?rk",
        "quar*",
        "*ology",
        "and",
        "joint",
        "barque",
        "qu?rking",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    for row in [288973, 473251] {
        queries.push(
            db.query_row("SELECT display FROM headwords WHERE row=?", [row], |r| {
                r.get(0)
            })?,
        );
    }
    let mut mismatches = 0;
    let mut checked = 0;
    for original in [false, true] {
        for query in &queries {
            let start = Instant::now();
            let mut hits = Vec::new();
            lookup::ordered_batches(&db, query, original, |batch| {
                hits.extend(batch);
                true
            })?;
            eprintln!("{query}: {} matches in {:?}", hits.len(), start.elapsed());
            let reference = Command::new("python3")
                .args([
                    "-B",
                    "-c",
                    r#"
import sys, sqlite3, lookup, re
# The terminal joins numeric sense labels to their lowercase subletters.
def compact(line):
    return re.sub(r'^((?:\S+\. )*?\d+)\. ([a-z])\. ', r'\1\2. ', line)
db = sqlite3.connect('file:../build/sqlite/oed.db?mode=ro', uri=True)
original=sys.argv[2]=='original'
sections=lookup.DisplaySections(original,original,original)
for i, hit in enumerate(lookup.lookup(db,sys.argv[1],word_list_order=original)):
    print(hit.row)
    if i < 8 or hit.row in (288973,473251):
        lines=list(lookup.render_match(db,hit,1,sections=sections))
        print('\n'.join(compact(s[3:]) for s in lines),end='')
    print(end='\0')
"#,
                    query,
                    if original { "original" } else { "ranked" },
                ])
                .env("PYTHONPATH", "../extract")
                .output()?;
            assert!(reference.status.success(), "CLI failed for {query}");
            let text = String::from_utf8(reference.stdout)?;
            let rows = text.split_terminator('\0').collect::<Vec<_>>();
            assert_eq!(hits.len(), rows.len());
            for (hit, record) in hits.iter().zip(rows) {
                let (id, body) = record.split_once('\n').unwrap();
                assert_eq!(hit.row, id.parse::<i64>()?);
                if body.is_empty() {
                    continue;
                }
                checked += 1;
                let actual = render::render_with(
                    &db,
                    hit,
                    render::Sections {
                        forms: original,
                        etymology: original,
                        quotations: original,
                    },
                )?;
                if actual != body {
                    let line = actual
                        .lines()
                        .zip(body.lines())
                        .take_while(|(a, b)| a == b)
                        .count()
                        + 1;
                    eprintln!(
                        "row {} differs at line {line} ({} vs {} bytes)",
                        hit.row,
                        actual.len(),
                        body.len()
                    );
                    mismatches += 1;
                }
            }
        }
    }
    eprintln!("Compared {checked} entries");
    assert_eq!(mismatches, 0);
    Ok(())
}

#[test]
#[ignore = "requires the extracted SQLite database"]
fn broad_search() -> anyhow::Result<()> {
    let db =
        Connection::open_with_flags("../build/sqlite/oed.db", OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let start = Instant::now();
    let mut count = 0;
    lookup::ordered_batches(&db, "*", false, |batch| {
        if count == 0 {
            eprintln!("First batch in {:?}", start.elapsed());
        }
        count += batch.len();
        true
    })?;
    eprintln!("{count} rows in {:?}", start.elapsed());
    assert_eq!(count, 473257);
    Ok(())
}
