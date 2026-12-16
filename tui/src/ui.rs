mod selection;
use crossterm::event::{
    KeyCode, KeyCode::*, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use oed_tui::{
    lookup::Hit,
    render::{Document, LINK_MARK, Link},
};
use ratatui::{
    prelude::*,
    widgets::{Block, Paragraph},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Default, PartialEq, Clone, Copy)]
enum Focus {
    #[default]
    Search,
    Results,
    Entry,
}

#[derive(PartialEq, Debug)]
pub enum Action {
    None,
    Search,
    Quit,
    Copy(String),
    Follow(usize),
    Back,
}

// Screen cells from the most recent frame, including wrapping and scrolling.
#[derive(Default)]
struct MouseTargets {
    results: Rect,
    first: usize,
    entry: Rect,
    links: Vec<(Rect, usize)>,
}

#[derive(Default)]
pub struct App {
    targets: MouseTargets,
    input: String,
    pub query: String,
    pub original: bool,
    pub sections: oed_tui::render::Sections,
    manual_etymology: bool,
    manual_quotations: bool,
    restore_row: Option<i64>,
    cursor: usize,
    focus: Focus,
    pub hits: Vec<Hit>,
    pub selected: usize,
    busy: bool,
    message: String,
    body: String,
    pub links: Vec<Link>,
    active: Option<usize>,
    pub linked: bool,
    pub sense: Option<String>,
    sense_index: Vec<String>,
    pub notice: String,
    selection: selection::Selection,
    continuations: std::collections::HashSet<usize>,
    sources: Vec<usize>,
    pub copy_status: Option<&'static str>,
    lines: Vec<String>,
    quote_depths: Vec<usize>,
    width: usize,
    height: usize,
    scroll: usize,
}

fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .collect()
}
fn pane(title: String, active: bool) -> Block<'static> {
    Block::bordered()
        .title(title.bold())
        .border_style(if active { Color::Cyan } else { Color::DarkGray })
}

#[derive(Default)]
struct Wrapped {
    lines: Vec<String>,
    /// Lines that continue the previous one after a soft wrap.
    continuations: std::collections::HashSet<usize>,
    /// The first wrapped line of each body line.
    sources: Vec<usize>,
}

// Apply terminal spacing after rendering so CLI comparisons still check the content.
#[cfg(test)]
fn entry_lines(body: &str, width: usize) -> Vec<String> {
    wrap_entry(body, width).lines
}
fn wrap_entry(body: &str, width: usize) -> Wrapped {
    use std::sync::LazyLock;
    static LABEL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:(?:[0-9]+[a-z]?|[IVXLCDM]+|[A-Z]|[a-z])\. )+").unwrap()
    });
    static NESTED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^((?:(?:[IVXLCDM]+|[A-Z])\. )*[0-9]+[a-z]\. )([a-z]\. )").unwrap()
    });
    let mut source = body.lines().peekable();
    let Some(title) = source.next() else {
        return Wrapped::default();
    };
    let mut soft = std::collections::HashSet::new();
    let mut sources = vec![0];
    let mut heading = title.to_owned();
    while let Some(ipa) = source.next_if(|line| line.starts_with("IPA /")) {
        sources.push(0);
        if heading.width() + 3 + ipa.width() <= width {
            heading.push_str(" — ");
        } else {
            heading.push('\n');
        }
        heading.push_str(ipa);
    }
    let options = textwrap::Options::new(width).wrap_algorithm(textwrap::WrapAlgorithm::FirstFit);
    let mut lines: Vec<String> = textwrap::wrap(&heading, options.clone())
        .into_iter()
        .map(|s| s.into_owned())
        .collect();
    let mut previous_section = true;
    let mut indent = String::new();
    let mut last_number = None;
    let mut parent = "";
    for line in source {
        let nested;
        let line = if let Some(parts) = NESTED.captures(line) {
            let prefix = parts.get(1).unwrap().as_str();
            if parent != prefix {
                lines.push(prefix.trim_end().to_owned());
                parent = prefix;
            }
            nested = format!("{}{}", " ".repeat(prefix.len()), &line[prefix.len()..]);
            nested.as_str()
        } else {
            if !line.starts_with("  Quotation: ") {
                parent = LABEL.find(line).map_or("", |m| m.as_str());
            }
            line
        };
        let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &line[..line.len() - number.len()];
        let new_group = !digits.is_empty()
            && LABEL.is_match(line)
            && last_number
                .replace(digits.to_owned())
                .is_some_and(|old| old != digits);
        let section = line.starts_with("Forms: ")
            || line.starts_with("Form: ")
            || line.starts_with("Etymology: ")
            || line.starts_with("See ");

        if previous_section || section || new_group || line == "Derivatives" {
            lines.push(String::new());
        }
        previous_section = section;
        let start = lines.len();
        sources.push(start);
        if let Some(citation) = line.strip_prefix("  Quotation: ") {
            let first = format!("{indent}  ┃ ");
            let rest = format!("{indent}  │ ");
            let style = options
                .clone()
                .initial_indent(&first)
                .subsequent_indent(&rest);
            lines.extend(
                textwrap::wrap(citation, style)
                    .into_iter()
                    .map(|s| s.into_owned()),
            );
            soft.extend(start + 1..lines.len());
            continue;
        }
        let size = LABEL
            .find(line.trim_start())
            .map_or(0, |m| line.len() - line.trim_start().len() + m.end());
        indent = " ".repeat(size.min(width / 2));
        let style = options.clone().subsequent_indent(&indent);
        lines.extend(
            textwrap::wrap(line, style)
                .into_iter()
                .map(|s| s.into_owned()),
        );
        soft.extend(start + 1..lines.len());
    }
    Wrapped {
        lines,
        continuations: soft,
        sources,
    }
}

// Cache the nesting level at each line break so scrolling can start mid-quotation.
fn quote_depths(lines: &[String]) -> Vec<usize> {
    let mut depth: usize = 0;
    lines
        .iter()
        .map(|line| {
            let text = line.trim_start();
            if !text.starts_with("│ ") {
                depth = 0;
            }
            let initial = depth;
            if text.starts_with("┃ ") || text.starts_with("│ ") {
                for c in text.chars() {
                    match c {
                        '“' => depth += 1,
                        '”' => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                }
            }
            initial
        })
        .collect()
}

impl App {
    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.clear_selection();
        let roomy = columns >= 100 && rows >= 28;
        if !self.manual_etymology {
            self.sections.etymology = roomy;
        }
        if !self.manual_quotations {
            self.sections.quotations = roomy;
        }
    }

    pub fn inherit_display(&mut self, current: &Self) {
        self.sections = current.sections;
        self.manual_etymology = current.manual_etymology;
        self.manual_quotations = current.manual_quotations;
    }

    fn begin(&mut self, restore_row: Option<i64>) -> Action {
        self.restore_row = restore_row;
        self.hits.clear();
        self.selected = 0;
        self.message.clear();
        self.busy = true;
        if restore_row.is_none() {
            self.set_body(String::new());
        }
        Action::Search
    }

    pub fn restoring(&self) -> bool {
        self.restore_row.is_some()
    }

    pub fn append(&mut self, rows: Vec<Hit>) {
        if let Some(target) = self.restore_row
            && let Some(index) = rows.iter().position(|hit| hit.row == target)
        {
            self.selected = self.hits.len() + index;
            self.restore_row = None;
        }
        self.hits.extend(rows);
    }

    pub fn finish(&mut self, result: anyhow::Result<()>) {
        self.busy = false;
        self.restore_row = None;
        if let Err(e) = result {
            self.hits.clear();
            self.message = safe(&e.to_string());
            self.focus = Focus::Search;
        } else if self.hits.is_empty() {
            self.message = "No matches. Edit the search above.".into();
            self.focus = Focus::Search;
        } else if self.hits.len() == 1 && self.focus == Focus::Results {
            self.focus = Focus::Entry;
        }
    }

    pub fn clear_link(&mut self) {
        self.active = None;
    }

    pub fn set_document(&mut self, doc: Document) {
        self.set_body(doc.body);
        self.links = doc.links;
        self.sense_index = doc.sense_index;
    }

    pub fn destination(&self, link: &Link, hit: Option<Hit>) -> Self {
        let mut next = Self {
            input: link.word.clone(),
            query: link.word.clone(),
            cursor: link.word.len(),
            original: self.original,
            linked: true,
            focus: Focus::Results,
            ..Self::default()
        };
        next.inherit_display(self);
        if let Some(hit) = hit {
            next.hits.push(hit);
            next.focus = Focus::Entry;
            next.sense = Some(link.sense.clone());
        } else {
            next.busy = true;
        }
        next
    }

    pub fn set_body(&mut self, body: String) {
        self.clear_selection();
        self.links.clear();
        self.sense_index.clear();
        self.active = None;
        self.body = safe(&body);
        self.width = 0;
        self.scroll = 0;
    }

    fn edit(&mut self, key: KeyEvent) -> Action {
        let before = self.input[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
        let after = self.input[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |g| self.cursor + g.len());
        match key.code {
            Enter => {
                self.query.clone_from(&self.input);
                self.focus = Focus::Results;
                return self.begin(None);
            }
            Esc | Down if !self.hits.is_empty() => self.focus = Focus::Results,
            Esc => return Action::Quit,
            Left => self.cursor = before,
            Right => self.cursor = after,
            Home => self.cursor = 0,
            End => self.cursor = self.input.len(),
            Backspace => {
                self.input.drain(before..self.cursor);
                self.cursor = before;
            }
            Delete => {
                self.input.drain(self.cursor..after);
            }
            Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.clear();
                self.cursor = 0;
            }
            Char(c) if !c.is_control() && !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            _ => {}
        }
        Action::None
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.copy_status = None;
        if self.clear_selection() && key.code == Esc {
            return Action::None;
        }
        if key.code == Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Action::Quit;
        }
        self.notice.clear();
        if self.linked && key.code == Esc {
            return Action::Back;
        }
        let tab = matches!(key.code, Tab | BackTab);
        if self.focus == Focus::Search && !tab {
            return self.edit(key);
        }
        let reading = self.focus == Focus::Entry;
        let last = self.hits.len().saturating_sub(1);
        let page = self.height.saturating_sub(1).max(1);
        let n = self.links.len();
        if tab || matches!(key.code, Char('[' | ']' | '1'..='9')) {
            if n == 0 {
                self.notice = if self.busy || (!self.hits.is_empty() && self.body.is_empty()) {
                    " Loading references…"
                } else {
                    " No links in this view"
                }
                .into();
                return Action::None;
            }
            let next = match key.code {
                Char(c @ '1'..='9') => (c as usize) - ('1' as usize),
                BackTab | Char('[') => (self.active.unwrap_or(0) + n - 1) % n,
                _ => self.active.map_or(0, |i| (i + 1) % n),
            };
            if next >= n {
                self.notice = format!(" No link [{}] in this view", next + 1);
                return Action::None;
            }
            self.focus = Focus::Entry;
            self.active = Some(next);
            return Action::None;
        }
        if !matches!(key.code, Enter | Esc) {
            self.active = None;
        }
        match key.code {
            Enter if reading && let Some(i) = self.active => {
                if !self.busy {
                    return Action::Follow(i);
                }
                self.notice = "Waiting for results…".into();
            }
            Esc if self.active.is_some() => self.active = None,
            Char('f') => self.sections.forms ^= true,
            Char('e') => {
                self.manual_etymology = true;
                self.sections.etymology ^= true;
            }
            Char('Q') => {
                self.manual_quotations = true;
                self.sections.quotations ^= true;
            }
            Char('o') => {
                self.original ^= true;
                let row = self
                    .restore_row
                    .or_else(|| self.hits.get(self.selected).map(|hit| hit.row));
                return self.begin(row);
            }
            Char('q') => return Action::Quit,
            Char('/') => {
                self.input.clear();
                self.cursor = 0;
                self.focus = Focus::Search;
            }
            Esc if reading => self.focus = Focus::Results,
            Esc => self.focus = Focus::Search,
            Enter | Right if !self.hits.is_empty() => {
                self.focus = if reading {
                    Focus::Results
                } else {
                    Focus::Entry
                }
            }
            Left if reading => self.focus = Focus::Results,
            Up | Down | PageUp | PageDown | Home | End => {
                self.restore_row = None;
                let (pos, max) = if reading {
                    (
                        &mut self.scroll,
                        self.lines.len().saturating_sub(self.height),
                    )
                } else {
                    (&mut self.selected, last)
                };
                *pos = match key.code {
                    Home => 0,
                    End => max,
                    Up => pos.saturating_sub(1),
                    Down => *pos + 1,
                    PageUp => pos.saturating_sub(page),
                    _ => *pos + page,
                }
                .min(max);
            }
            _ => {}
        }
        Action::None
    }

    fn click_or_scroll(&mut self, event: MouseEvent) -> Action {
        use MouseEventKind::{Down, ScrollDown, ScrollUp};
        let point = Position::new(event.column, event.row);
        let results = self.targets.results;
        let in_results = results.contains(point);
        if self.hits.is_empty() || !(in_results || self.targets.entry.contains(point)) {
            return Action::None;
        }
        self.notice.clear();
        self.active = None;
        match event.kind {
            Down(MouseButton::Left) if in_results => {
                let index = self.targets.first + usize::from(event.row - results.y);
                if index < self.hits.len() {
                    self.restore_row = None;
                    self.selected = index;
                    self.focus = Focus::Entry;
                }
            }
            Down(MouseButton::Left) => {
                self.focus = Focus::Entry;
                if let Some(&(_, index)) = self
                    .targets
                    .links
                    .iter()
                    .find(|(area, _)| area.contains(point))
                {
                    if self.busy {
                        self.notice = "Waiting for results…".into();
                    } else {
                        return Action::Follow(index);
                    }
                }
            }
            ScrollDown | ScrollUp => {
                self.focus = if in_results {
                    Focus::Results
                } else {
                    Focus::Entry
                };
                let code = if event.kind == ScrollDown {
                    KeyCode::Down
                } else {
                    Up
                };
                let steps = if in_results { 1 } else { 3 };
                for _ in 0..steps {
                    self.key(KeyEvent::new(code, KeyModifiers::NONE));
                }
            }
            _ => {}
        }
        Action::None
    }

    pub fn draw(&mut self, f: &mut Frame) {
        self.targets = MouseTargets::default();
        let area = f.area();
        if area.width < 24 || area.height < 8 {
            f.render_widget(Paragraph::new("Enlarge terminal · Ctrl-C exits"), area);
            return;
        }
        let [top, center, controls, footer] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let editing = self.focus == Focus::Search;
        let reading = self.focus == Focus::Entry;
        let mut prefix = &self.input[..self.cursor];
        let max = top.width as usize - 5;
        while prefix.width() > max {
            prefix = &prefix[prefix.graphemes(true).next().unwrap().len()..];
        }
        let visible = &self.input[self.cursor - prefix.len()..];
        f.render_widget(
            Paragraph::new(format!(" {visible}")).block(pane(" OED  /  Headword ".into(), editing)),
            top,
        );
        if editing {
            f.set_cursor_position((top.x + 2 + prefix.width() as u16, top.y + 1));
        }
        let split = area.width >= 76;
        let [left, right] = if split {
            Layout::horizontal([
                Constraint::Length((area.width / 3).min(42)),
                Constraint::Min(0),
            ])
            .areas(center)
        } else {
            [center, center]
        };
        self.height = center.height as usize - 2;
        if split || !reading {
            let count = self.hits.len();
            let title = if self.busy {
                format!(" Searching · {count} ")
            } else if count == 0 {
                " Results ".into()
            } else {
                format!(" Results · {} / {} ", self.selected + 1, count)
            };
            let start = self
                .selected
                .saturating_sub(self.height / 2)
                .min(count.saturating_sub(self.height));
            self.targets.results = left.inner(Margin::new(1, 1));
            self.targets.first = start;
            let rows: Vec<Line> = self
                .hits
                .iter()
                .enumerate()
                .skip(start)
                .take(self.height)
                .map(|(i, hit)| {
                    let label = safe(&hit.label);
                    if i == self.selected && !self.restoring() {
                        Line::from(format!(" › {label}")).black().on_cyan().bold()
                    } else {
                        Line::from(format!("   {label}"))
                    }
                })
                .collect();
            let list = if count > 0 {
                Paragraph::new(rows)
            } else {
                let msg = if self.busy {
                    "Searching…"
                } else if self.message.is_empty() {
                    "Enter a word or use * and ? for wildcards."
                } else {
                    &self.message
                };
                Paragraph::new(msg).wrap(ratatui::widgets::Wrap { trim: true })
            };
            f.render_widget(list.block(pane(title, self.focus == Focus::Results)), left);
        }
        if split || reading {
            self.entry(f, right, reading);
        }
        if !editing {
            let names = if area.width >= 60 {
                [
                    "f Forms",
                    "e Etymology",
                    "Q Quotations",
                    "o Word List order",
                ]
            } else if area.width >= 38 {
                ["f Forms", "e Etym", "Q Quotes", "o CD"]
            } else {
                ["f", "e", "Q", "o CD"]
            };
            let states = [
                self.sections.forms,
                self.sections.etymology,
                self.sections.quotations,
                self.original,
            ];
            let spans = names
                .into_iter()
                .zip(states)
                .map(|(label, on)| {
                    let text = format!(" {}{label} ", if on { "+" } else { " " });
                    if on {
                        text.black().on_cyan()
                    } else {
                        text.gray()
                    }
                })
                .collect::<Vec<_>>();
            f.render_widget(Line::from(spans), controls);
        }
        self.highlight(f);
        let link_help;
        let help = match (self.focus, self.copy_status, self.active) {
            (_, Some(status), _) => status,
            _ if !self.notice.is_empty() => &self.notice,
            (Focus::Entry, _, Some(i)) => {
                link_help = format!(
                    " [{}] Enter follow · {}   Tab next   Esc back",
                    i + 1,
                    safe(&self.links[i].label)
                );
                &link_help
            }
            (Focus::Entry | Focus::Results, ..) if !self.links.is_empty() => {
                " Tab or ] links   1–9 select   ↑↓ move   Esc back   / search   q quit"
            }
            (Focus::Entry, ..) if self.linked => " Esc back   ↑↓ scroll   / search   q quit",
            (Focus::Search, ..) => {
                " Enter search   Ctrl-U clear   * any length   ? one   Ctrl-C quit"
            }
            (Focus::Results, ..) => " ↑↓ select   Enter read   / new search   Esc edit   q quit",
            (Focus::Entry, ..) => " ↑↓ scroll   PgUp/PgDn page   Esc results   / search   q quit",
        };
        f.render_widget(Paragraph::new(help).cyan(), footer);
    }

    fn entry(&mut self, f: &mut Frame, rect: Rect, reading: bool) {
        let inner = rect.inner(Margin::new(1, 1));
        self.targets.entry = inner;
        let width = rect.width as usize - 2;
        if width != self.width {
            let anchor: usize = self
                .lines
                .iter()
                .take(self.scroll)
                .map(|s| s.len() + 1)
                .sum();
            self.width = width;
            let wrapped = wrap_entry(&self.body, width);
            self.lines = wrapped.lines;
            self.continuations = wrapped.continuations;
            self.sources = wrapped.sources;
            self.quote_depths = quote_depths(&self.lines);
            let mut offset = 0;
            self.scroll = self
                .lines
                .iter()
                .take_while(|s| {
                    offset += s.len() + 1;
                    offset <= anchor
                })
                .count();
        }
        if !self.body.is_empty()
            && let Some(sense) = self.sense.take()
            && !sense.is_empty()
        {
            use oed_tui::sense::{Miss, resolve};
            match resolve(self.sense_index.iter().map(String::as_str), &sense) {
                Ok(index) => self.scroll = self.sources[index],
                Err(reason) => {
                    self.scroll = 0;
                    let issue = match reason {
                        Miss::Missing => "unavailable",
                        Miss::Ambiguous => "ambiguous",
                    };
                    self.notice = format!(" Sense {} {issue} · showing entry", safe(&sense));
                }
            }
        }
        // The entry may have just become visible in a single-pane terminal.
        if let Some(index) = self.active {
            let marker = format!("[{LINK_MARK}{}]", index + 1);
            if let Some(i) = self.lines.iter().position(|s| s.contains(&marker)) {
                self.scroll = i.saturating_sub(self.height / 2);
            }
        }
        self.scroll = self
            .scroll
            .min(self.lines.len().saturating_sub(self.height));
        let title = if self.lines.len() > self.height {
            format!(" Entry · {} / {} ", self.scroll + 1, self.lines.len())
        } else {
            " Entry ".into()
        };
        let content: Vec<Line> = self
            .lines
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.height)
            .map(|(i, s)| {
                if s == "Derivatives" {
                    return Line::from(s.as_str()).bold().underlined().cyan();
                }
                let mut spans = Vec::new();
                let mut start = 0;
                let trimmed = s.trim_start();
                let citation = trimmed.starts_with("┃ ") || trimmed.starts_with("│ ");
                let mut depth = self.quote_depths[i];
                let styled = |level: usize| {
                    if level > 0 {
                        Style::default().green()
                    } else {
                        Style::default()
                    }
                };
                if citation {
                    start = s.len() - trimmed.len() + '┃'.len_utf8();
                    spans.push(s[..start].magenta().bold());
                }
                static MARKER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                    regex::Regex::new(&format!(r"\[{LINK_MARK}([0-9]+)\]|‹[^›]*›|[“”]")).unwrap()
                });
                for cap in MARKER.captures_iter(s) {
                    let m = cap.get(0).unwrap();
                    if matches!(m.as_str(), "“" | "”") {
                        if !citation {
                            continue;
                        }
                        spans.push(Span::styled(&s[start..m.start()], styled(depth)));
                        if m.as_str() == "“" {
                            depth += 1;
                        }
                        spans.push(Span::styled(m.as_str(), styled(depth)));
                        if m.as_str() == "”" {
                            depth = depth.saturating_sub(1);
                        }
                        start = m.end();
                        continue;
                    }
                    if cap.get(1).is_none() {
                        spans.push(Span::styled(&s[start..m.start()], styled(depth)));
                        spans.push(m.as_str().bold().yellow());
                        start = m.end();
                        continue;
                    }
                    spans.push(Span::styled(&s[start..m.start()], styled(depth)));
                    start = m.end();
                    let label = format!("[{}]", &cap[1]);
                    let Some(id) = cap[1]
                        .parse::<usize>()
                        .ok()
                        .filter(|id| (1..=self.links.len()).contains(id))
                    else {
                        spans.push(Span::styled(label, styled(depth)));
                        continue;
                    };
                    // Use terminal cell widths rather than UTF-8 byte offsets.
                    let x = s[..m.start()].width();
                    let len = label.width();
                    if x + len <= width {
                        self.targets.links.push((
                            Rect::new(
                                inner.x + x as u16,
                                inner.y + (i - self.scroll) as u16,
                                len as u16,
                                1,
                            ),
                            id - 1,
                        ));
                    }
                    spans.push(if self.active == Some(id - 1) {
                        label.black().on_cyan()
                    } else {
                        label.cyan().underlined()
                    });
                }
                spans.push(Span::styled(&s[start..], styled(depth)));
                let line = Line::from(spans);
                if i == 0 { line.bold().yellow() } else { line }
            })
            .collect();
        f.render_widget(Paragraph::new(content).block(pane(title, reading)), rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(app: &mut App, code: crossterm::event::KeyCode) -> Action {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }
    fn draw(app: &mut App, width: u16) -> String {
        let mut t = Terminal::new(backend::TestBackend::new(width, 14)).unwrap();
        t.draw(|f| app.draw(f)).unwrap();
        t.backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }
    fn hit(row: i64) -> Hit {
        Hit {
            row,
            spelling: "moonbell".into(),
            entry_id: row,
            locator: row,
            is_variant: false,
            label: format!("moonbell {row}"),
        }
    }
    #[test]
    fn phrase_children_keep_their_indent_across_quotes() {
        let lines = entry_lines(
            "sun\nI. 1e. Phrases\nI. 1e. a. First\n  Quotation: Example\nI. 1e. b. Second phrase with text",
            24,
        );
        assert_eq!(
            lines,
            [
                "sun",
                "",
                "I. 1e. Phrases",
                "       a. First",
                "            ┃ Example",
                "       b. Second phrase",
                "          with text"
            ]
        );
    }

    #[test]
    fn mouse_targets_visible_rows_and_unicode_link_cells() {
        use MouseEventKind::{Down, ScrollDown, ScrollUp};
        let mouse = |kind, column, row| MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        let click = |x, y| mouse(Down(MouseButton::Left), x, y);
        let mut app = App {
            hits: (0..20).map(hit).collect(),
            focus: Focus::Results,
            ..App::default()
        };
        draw(&mut app, 90);
        for expected in 1..=6 {
            app.mouse(mouse(ScrollDown, 3, 5));
            assert_eq!(app.selected, expected);
        }
        assert_eq!(app.selected, 6);
        draw(&mut app, 90);
        app.click_or_scroll(click(2, 5));
        assert_eq!(app.selected, 4);
        assert!(app.focus == Focus::Entry);
        app.set_document(Document {
            sense_index: vec![],
            body: format!("bell\n界é [\u{2060}1] here\n{}", "line\n".repeat(20)),
            links: vec![Link {
                label: "bell".into(),
                word: "bell".into(),
                grammar: String::new(),
                number: String::new(),
                sense: String::new(),
            }],
        });
        draw(&mut app, 90);
        // Left pane is 30 cells, entry border is one, and the prefix is four.
        for x in 35..=37 {
            assert_eq!(app.click_or_scroll(click(x, 6)), Action::Follow(0));
        }
        assert_eq!(app.click_or_scroll(click(38, 6)), Action::None);
        app.mouse(mouse(ScrollDown, 45, 5));
        assert_eq!((app.scroll, app.selected), (3, 4));
        draw(&mut app, 90);
        assert_eq!(app.click_or_scroll(click(35, 6)), Action::None);
        app.mouse(mouse(ScrollUp, 45, 5));
        draw(&mut app, 44);
        assert_eq!(app.click_or_scroll(click(5, 6)), Action::Follow(0));
        press(&mut app, Esc);
        draw(&mut app, 44);
        app.click_or_scroll(click(5, 6));
        assert_eq!(app.selected, 3);
        assert!(app.focus == Focus::Entry);
        draw(&mut app, 20);
        assert_eq!(app.click_or_scroll(click(5, 6)), Action::None);
    }

    #[test]
    fn quoted_words_keep_their_color_when_scrolled_past_the_citation() {
        let mut app = App {
            focus: Focus::Entry,
            ..App::default()
        };
        app.set_body(format!(
            "bell\n  Quotation: 1900 “Alpha {}Zulu” (note)\n  Quotation: Reference only.",
            "word ".repeat(30)
        ));
        let mut terminal = Terminal::new(backend::TestBackend::new(32, 10)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let color = |t: &Terminal<backend::TestBackend>, ch: &str| {
            t.backend()
                .buffer()
                .content
                .iter()
                .find(|cell| cell.symbol() == ch)
                .unwrap()
                .fg
        };
        assert_eq!(color(&terminal, "A"), Color::Green);
        assert_ne!(color(&terminal, "9"), Color::Green);
        app.scroll = app.lines.len();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        assert_eq!(color(&terminal, "Z"), Color::Green);
        assert_ne!(color(&terminal, "("), Color::Green);
        assert!(
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .any(|c| c.symbol() == "│" && c.fg == Color::Magenta)
        );
    }

    #[test]
    fn quotations_have_distinct_starts_and_wrapped_lines() {
        let body = "bell\n1a. Sound.\n  Quotation: 1900 A ringing bell.\n  Quotation: 1920 “Bell.”\n1b. Next.";
        assert_eq!(
            entry_lines(body, 22),
            [
                "bell",
                "",
                "1a. Sound.",
                "      ┃ 1900 A ringing",
                "      │ bell.",
                "      ┃ 1920 “Bell.”",
                "1b. Next."
            ]
        );
    }

    #[test]
    fn responsive_sections_respect_independent_overrides() {
        let mut app = App {
            focus: Focus::Entry,
            ..App::default()
        };
        for (w, h) in [(99, 40), (140, 27), (80, 24)] {
            app.resize(w, h);
            assert!(!app.sections.etymology && !app.sections.quotations);
        }
        app.resize(100, 28);
        assert!(app.sections.etymology && app.sections.quotations);
        press(&mut app, Char('e'));
        app.resize(80, 24);
        assert!(!app.sections.etymology && !app.sections.quotations);
        app.resize(120, 40);
        assert!(!app.sections.etymology && app.sections.quotations);
        app.resize(80, 24);
        press(&mut app, Char('Q'));
        let mut back = App::default();
        back.inherit_display(&app);
        back.resize(80, 24);
        assert!(!back.sections.etymology && back.sections.quotations);
    }

    #[test]
    fn select_reference_and_open_cited_sense() {
        let mut app = App {
            focus: Focus::Entry,
            hits: vec![hit(1)],
            ..App::default()
        };
        let link = Link {
            label: "bell 1b".into(),
            word: "bell".into(),
            grammar: String::new(),
            number: String::new(),
            sense: "1b".into(),
        };
        app.set_document(Document {
            sense_index: vec![],
            body: "moonbell\n1a. One [\u{2060}1].\n1b. Two [\u{2060}2].\n2. Three.\nDerivatives\nHence more."
                .into(),
            links: vec![link.clone(), link],
        });
        draw(&mut app, 44);
        assert_eq!(
            &app.lines[2..],
            [
                "1a. One [\u{2060}1].",
                "1b. Two [\u{2060}2].",
                "",
                "2. Three.",
                "",
                "Derivatives",
                "Hence more."
            ]
        );
        app.focus = Focus::Results;
        press(&mut app, Tab);
        assert!(draw(&mut app, 44).contains("[1] Enter follow"));
        assert_eq!(press(&mut app, Enter), Action::Follow(0));
        press(&mut app, Char('2'));
        assert_eq!(press(&mut app, Enter), Action::Follow(1));
        press(&mut app, Char(']'));
        assert_eq!(app.active, Some(0));
        app.focus = Focus::Search;
        press(&mut app, Char('1'));
        assert_eq!(app.input, "1");
        press(&mut app, Tab);
        assert!(app.focus == Focus::Entry);
        app.clear_link();
        press(&mut app, BackTab);
        assert_eq!(app.active, Some(1));
        press(&mut app, Tab);
        assert_eq!(press(&mut app, Enter), Action::Follow(0));
        let mut next = app.destination(&app.links[0], Some(hit(2)));
        next.set_body(format!(
            "bell\n1a. First.\n1b. Second.\n{}",
            "more\n".repeat(18)
        ));
        next.sense_index = vec!["".into(), "1a. ".into(), "1b. ".into()];
        draw(&mut next, 44);
        assert_eq!(next.lines[next.scroll], "1b. Second.");
        assert_eq!(press(&mut next, Esc), Action::Back);
        assert!(app.destination(&app.links[0], None).busy);
    }

    #[test]
    fn bracketed_digits_in_entry_text_are_not_references() {
        let mut app = App {
            focus: Focus::Entry,
            hits: vec![hit(1)],
            ..App::default()
        };
        app.set_document(Document {
            sense_index: vec![],
            body: "bell\nNote [1] then bell [\u{2060}1].".into(),
            links: vec![Link {
                label: "bell".into(),
                word: "bell".into(),
                grammar: String::new(),
                number: String::new(),
                sense: String::new(),
            }],
        });
        let screen = draw(&mut app, 44);
        assert!(!screen.contains('\u{2060}'));
        assert_eq!(app.targets.links.len(), 1);
        let (area, _) = app.targets.links[0];
        assert_eq!(
            app.click_or_scroll(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: area.x,
                row: area.y,
                modifiers: KeyModifiers::NONE,
            }),
            Action::Follow(0)
        );
        assert_eq!(area.x, 1 + "Note [1] then bell ".len() as u16);
    }

    #[test]
    fn cited_senses_match_with_or_without_part_labels() {
        let body = "bell\nA. I. 1. One.\n  Quotation: x\nA. I. 1. More.\nA. II. 3a. Two.\nB. 1. Three.\nB. 3a. Four.";
        let sense_line =
            |body: &str, sense: &str| oed_tui::sense::resolve(body.lines(), sense).ok();
        assert_eq!(sense_line("bell\nB. 3a. Other.", "A. 3a"), None);
        assert_eq!(sense_line("bell\n1. One.\nB. 1. Other.", "1"), None);
        assert_eq!(
            sense_line("bell\nA. II. 3a. One.\nB. I. 3a. Other.", "II. 3a"),
            Some(1)
        );
        assert_eq!(sense_line(body, "A. II. 3a"), Some(4));
        assert_eq!(sense_line(body, "II. 3a"), Some(4));
        assert_eq!(sense_line(body, "3a"), None);
        assert_eq!(sense_line(body, "1"), None);
        assert_eq!(
            sense_line("bell\nI. 1. One.\nI. 1. More.\nII. 2. Two.", "1"),
            Some(1)
        );
        assert_eq!(sense_line("bell\nI. 1e. a. Phrase.", "1e. a"), Some(1));
        assert_eq!(sense_line("bell\n1a. One.\n12. Twelve.", "1"), Some(1));
        assert_eq!(sense_line("bell\n12. Twelve.", "1"), None);
        let part = wrap_entry("bell\nA. I. 1a. A small bell with a handle.", 24);
        assert_eq!(part.lines[3], "          with a handle.");
        let nested = wrap_entry("bell\nB. II. 1e. Phrases\nB. II. 1e. a. First", 30);
        assert_eq!(nested.lines[3], "           a. First");
        let wrapped = wrap_entry("bell\nI. 1e. Phrases\nI. 1e. a. First", 24);
        assert_eq!(wrapped.lines[wrapped.sources[2]], "       a. First");
    }

    #[test]
    fn entry_spacing_groups_the_heading_and_keeps_senses_together() {
        let body = "bell\nIPA /bɛl/\n1a. A small bell with a handle.\n1b. A sound.\n2. A shape.\nEtymology: Example.";
        assert_eq!(
            entry_lines(body, 22),
            [
                "bell — IPA /bɛl/",
                "",
                "1a. A small bell with",
                "    a handle.",
                "1b. A sound.",
                "",
                "2. A shape.",
                "",
                "Etymology: Example."
            ]
        );
        assert_eq!(
            entry_lines("bell\n1. A sound.", 24),
            ["bell", "", "1. A sound."]
        );
        assert_eq!(
            entry_lines("moonbell\nIPA /a/\nIPA /i/\nA sound.", 12),
            ["moonbell", "IPA /a/", "IPA /i/", "", "A sound."]
        );
    }

    #[test]
    fn navigation_and_resize_preserve_the_selected_result() {
        let mut app = App::default();
        for c in "moon*".chars() {
            press(&mut app, Char(c));
        }
        assert_eq!(press(&mut app, Enter), Action::Search);
        app.hits = vec![hit(1), hit(2)];
        app.finish(Ok(()));
        press(&mut app, Down);
        app.set_body("A long synthetic entry. ".repeat(120));
        let wide = draw(&mut app, 100);
        assert!(wide.contains("moonbell 2") && wide.contains("synthetic"));
        press(&mut app, Enter);
        press(&mut app, PageDown);
        let narrow = draw(&mut app, 42);
        assert!(!narrow.contains("moonbell 2") && narrow.contains("synthetic"));
        assert!(app.scroll > 0);
        let position = app.scroll;
        press(&mut app, Esc);
        assert!(draw(&mut app, 42).contains("moonbell 2"));
        press(&mut app, Enter);
        draw(&mut app, 42);
        assert_eq!((app.selected, app.scroll), (1, position));
        assert_eq!(app.input, "moon*");
        assert!(draw(&mut app, 20).contains("Enlarge"));
    }
    #[test]
    fn edits_graphemes_and_recovers_from_misses() {
        let mut app = App::default();
        for c in "ace\u{301}".chars() {
            press(&mut app, Char(c));
        }
        press(&mut app, Backspace);
        assert_eq!(app.input, "ac");
        press(&mut app, Enter);
        app.finish(Ok(()));
        assert!(draw(&mut app, 90).contains("No matches"));
        press(&mut app, Char('e'));
        press(&mut app, Enter);
        app.hits.push(hit(1));
        app.finish(Ok(()));
        assert!(app.focus == Focus::Entry);
        assert_eq!(app.input, "ace");
        assert_eq!(press(&mut app, Char('q')), Action::Quit);
    }

    #[test]
    fn controls_preserve_the_selected_row_and_allow_literal_input() {
        let mut app = App::default();
        for c in "feoQ".chars() {
            press(&mut app, Char(c));
        }
        assert_eq!(app.input, "feoQ");
        press(&mut app, Enter);
        app.append(vec![hit(3), hit(1)]);
        app.finish(Ok(()));
        press(&mut app, Enter);
        for c in "feQ".chars() {
            press(&mut app, Char(c));
        }
        assert!(app.sections.forms && app.sections.etymology && app.sections.quotations);
        press(&mut app, Char('f'));
        assert!(!app.sections.forms && app.sections.etymology && app.sections.quotations);
        app.set_body("A long entry. ".repeat(120));
        draw(&mut app, 90);
        press(&mut app, PageDown);
        assert_eq!(press(&mut app, Char('o')), Action::Search);
        assert!(app.original);
        app.append(vec![hit(1)]);
        app.append(vec![hit(3)]);
        app.finish(Ok(()));
        assert_eq!(app.selected, 1);
        assert!(app.scroll > 0);
        assert!(app.focus == Focus::Entry);
        assert!(draw(&mut app, 90).contains("+Q Quotations"));
        press(&mut app, Char('/'));
        press(&mut app, Char('a'));
        press(&mut app, Enter);
        assert!(app.original && app.sections.quotations);
        assert_eq!(app.query, "a");
    }
}
