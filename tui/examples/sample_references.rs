//! Run with cargo run --release --example sample_references -- [count] [database].
//! The report contains aggregate data only. A match means a navigation target
//! was found, not that the original dictionary citation is correct.
use anyhow::{Result, ensure};
use oed_tui::{
    lookup::Hit,
    render::{self, Link, Sections},
    sense::{self, Miss},
};
use rusqlite::{Connection, OpenFlags};
use std::{path::PathBuf, time::Instant};

fn timings(db: &Connection) -> Result<()> {
    for word in ["set", "run", "a"] {
        let link = Link {
            label: word.into(),
            word: word.into(),
            grammar: String::new(),
            number: String::new(),
            sense: String::new(),
        };
        let mut micros = Vec::new();
        for _ in 0..101 {
            let start = Instant::now();
            render::target(db, &link)?;
            micros.push(start.elapsed().as_micros());
        }
        let first = micros.remove(0);
        micros.sort_unstable();
        println!(
            "{word} target (µs): first {first}, next 100 median {}, p95 {}, max {}",
            micros[49], micros[94], micros[99]
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let count: usize = args.next().as_deref().unwrap_or("2500").parse()?;
    let path = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../build/sqlite/oed.db")
    });
    ensure!(args.next().is_none(), "Expected [count] [database]");
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut query = db.prepare(
        "SELECT min(row) FROM headwords WHERE is_variant=0 GROUP BY entry_id ORDER BY entry_id",
    )?;
    let rows = query
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        (1..=rows.len()).contains(&count),
        "Expected 1 to {} entries",
        rows.len()
    );
    timings(&db)?;
    let mut source = db.prepare("SELECT display,entry_id,locator FROM headwords WHERE row=?")?;
    let sections = Sections {
        forms: true,
        etymology: true,
        quotations: true,
    };
    let (mut links, mut cited, mut unresolved, mut matched, mut ambiguous, mut missing) =
        (0usize, 0, 0, 0, 0, 0);
    // Select the midpoint of each equal population interval. Alternate Word
    // List spellings cannot give an entry more than one slot in the sample.
    for i in 0..count {
        let row = rows[((2 * i + 1) as u64 * rows.len() as u64 / (2 * count) as u64) as usize];
        let hit = source.query_row([row], |r| {
            let spelling: String = r.get(0)?;
            Ok(Hit {
                row,
                label: spelling.clone(),
                spelling,
                entry_id: r.get(1)?,
                locator: r.get(2)?,
                is_variant: false,
            })
        })?;
        let doc = render::document(&db, &hit, sections)?;
        links += doc.links.len();
        for link in doc.links.iter().filter(|link| !link.sense.is_empty()) {
            cited += 1;
            let Some(target) = render::target(&db, link)? else {
                unresolved += 1;
                continue;
            };
            let destination = render::document(&db, &target, sections)?;
            match sense::resolve(
                destination.sense_index.iter().map(String::as_str),
                &link.sense,
            ) {
                Ok(_) => matched += 1,
                Err(Miss::Missing) => missing += 1,
                Err(Miss::Ambiguous) => ambiguous += 1,
            }
        }
    }
    println!(
        "Sample: {count}/{} distinct main entries, all sections enabled",
        rows.len()
    );
    println!(
        "Visible links: {links}, with sense labels: {cited}, no unique target entry: {unresolved}"
    );
    println!(
        "Citations with a unique target entry: {}, matched: {matched}, ambiguous: {ambiguous}, missing: {missing}",
        cited - unresolved
    );
    Ok(())
}
