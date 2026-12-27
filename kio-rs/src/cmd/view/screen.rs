//! Keep navigation in source coordinates. Convert to screen cells only
//! when painting, after accounting for tabs and wide characters.
use super::{Cursor, Page, Palette, Source, page::fit};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    terminal::{
        self, BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate,
        EnterAlternateScreen, LeaveAlternateScreen,
    },
};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

pub(super) fn run(source: &mut impl Source, at: Cursor) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    let _restore = Screen;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, Hide)?;
    let mut state = Navigation::new(at);
    let palette = Palette::detect();
    let mut redraw = true;
    let mut details = None;
    let mut described = None;
    let mut next_check = Instant::now() + Duration::from_secs(1);
    loop {
        if redraw {
            if state.details && described != Some(state.at) {
                details = source.details(state.at);
                described = Some(state.at);
            }
            let (w, h) = terminal::size()?;
            if let Err(err) = state.draw(
                &mut out,
                source.page(),
                if state.details {
                    details.as_deref()
                } else {
                    None
                },
                w.into(),
                h.into(),
                palette,
            ) {
                let _ = execute!(out, EndSynchronizedUpdate);
                return Err(err);
            }
            redraw = false;
        }
        if event::poll(next_check.saturating_duration_since(Instant::now()))? {
            match event::read()? {
                Event::Resize(_, _) => {
                    state.screen.clear();
                    redraw = true;
                }
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if !state.key(source.page(), key) {
                        break;
                    }
                    redraw = true;
                }
                _ => {}
            }
        }
        if Instant::now() >= next_check {
            let prior = source.page().line(state.at.line).to_owned();
            if source.refresh()? {
                described = None;
                state.relocate(source.page(), &prior);
                redraw = true;
            }
            next_check = Instant::now() + Duration::from_secs(1);
        }
    }
    Ok(())
}

struct Navigation {
    at: Cursor,
    height: usize,
    top: usize,
    details: bool,
    search: Option<String>,
    previous: String,
    notice: String,
    screen: Vec<String>,
    columns: usize,
}
impl Navigation {
    fn new(at: Cursor) -> Self {
        Self {
            at,
            height: 1,
            top: 0,
            details: true,
            search: None,
            previous: String::new(),
            notice: String::new(),
            screen: Vec::new(),
            columns: 0,
        }
    }
    fn relocate(&mut self, page: &Page, line: &str) {
        if !line.trim().is_empty()
            && let Some(nearest) = (1..=page.count())
                .filter(|&n| page.line(n) == line)
                .min_by_key(|n| n.abs_diff(self.at.line))
        {
            self.at.line = nearest;
        }
        self.clamp(page);
        self.notice = "Reloaded saved files".into();
    }
    fn clamp(&mut self, page: &Page) {
        self.at.line = self.at.line.clamp(1, page.count());
        self.at.column = self.at.column.clamp(1, page.last_column(self.at.line));
    }
    fn key(&mut self, page: &Page, key: KeyEvent) -> bool {
        use KeyCode::*;
        self.notice.clear();
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, Char('c' | 'd')) {
            return false;
        }
        if let Some(search) = &mut self.search {
            match key.code {
                Esc => self.search = None,
                Backspace => {
                    search.pop();
                }
                Enter => {
                    if !search.is_empty() {
                        self.previous = std::mem::take(search);
                    }
                    self.search = None;
                    self.find(page, true);
                }
                Char(c) if !c.is_control() => search.push(c),
                _ => {}
            }
            return true;
        }
        match key.code {
            Esc | Char('q') => return false,
            Up | Char('k') => self.at.line -= 1,
            Down | Char('j') => self.at.line += 1,
            Left | Char('h') => self.at.column -= 1,
            Right | Char('l') => self.at.column += 1,
            Char('g') => self.at.line = 1,
            Char('G') => self.at.line = page.count(),
            Home | Char('0') => self.at.column = 1,
            End | Char('$') => self.at.column = page.last_column(self.at.line),
            PageDown | Char(' ') => self.at.line += self.height,
            PageUp | Char('b') => self.at.line = self.at.line.saturating_sub(self.height),
            Tab => self.details = !self.details,
            Char('/') => self.search = Some(String::new()),
            Char('n' | 'N') => self.find(page, key.code == Char('n')),
            Char(']' | '[') => {
                if page.notes.is_empty() {
                    self.notice = "No diagnostics in this file".into();
                } else {
                    let split = (self.at.line, self.at.column);
                    let len = page.notes.len();
                    let i = if key.code == Char(']') {
                        page.notes
                            .partition_point(|n| (n.at.line, n.at.column) <= split)
                            % len
                    } else {
                        (page
                            .notes
                            .partition_point(|n| (n.at.line, n.at.column) < split)
                            + len
                            - 1)
                            % len
                    };
                    self.at = page.notes[i].at;
                }
            }
            _ => {}
        }
        self.clamp(page);
        true
    }
    fn find(&mut self, page: &Page, forward: bool) {
        if self.previous.is_empty() {
            self.notice = "Use / to enter a search".into();
            return;
        }
        let mut wrapped = None;
        for step in 0..page.count() {
            let delta = if forward { step } else { page.count() - step };
            let line = (self.at.line - 1 + delta) % page.count() + 1;
            let text = page.line(line);
            let mut hits = text.match_indices(&self.previous).map(|(byte, _)| Cursor {
                line,
                column: text[..byte].chars().count() + 1,
            });
            if forward {
                for hit in hits {
                    if step != 0 || hit.column > self.at.column {
                        self.at = hit;
                        return;
                    }
                    wrapped.get_or_insert(hit);
                }
            } else {
                let mut last = None;
                for hit in &mut hits {
                    if step != 0 || hit.column < self.at.column {
                        last = Some(hit);
                    } else {
                        wrapped = Some(hit);
                    }
                }
                if let Some(hit) = last {
                    self.at = hit;
                    return;
                }
            }
        }
        if let Some(hit) = wrapped {
            self.at = hit;
        } else {
            self.notice = format!("No match for {}", self.previous);
        }
    }

    // Queue a single synchronized frame. On terminals without synchronized
    // updates the changed rows still overwrite the old text before erasing
    // any trailing cells. Never blank the source to update a search prompt.
    fn paint(
        &mut self,
        out: &mut impl Write,
        rows: Vec<String>,
        cursor: Option<MoveTo>,
    ) -> io::Result<()> {
        let mut frame = io::BufWriter::new(out);
        queue!(frame, BeginSynchronizedUpdate, Hide)?;
        for (i, row) in rows.iter().enumerate() {
            if self.screen.get(i) != Some(row) {
                queue!(frame, MoveTo(0, i as u16))?;
                frame.write_all(row.as_bytes())?;
                queue!(frame, Clear(ClearType::UntilNewLine))?;
            }
        }
        if let Some(at) = cursor {
            queue!(frame, at, Show)?;
        }
        queue!(frame, EndSynchronizedUpdate)?;
        frame.flush()?;
        self.screen = rows;
        Ok(())
    }

    fn draw(
        &mut self,
        out: &mut impl Write,
        page: &Page,
        description: Option<&str>,
        width: usize,
        height: usize,
        palette: Palette,
    ) -> io::Result<()> {
        if self.columns != width || self.screen.len() != height {
            self.screen.clear();
            self.columns = width;
        }
        let width = width.saturating_sub(1);
        let line_width = page.width();
        let gutter = line_width + 4;
        let body = width.saturating_sub(gutter);
        let mut rows = vec![String::new(); height];
        if height < 4 || body < 2 {
            self.search = None;
            if let Some(row) = rows.first_mut() {
                *row = fit("Enlarge terminal or q to quit", width);
            }
            return self.paint(out, rows, None);
        }
        let pos = self.at;
        let name = format!(
            "{}  {}:{}   {} {}",
            page.name,
            pos.line,
            pos.column,
            page.notes.len() + page.other.len(),
            if page.notes.len() + page.other.len() == 1 {
                "diagnostic"
            } else {
                "diagnostics"
            }
        );
        rows[0] = accent(palette, BOLD, &fit(&name, width));
        let mut here = page
            .notes
            .iter()
            .filter(|n| n.at.line == pos.line)
            .collect::<Vec<_>>();
        here.sort_by_key(|note| note.at.column.abs_diff(pos.column));
        let messages = here
            .iter()
            .map(|note| format!("{}:{}  {}", note.at.line, note.at.column, note.message))
            .collect::<Vec<_>>();
        let room = ((height - 2) / 2).min(8);
        let lines = detail_rows(
            messages.iter().chain(&page.other),
            description,
            width - 2,
            room,
            palette,
        );
        self.height = height - 2 - lines.len();
        if self.top == 0 || pos.line < self.top || pos.line >= self.top + self.height {
            self.top = pos.line.saturating_sub(self.height / 2).max(1);
        }
        self.top = self.top.min(page.count().saturating_sub(self.height) + 1);
        let x = page.x(pos);
        let hit = page.line(pos.line).chars().skip(pos.column - 1);
        let length = if !self.previous.is_empty()
            && hit
                .clone()
                .take(self.previous.chars().count())
                .eq(self.previous.chars())
        {
            self.previous.chars().count()
        } else {
            1
        };
        let end = hit
            .take(length)
            .fold(x, |n, ch| n + super::page::cells(ch, n))
            .max(x + 1);
        let skip = if end > body {
            x.saturating_sub(body / 2)
                .max(end.saturating_sub(body).min(x))
        } else {
            0
        };
        let pair = page.pair(pos, palette);
        for (i, n) in (self.top..=page.count()).take(self.height).enumerate() {
            let mark = if n == pos.line {
                ">"
            } else if page.notes.iter().any(|note| note.at.line == n) {
                "!"
            } else {
                " "
            };
            let gutter = format!("{mark}{n:>line_width$} │ ");
            let gutter = match mark {
                ">" => accent(palette, EMPHASIS, &gutter),
                "!" => accent(palette, WARNING, &gutter),
                _ => gutter,
            };
            rows[i + 1] = gutter + &page.source_row(n, palette, skip, body, &self.previous, &pair);
        }
        for (i, info) in lines.into_iter().enumerate() {
            rows[self.height + 1 + i] = accent(palette, EMPHASIS, "│ ") + &info;
        }
        let footer = if let Some(text) = &self.search {
            let mut occupied = 1;
            let mut from = text.len();
            for (i, ch) in text.char_indices().rev() {
                occupied += super::page::cells(ch, 0);
                if occupied > width {
                    break;
                }
                from = i;
            }
            format!("/{}", &text[from..])
        } else if !self.notice.is_empty() {
            self.notice.clone()
        } else {
            let mut hints = String::from("q quit");
            for hint in [
                "   / search",
                "   n N matches",
                "   [ ] diagnostics",
                "   Tab details",
                "   Space b page",
            ] {
                if hints.len() + hint.len() > width {
                    break;
                }
                hints.push_str(hint);
            }
            hints
        };
        rows[height - 1] = accent(palette, BOLD, &fit(&footer, width));
        let at = if self.search.is_some() {
            let col = footer
                .chars()
                .fold(0, |x, ch| x + super::page::cells(ch, x));
            MoveTo(col as u16, (height - 1) as u16)
        } else {
            MoveTo((gutter + x - skip) as u16, (pos.line - self.top + 1) as u16)
        };
        self.paint(out, rows, Some(at))
    }
}

const BOLD: &str = "\x1b[1m";
const EMPHASIS: &str = "\x1b[36m";
const WARNING: &str = "\x1b[31m";

fn accent(palette: Palette, style: &str, text: &str) -> String {
    if palette == Palette::Plain {
        text.to_owned()
    } else {
        format!("{style}{text}\x1b[0m")
    }
}

type Styles = Vec<(std::ops::Range<usize>, &'static str)>;

fn code_styles(styles: &mut Styles, start: usize, source: &str, palette: Palette) {
    use crate::tokens::{dump_item_signature, dump_type_fragment};
    let typed = source
        .split_once(": ")
        .and_then(|(_, ty)| dump_type_fragment(ty).ok().map(|tokens| (ty, tokens)));
    let (code, tokens) = typed.unwrap_or_else(|| {
        (
            source,
            dump_type_fragment(source)
                .or_else(|_| dump_item_signature(source))
                .unwrap_or_default(),
        )
    });
    let written = start + source.len() - code.len();
    if written != start {
        styles.push((start..written, BOLD));
    }
    let before = styles.len();
    for token in tokens {
        let Some(spelling) = code.get(token.span.start as usize..token.span.end as usize) else {
            continue;
        };
        if let Some(style) = palette.style_for_token(token.kind, spelling) {
            styles.push((
                written + token.span.start as usize..written + token.span.end as usize,
                style,
            ));
        }
    }
    if styles.len() == before {
        styles.push((written..start + source.len(), EMPHASIS));
    }
}

fn detail_rows<'a>(
    messages: impl Iterator<Item = &'a String>,
    description: Option<&str>,
    width: usize,
    room: usize,
    palette: Palette,
) -> Vec<String> {
    let mut rows = messages
        .flat_map(|msg| wrap(msg, width))
        .take(room)
        .map(|line| accent(palette, WARNING, &line))
        .collect::<Vec<_>>();
    let Some(text) = description else { return rows };
    let mut fence = false;
    for (index, paragraph) in text.split("\n\n").enumerate() {
        if rows.len() >= room {
            break;
        }
        let text = super::printable(paragraph);
        let signature = index == 0 || text.starts_with("At this use: ");
        let mut styles = Vec::new();
        if signature && palette != Palette::Plain {
            let source = text.strip_prefix("At this use: ").unwrap_or(&text);
            let start = text.len() - source.len();
            styles.push((0..start, EMPHASIS));
            code_styles(&mut styles, start, source, palette);
        }
        let mut offset = 0;
        for line in text.split('\n') {
            if rows.len() == room {
                return rows;
            }
            if !line.trim().is_empty() {
                if line.trim_start().starts_with("```") {
                    fence = !fence;
                } else if !signature && palette != Palette::Plain {
                    if fence {
                        code_styles(&mut styles, offset, line, palette);
                    } else {
                        let mut marks = line.match_indices('`');
                        while let (Some((start, _)), Some((end, _))) = (marks.next(), marks.next())
                        {
                            code_styles(
                                &mut styles,
                                offset + start + 1,
                                &line[start + 1..end],
                                palette,
                            );
                        }
                    }
                }
                push_wrapped(&mut rows, line, offset, width, room, &styles);
            }
            offset += line.len() + 1;
        }
    }
    rows
}

// Classify the complete signature before wrapping. Close every style on
// each row, even when a wide type or a long name spans several rows.
fn push_wrapped(
    rows: &mut Vec<String>,
    mut line: &str,
    mut offset: usize,
    width: usize,
    room: usize,
    styles: &[(std::ops::Range<usize>, &'static str)],
) {
    while !line.is_empty() && rows.len() < room {
        // Wrapping can rewind past multiple tokens to the previous space.
        let mut i = styles.partition_point(|(r, _)| r.end <= offset);
        let mut row = String::new();
        let mut active = None;
        let mut x = 0;
        let mut count = 0;
        let mut word_break = None;
        for (byte, ch) in line.char_indices() {
            let cells = super::page::cells(ch, x);
            if ch == ' ' && x > 0 {
                word_break = Some((byte + 1, row.len(), active));
            }
            if x + cells > width {
                if let Some((next, end, style)) = word_break {
                    count = next;
                    row.truncate(end);
                    active = style;
                }
                break;
            }
            let pos = offset + byte;
            while styles.get(i).is_some_and(|(r, _)| r.end <= pos) {
                i += 1;
            }
            let style = styles
                .get(i)
                .filter(|(r, _)| r.contains(&pos))
                .map(|(_, s)| *s);
            if active != style {
                if active.is_some() {
                    row.push_str("\x1b[0m");
                }
                if let Some(s) = style {
                    row.push_str(s);
                }
                active = style;
            }
            if ch == '\t' {
                row.extend(std::iter::repeat_n(' ', cells));
            } else {
                row.push(ch);
            }
            count += ch.len_utf8();
            x += cells;
        }
        if count == 0 {
            break;
        }
        if active.is_some() {
            row.push_str("\x1b[0m");
        }
        rows.push(row);
        line = &line[count..];
        offset += count;
    }
}

fn wrap(mut rest: &str, width: usize) -> impl Iterator<Item = String> + '_ {
    std::iter::from_fn(move || {
        let (line, next) = super::page::take_row(rest, width);
        rest = next;
        (!line.is_empty()).then_some(line)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(state: &mut Navigation, page: &Page, code: KeyCode) -> bool {
        state.key(page, KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn follow_the_selected_line_and_wrap_search_both_ways() {
        let page = Page::new("memory".into(), "alpha α\nbeta\nalpha\n");
        let mut nav = Navigation::new(Cursor { line: 1, column: 1 });
        for ch in "/alpha".chars() {
            assert!(press(&mut nav, &page, KeyCode::Char(ch)));
        }
        press(&mut nav, &page, KeyCode::Enter);
        assert_eq!(nav.at.line, 3);
        press(&mut nav, &page, KeyCode::Char('n'));
        assert_eq!(nav.at.line, 1);
        press(&mut nav, &page, KeyCode::Char('N'));
        assert_eq!(nav.at.line, 3);
        let changed = Page::new("memory".into(), "new\nalpha α\nbeta\nalpha\n");
        nav.relocate(&changed, "alpha");
        assert_eq!(nav.at.line, 4);
        press(&mut nav, &changed, KeyCode::Tab);
        assert!(!nav.details);
        press(&mut nav, &changed, KeyCode::Char('/'));
        assert!(press(&mut nav, &changed, KeyCode::Esc));
        assert!(!press(&mut nav, &changed, KeyCode::Char('q')));
    }

    #[test]
    fn earlier_rows_keep_their_colors_after_a_lexical_error() {
        let page = Page::new("file".into(), "fn ok() { () }\nfn bad() { \"oops");
        assert!(page.row(1, Palette::ansi(), 0, 25).contains("\x1b[35mfn"));
        assert_eq!(page.row(2, Palette::plain(), 0, 25), "fn bad() { \"oops");
    }

    #[test]
    fn emphasize_only_the_active_pair_across_rows() {
        let page = Page::new("file".into(), "f(\n [x]\n)");
        let mut state = Navigation::new(Cursor { line: 1, column: 2 });
        let mut frame = Vec::new();
        state
            .draw(&mut frame, &page, None, 72, 14, Palette::ansi())
            .unwrap();
        let text = std::str::from_utf8(&frame).unwrap();
        for ch in ['(', ')'] {
            assert!(text.contains(&format!("\x1b[1;7m{ch}")), "{text:?}");
        }
        assert!(!text.contains("\x1b[1;7m["));
    }

    #[test]
    fn typing_a_search_repaints_only_the_footer() {
        let page = Page::new("file".into(), "fn sample(x: .) { x }\n");
        let mut state = Navigation::new(Cursor { line: 1, column: 4 });
        let mut frame = Vec::new();
        for ch in ['/', 's'] {
            state
                .draw(&mut frame, &page, None, 72, 14, Palette::ansi())
                .unwrap();
            frame.clear();
            press(&mut state, &page, KeyCode::Char(ch));
            state
                .draw(&mut frame, &page, None, 72, 14, Palette::ansi())
                .unwrap();
            let text = std::str::from_utf8(&frame).unwrap();
            assert!(
                !text.contains("\x1b[2J") && !text.contains("sample"),
                "{text:?}"
            );
            assert!(
                text.contains(if ch == '/' { "/" } else { "/s" }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn wrapping_at_a_space_rewinds_the_styles_too() {
        let code = "fn longname(x: Foo)";
        let mut styles = Vec::new();
        code_styles(&mut styles, 0, code, Palette::ansi());
        let mut rows = vec![];
        push_wrapped(&mut rows, code, 0, 13, 4, &styles);
        assert!(rows[1].contains("\x1b[34mlongname"), "{rows:?}");
    }

    #[test]
    fn details_keep_syntax_across_wraps_and_never_replay_controls() {
        let page = Page::new("file".into(), "sample");
        let description = "fn sample(value: First) -> Second\n\nUse `sample(value)`.\u{1b}[2J";
        for palette in [Palette::plain(), Palette::ansi(), Palette::truecolor()] {
            let mut state = Navigation::new(Cursor { line: 1, column: 1 });
            let mut out = vec![];
            state
                .draw(&mut out, &page, Some(description), 30, 16, palette)
                .unwrap();
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("�[2J"));
            if palette == Palette::plain() {
                assert!(text.contains("fn sample(value: First) ->") && text.contains("Second"));
            } else {
                let name = palette
                    .style_for_kind(crate::tokens::TokenKind::EntityNameFunction)
                    .unwrap();
                assert!(text.contains(&format!("{name}sample")), "{text:?}");
                let ty = palette
                    .style_for_kind(crate::tokens::TokenKind::EntityNameType)
                    .unwrap();
                assert!(text.contains(&format!("{ty}Second")), "{text:?}");
            }
        }
    }

    #[test]
    fn dismissing_details_removes_stale_rows_and_resizing_restores_the_page() {
        let page = Page::new("file".into(), "sample");
        let mut state = Navigation::new(Cursor { line: 1, column: 1 });
        let mut out = vec![];
        state
            .draw(&mut out, &page, Some("fn test()"), 40, 10, Palette::plain())
            .unwrap();
        assert!(state.screen[8].contains("test"));
        out.clear();
        state
            .draw(&mut out, &page, None, 40, 10, Palette::plain())
            .unwrap();
        assert!(state.screen[8].is_empty());
        assert!(
            std::str::from_utf8(&out)
                .unwrap()
                .contains("\x1b[9;1H\x1b[K")
        );
        out.clear();
        state
            .draw(&mut out, &page, None, 43, 10, Palette::plain())
            .unwrap();
        assert!(std::str::from_utf8(&out).unwrap().contains("sample"));
    }

    #[test]
    fn search_keeps_both_matches_visible_across_tokens_and_clipping() {
        let page = Page::new("file".into(), "one(鍵) + one(鍵)");
        let colored = page.source_row(1, Palette::ansi(), 1, 30, "one(鍵", &Default::default());
        assert!(colored.contains("\x1b[7mne(鍵\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[7mone(鍵\x1b[0m"), "{colored:?}");
        assert_eq!(
            page.source_row(1, Palette::plain(), 1, 30, "one(鍵", &Default::default()),
            "ne(鍵) + one(鍵)"
        );
    }

    #[test]
    fn search_keeps_the_hit_and_end_of_the_prompt_in_view() {
        let page = Page::new("file".into(), "aaaaa鍵");
        let mut nav = Navigation::new(Cursor { line: 1, column: 1 });
        for ch in "/鍵".chars() {
            press(&mut nav, &page, KeyCode::Char(ch));
        }
        press(&mut nav, &page, KeyCode::Enter);
        nav.draw(&mut Vec::new(), &page, None, 12, 6, Palette::ansi())
            .unwrap();
        assert!(nav.screen[1].contains("鍵"), "{:?}", nav.screen);
        for ch in "/abcdefghi界02".chars() {
            press(&mut nav, &page, KeyCode::Char(ch));
        }
        nav.draw(&mut Vec::new(), &page, None, 12, 6, Palette::plain())
            .unwrap();
        assert!(nav.screen[5].ends_with("界02"), "{:?}", nav.screen);
    }

    #[test]
    fn inferred_types_and_wrapped_results_use_the_type_palette() {
        let rows = detail_rows(
            std::iter::empty(),
            Some("String\n\nResult: `String -> Second`"),
            13,
            8,
            Palette::ansi(),
        );
        assert!(rows[0].contains("\x1b[36mString"), "{rows:?}");
        assert!(rows.last().unwrap().contains("\x1b[36mSecond"), "{rows:?}");
    }

    #[test]
    fn details_keep_words_together_unless_the_word_exceeds_the_row() {
        let rows = detail_rows(
            std::iter::empty(),
            Some("captures get; block thunk"),
            18,
            5,
            Palette::plain(),
        );
        assert_eq!(rows, ["captures get;", "block thunk"]);
        let rows = detail_rows(
            std::iter::empty(),
            Some("ab 界界界界界"),
            6,
            5,
            Palette::plain(),
        );
        assert_eq!(rows, ["ab", "界界界", "界界"]);
    }

    #[test]
    fn wrapped_details_keep_text_after_an_expanded_tab() {
        assert_eq!(wrap("a\tbc界d", 5).collect::<Vec<_>>(), ["a   b", "c界d"]);
        assert_eq!(wrap("a\u{1b}xyz", 3).collect::<Vec<_>>(), ["a�x", "yz"]);
    }

    #[test]
    fn diagnostics_can_share_a_line_and_the_selected_one_comes_first() {
        let mut page = Page::new("file".into(), "abc def");
        for (column, msg) in [(1, "first problem"), (5, "second problem")] {
            page.notes.push(super::super::page::Note {
                at: Cursor { line: 1, column },
                end: Cursor {
                    line: 1,
                    column: column + 3,
                },
                message: msg.into(),
                severity: lsp_types::DiagnosticSeverity::ERROR,
            });
        }
        assert_eq!(page.row(1, Palette::plain(), 0, 30), "abc def");
        assert!(
            page.row(1, Palette::ansi(), 5, 2)
                .contains("\x1b[4m\x1b[4:3m\x1b[58:5:1mef\x1b[0m")
        );
        let mut nav = Navigation::new(Cursor { line: 1, column: 1 });
        press(&mut nav, &page, KeyCode::Char(']'));
        let mut screen = Vec::new();
        nav.draw(&mut screen, &page, None, 38, 4, Palette::plain())
            .unwrap();
        assert!(
            String::from_utf8(screen)
                .unwrap()
                .contains("1:5  second problem")
        );
        press(&mut nav, &page, KeyCode::Char('['));
        assert_eq!(nav.at.column, 1);
    }

    #[test]
    fn overlapping_diagnostics_keep_the_error_visible_through_search() {
        let mut page = Page::new("file".into(), "abcdefg");
        for (severity, column, end) in [
            (lsp_types::DiagnosticSeverity::WARNING, 1, 7),
            (lsp_types::DiagnosticSeverity::ERROR, 2, 5),
        ] {
            page.notes.push(super::super::page::Note {
                at: Cursor { line: 1, column },
                end: Cursor {
                    line: 1,
                    column: end,
                },
                message: String::new(),
                severity,
            });
        }
        let row = page.source_row(1, Palette::ansi(), 0, 7, "cd", &Default::default());
        assert!(row.contains("\x1b[58:5:3ma\x1b[0m"), "{row:?}");
        assert!(row.contains("\x1b[58:5:1mb\x1b[0m"), "{row:?}");
        assert!(row.contains("\x1b[58:5:1m\x1b[7mcd\x1b[0m"), "{row:?}");
        assert!(row.contains("\x1b[58:5:3mef\x1b[0m"), "{row:?}");
        assert_eq!(
            page.source_row(1, Palette::plain(), 0, 7, "cd", &Default::default()),
            "abcdefg"
        );
    }

    #[test]
    fn narrow_terminals_show_complete_key_hints() {
        let page = Page::new("memory".into(), "sample");
        let mut nav = Navigation::new(Cursor { line: 1, column: 1 });
        for width in [20, 38, 55, 72, 78, 80, 100] {
            let mut out = vec![];
            nav.draw(&mut out, &page, None, width, 6, Palette::plain())
                .unwrap();
            let text = String::from_utf8(out).unwrap();
            let (_, footer) = text.split_once("q quit").unwrap();
            let hints = footer.split('\u{1b}').next().unwrap().trim();
            assert!(
                ["search", "matches", "diagnostics", "details", "page"]
                    .iter()
                    .any(|end| hints.ends_with(*end)),
                "width {width} clips {hints:?}"
            );
        }
    }

    #[test]
    fn cursor_and_clipping_use_display_cells_instead_of_bytes() {
        let page = Page::new("file".into(), "\t👤x\u{1b}[2J\r\n");
        let at = Cursor { line: 1, column: 3 };
        assert_eq!(page.x(at), 6);
        assert_eq!(page.row(1, Palette::plain(), 5, 2), " x");
        assert_eq!(page.row(1, Palette::plain(), 6, 5), "x�[2J");
        let mut nav = Navigation::new(at);
        for (w, h) in [(0, 0), (4, 4), (45, 13), (10, 6)] {
            let mut display = vec![];
            nav.draw(
                &mut display,
                &page,
                Some("description"),
                w,
                h,
                Palette::plain(),
            )
            .unwrap();
            assert_eq!(nav.at, at);
        }
    }
}
