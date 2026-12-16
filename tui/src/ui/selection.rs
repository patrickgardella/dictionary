use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Selection {
    drag: Option<Drag>,
    last: Option<(Position, Instant)>,
}

struct Drag {
    area: Rect,
    origin: Position,
    end: Position,
    held: bool,
    rows: Vec<(String, bool)>,
}

impl Drag {
    fn range(&self, y: u16) -> Option<(usize, usize)> {
        let (mut a, mut b) = (self.origin, self.end);
        if (a.y, a.x) > (b.y, b.x) {
            std::mem::swap(&mut a, &mut b);
        }
        if !(a.y..=b.y).contains(&y) {
            return None;
        }
        let left = if y == a.y { a.x } else { self.area.x };
        let right = if y == b.y { b.x + 1 } else { self.area.right() };
        Some((
            (left - self.area.x) as usize,
            (right - self.area.x) as usize,
        ))
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (i, (line, continued)) in self.rows.iter().enumerate() {
            let Some((left, right)) = self.range(self.area.y + i as u16) else {
                continue;
            };
            let mut x = 0;
            let mut part = String::new();
            for g in line.graphemes(true) {
                let next = x + g.width();
                if x < right && next > left {
                    part.push_str(g);
                }
                x = next;
            }
            let part = part.trim().trim_start_matches(['┃', '│']).trim_start();
            if !out.is_empty() {
                if !continued {
                    out.push('\n');
                } else if !part.is_empty() {
                    out.push(' ');
                }
            }
            out.push_str(part);
        }
        out.trim().to_owned()
    }

    fn word(&mut self) -> bool {
        let Some((row, _)) = self.rows.get((self.origin.y - self.area.y) as usize) else {
            return false;
        };
        for (byte, word) in row.unicode_word_indices() {
            let start = self.area.x + row[..byte].width() as u16;
            let end = start.saturating_add(word.width() as u16);
            if (start..end).contains(&self.origin.x) {
                self.origin.x = start;
                self.end.x = end.min(self.area.right()) - 1;
                return true;
            }
        }
        false
    }
}

impl App {
    pub(super) fn clear_selection(&mut self) -> bool {
        self.selection.last = None;
        self.selection.drag.take().is_some()
    }

    pub(super) fn highlight(&self, f: &mut Frame) {
        let Some(d) = &self.selection.drag else {
            return;
        };
        if d.held && d.origin == d.end {
            return;
        }
        for y in d.area.y..d.area.bottom() {
            if let Some((l, r)) = d.range(y) {
                f.buffer_mut().set_style(
                    Rect::new(d.area.x + l as u16, y, (r - l) as u16, 1),
                    Style::default().black().on_light_blue(),
                );
            }
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) -> Action {
        use MouseEventKind::*;
        let p = Position::new(event.column, event.row);
        match event.kind {
            Down(MouseButton::Left) => {
                self.selection.drag = None;
                self.notice.clear();
                let (area, rows) = if self.targets.entry.contains(p) {
                    let area = self.targets.entry;
                    let rows = self
                        .lines
                        .iter()
                        .enumerate()
                        .skip(self.scroll)
                        .take(area.height as usize)
                        .map(|(i, s)| (s.clone(), self.continuations.contains(&i)))
                        .collect();
                    (area, rows)
                } else if self.targets.results.contains(p) {
                    let area = self.targets.results;
                    let rows = self
                        .hits
                        .iter()
                        .skip(self.targets.first)
                        .take(area.height as usize)
                        .map(|hit| (format!("   {}", safe(&hit.label)), false))
                        .collect();
                    (area, rows)
                } else {
                    return Action::None;
                };
                self.selection.drag = Some(self::Drag {
                    area,
                    rows,
                    origin: p,
                    end: p,
                    held: true,
                });
            }
            Drag(MouseButton::Left) | Up(MouseButton::Left) => {
                let Some(d) = self.selection.drag.as_mut().filter(|d| d.held) else {
                    return Action::None;
                };
                d.end = Position::new(
                    p.x.clamp(d.area.x, d.area.right() - 1),
                    p.y.clamp(d.area.y, d.area.bottom() - 1),
                );
                if matches!(event.kind, Drag(_)) {
                    return Action::None;
                }
                d.held = false;
                let last = self.selection.last.take();
                if d.origin == d.end {
                    if p != d.origin {
                        self.selection.drag = None;
                        return Action::None;
                    }
                    if !last
                        .is_some_and(|(q, t)| q == p && t.elapsed() < Duration::from_millis(400))
                        || !d.word()
                    {
                        self.selection.drag = None;
                        self.selection.last = Some((p, Instant::now()));
                        return self.click_or_scroll(MouseEvent {
                            kind: Down(MouseButton::Left),
                            ..event
                        });
                    }
                }
                let mut text = d.text();
                if d.area == self.targets.entry {
                    static LINK: std::sync::LazyLock<regex::Regex> =
                        std::sync::LazyLock::new(|| regex::Regex::new(r" ?\[([0-9]+)\]").unwrap());
                    text = LINK
                        .replace_all(&text, |c: &regex::Captures<'_>| {
                            if c[1]
                                .parse::<usize>()
                                .is_ok_and(|n| (1..=self.links.len()).contains(&n))
                            {
                                String::new()
                            } else {
                                c[0].to_owned()
                            }
                        })
                        .into_owned();
                }
                if !text.trim().is_empty() {
                    return Action::Copy(text);
                }
            }
            ScrollUp | ScrollDown => {
                self.clear_selection();
                return self.click_or_scroll(event);
            }
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn send(app: &mut App, kind: MouseEventKind, x: u16, y: u16) -> Action {
        app.mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    }
    fn reader() -> App {
        let mut app = App {
            hits: vec![Hit {
                row: 1,
                spelling: "bell".into(),
                entry_id: 1,
                locator: 1,
                is_variant: false,
                label: "bell".into(),
            }],
            focus: Focus::Entry,
            ..Default::default()
        };
        app.set_body("bell\n  Quotation: 1900 “One small bell [1] rings twice.”\n界 café".into());
        app.links.push(Link {
            label: "bell".into(),
            word: "bell".into(),
            grammar: String::new(),
            number: String::new(),
            sense: String::new(),
        });
        let mut t = Terminal::new(backend::TestBackend::new(26, 18)).unwrap();
        t.draw(|f| app.draw(f)).unwrap();
        app
    }
    #[test]
    fn reverse_drag_joins_wrapped_quotes_and_omits_controls() {
        let mut app = reader();
        let end = 4 + app.lines.len() as u16 - 2;
        send(&mut app, MouseEventKind::Down(MouseButton::Left), 24, end);
        send(&mut app, MouseEventKind::Drag(MouseButton::Left), 1, 6);
        let mut t = Terminal::new(backend::TestBackend::new(26, 18)).unwrap();
        t.draw(|f| app.draw(f)).unwrap();
        assert!(
            t.backend()
                .buffer()
                .content
                .iter()
                .any(|cell| cell.bg == Color::LightBlue)
        );
        assert_eq!(
            send(&mut app, MouseEventKind::Up(MouseButton::Left), 1, 6),
            Action::Copy("1900 “One small bell rings twice.”".into())
        );
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Action::None
        );
        assert!(app.selection.drag.is_none());
    }
    #[test]
    fn double_click_unicode_and_link_drag() {
        let mut app = reader();
        let y = app.lines.len() as u16 + 3;
        let down = MouseEventKind::Down(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        send(&mut app, down, 5, y);
        send(&mut app, up, 5, y);
        send(&mut app, down, 5, y);
        assert_eq!(send(&mut app, up, 5, y), Action::Copy("café".into()));
        let (area, _) = app.targets.links[0];
        assert_eq!(send(&mut app, down, area.x, area.y), Action::None);
        assert!(matches!(send(&mut app, up, 1, 6), Action::Copy(_)));
        send(&mut app, down, area.x, area.y);
        assert_eq!(send(&mut app, up, area.x, area.y), Action::Follow(0));
    }
}
