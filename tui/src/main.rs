mod clipboard;
mod ui;

use anyhow::{Context, Result, bail};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseButton, MouseEventKind,
};
use oed_tui::{
    lookup::{self, Hit},
    render,
};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};
use ui::App;

fn open(path: &Path) -> Result<Connection> {
    let db =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).with_context(|| {
            format!(
                "Cannot open {}. Use --database PATH or build it following extract/README.md",
                path.display()
            )
        })?;
    for sql in [
        "SELECT row, key, display, is_variant, entry_id, locator FROM headwords",
        "SELECT entry_id, headword, markup FROM entries",
        "SELECT row, qualifier FROM word_list_labels",
        "SELECT entry_id, locator, byte_start, byte_end FROM entry_locators",
        "SELECT entry_id, seq, ipa, context FROM pronunciations",
    ] {
        db.prepare(sql)
            .context("Incompatible database. See extract/README.md for rebuild instructions")?;
    }
    Ok(db)
}

enum Update {
    Batch(Vec<Hit>),
    Done(Result<()>),
}

// Dropping an old search also interrupts SQLite while it is still sorting.
struct Search {
    rx: Receiver<Update>,
    cancelled: Arc<AtomicBool>,
}
impl Drop for Search {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
impl Search {
    fn start(path: PathBuf, query: String, original: bool) -> Self {
        let (tx, rx) = mpsc::sync_channel(8);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        thread::spawn(move || {
            let run = || {
                let db = open(&path)?;
                db.progress_handler(2000, Some(move || stop.load(Ordering::Relaxed)));
                lookup::ordered_batches(&db, &query, original, |rows| {
                    tx.send(Update::Batch(rows)).is_ok()
                })
            };
            let _ = tx.send(Update::Done(run()));
        });
        Self { rx, cancelled }
    }
}

fn run(path: PathBuf, db: Connection, terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let mut app = App::default();
    let size = terminal.size()?;
    app.resize(size.width, size.height);
    let mut history = VecDeque::new();
    let references = open(&path)?;
    // A separate reply channel per click lets navigation discard an obsolete
    // response without waiting for the worker or matching entry IDs.
    type Reply = Result<Option<Hit>>;
    let (follow, links) = mpsc::channel::<(render::Link, mpsc::Sender<Reply>)>();
    thread::spawn(move || {
        while let Ok(mut job) = links.recv() {
            for newer in links.try_iter() {
                job = newer;
            }
            let (link, reply) = job;
            let _ = reply.send(render::target(&references, &link));
        }
    });
    let mut pending: Option<(render::Link, Receiver<Reply>)> = None;
    let mut search: Option<Search> = None;
    let (requests, work) = mpsc::channel::<(Hit, render::Sections)>();
    let (results, rendered) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(mut request) = work.recv() {
            // Skip intermediate selections during fast keyboard navigation.
            for newer in work.try_iter() {
                request = newer;
            }
            let (hit, sections) = request;
            let body = render::document(&db, &hit, sections).unwrap_or_else(|e| render::Document {
                sense_index: vec![],
                body: format!("Cannot display this entry: {e:#}"),
                links: vec![],
            });
            if results.send(((hit.row, sections), body)).is_err() {
                break;
            }
        }
    });
    let mut requested = None;
    let mut dirty = true;
    let mut clipboard = clipboard::Clipboard::default();
    let mut expires = None;
    loop {
        if let Some(job) = &search {
            let mut finished = false;
            for update in job.rx.try_iter().take(64) {
                dirty = true;
                match update {
                    Update::Batch(rows) => app.append(rows),
                    Update::Done(result) => {
                        app.finish(result);
                        finished = true;
                    }
                }
            }
            if finished {
                search = None;
            }
        }
        if let Some((link, rx)) = pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => pending = Some((link, rx)),
                Err(mpsc::TryRecvError::Disconnected) => bail!("Reference reader stopped"),
                Ok(result) => {
                    dirty = true;
                    match result {
                        Ok(hit) => {
                            let next = app.destination(&link, hit);
                            if next.hits.is_empty() {
                                search = Some(Search::start(
                                    path.clone(),
                                    next.query.clone(),
                                    next.original,
                                ));
                            }
                            if history.len() == 32 {
                                history.pop_front();
                            }
                            history.push_back(std::mem::replace(&mut app, next));
                            requested = None;
                        }
                        Err(e) => app.notice = format!("Cannot open reference: {e}"),
                    }
                }
            }
        }
        let selected = app.hits.get(app.selected);
        if !app.restoring() && selected.map(|h| (h.row, app.sections)) != requested {
            requested = selected.map(|h| (h.row, app.sections));
            let next = selected.cloned();
            app.set_body(String::new());
            if let Some(hit) = next {
                requests
                    .send((hit, app.sections))
                    .context("Entry reader stopped")?;
            }
            dirty = true;
        }
        for (row, body) in rendered.try_iter() {
            if Some(row) == requested {
                app.set_document(body);
                dirty = true;
            }
        }
        if expires.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
            expires = None;
            app.copy_status = None;
            dirty = true;
        }
        if dirty {
            terminal.draw(|frame| app.draw(frame))?;
            dirty = false;
        }
        if !event::poll(Duration::from_millis(25))? {
            continue;
        }
        dirty = true;
        let action = match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
            Event::Mouse(mouse)
                if matches!(
                    mouse.kind,
                    MouseEventKind::Down(MouseButton::Left)
                        | MouseEventKind::Drag(MouseButton::Left)
                        | MouseEventKind::Up(MouseButton::Left)
                        | MouseEventKind::ScrollUp
                        | MouseEventKind::ScrollDown
                ) =>
            {
                app.mouse(mouse)
            }
            Event::Resize(columns, rows) => {
                app.resize(columns, rows);
                continue;
            }
            _ => {
                dirty = false;
                continue;
            }
        };
        // New key presses and mouse actions supersede an outstanding follow.
        pending = None;
        match action {
            ui::Action::Copy(text) => {
                app.copy_status = Some(if clipboard.copy(&text).is_ok() {
                    "Copied to clipboard"
                } else {
                    "Clipboard unavailable · selection retained"
                });
                expires = Some(std::time::Instant::now() + Duration::from_secs(2));
            }
            ui::Action::Quit => break,
            ui::Action::Follow(i) => {
                let link = app.links[i].clone();
                let (tx, rx) = mpsc::channel();
                follow
                    .send((link.clone(), tx))
                    .context("Reference reader stopped")?;
                pending = Some((link, rx));
            }
            ui::Action::Back => {
                if let Some(previous) = history.pop_back() {
                    search = None;
                    let current = std::mem::replace(&mut app, previous);
                    app.clear_link();
                    requested = app.hits.get(app.selected).map(|h| (h.row, app.sections));
                    app.inherit_display(&current);
                }
            }
            ui::Action::Search => {
                if !app.restoring() {
                    history.clear();
                    app.linked = false;
                    app.sense = None;
                    requested = None;
                }
                search = Some(Search::start(path.clone(), app.query.clone(), app.original));
            }
            ui::Action::None => {}
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = match args.next().as_deref().and_then(|v| v.to_str()) {
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../build/sqlite/oed.db"),
        Some("--database") => PathBuf::from(args.next().context("Expected --database PATH")?),
        Some("-h" | "--help") => {
            println!("Usage: oed-tui [--database PATH]");
            return Ok(());
        }
        _ => bail!("Usage: oed-tui [--database PATH]"),
    };
    if args.next().is_some() {
        bail!("Usage: oed-tui [--database PATH]");
    }
    let db = open(&path)?;
    let mut terminal = ratatui::init();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = crossterm::execute!(std::io::stdout(), DisableMouseCapture);
        previous(info);
    }));
    let result = crossterm::execute!(std::io::stdout(), EnableMouseCapture)
        .context("Cannot enable mouse capture")
        .and_then(|()| run(path, db, &mut terminal));
    let cleanup = crossterm::execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result?;
    cleanup.context("Cannot disable mouse capture")
}

#[test]
fn missing_database_is_never_created() {
    let path = std::env::temp_dir().join(format!("oed-missing-{}.db", std::process::id()));
    assert!(open(&path).is_err());
    assert!(!path.exists());
}
