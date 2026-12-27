//! Convert one checked source and its diagnostics into source lines. All
//! coordinates in the display are one-based Unicode scalar positions.
use super::{Cursor, Document, Palette, printable};
use crate::lsp::{diagnostics, positions::LineIndex};
use crate::repl_core::highlight::{BracketEmphasis, bracket_emphasis_at_tokens};
use crate::{
    path_display::report_path,
    tokens::{self, ClassifiedToken},
};
use lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};
use std::io::{self, Write};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

pub(super) struct Note {
    pub at: Cursor,
    pub(super) end: Cursor,
    pub message: String,
    pub severity: DiagnosticSeverity,
}

pub(super) struct Page {
    pub name: String,
    index: LineIndex,
    lines: Vec<Range<usize>>,
    colors: Vec<ClassifiedToken>,
    pub notes: Vec<Note>,
    pub other: Vec<String>,
}

impl Page {
    pub fn new(name: String, text: &str) -> Self {
        let mut start = 0;
        let mut lines = Vec::new();
        for row in text.split('\n') {
            let end = start + row.trim_end_matches('\r').len();
            lines.push(start..end);
            start += row.len() + 1;
        }
        let colors = tokens::display_prefix(text);
        Self {
            name: printable(&name),
            index: LineIndex::new(text),
            lines,
            colors,
            notes: vec![],
            other: vec![],
        }
    }
    pub fn saved(doc: &Document, name: String) -> Self {
        let mut page = Self::new(name, doc.text());
        if let Some(failure) = &doc.failure {
            for err in &failure.errors {
                if err.file_path == doc.path {
                    page.note(diagnostics::locate_to_diagnostic(
                        err,
                        &page.index,
                        &doc.uri,
                    ));
                } else {
                    let src = failure
                        .sources
                        .get(&err.file_path)
                        .map_or("", String::as_str);
                    let index = LineIndex::new(src);
                    let diag = diagnostics::locate_to_diagnostic(err, &index, &doc.uri);
                    let location = Cursor::at(&index, diag.range.start)
                        .map_or(String::new(), |(pt, _)| {
                            format!(":{}:{}", pt.line, pt.column)
                        });
                    let path = report_path(
                        err.file_path
                            .strip_prefix(&doc.root)
                            .unwrap_or(&err.file_path),
                    );
                    page.other
                        .push(format!("{path}{location}  {}", message(&diag)));
                }
            }
        }
        if let Some(analysis) = doc.analysis() {
            page.warnings(analysis, &doc.path);
        }
        page
    }

    pub fn warnings(&mut self, analysis: &crate::cmd::check::LspAnalysis, path: &std::path::Path) {
        for warning in &analysis.warnings {
            if warning.file_path == path {
                self.note(diagnostics::warning_to_diagnostic(warning, &self.index));
            }
        }
    }

    fn note(&mut self, diag: Diagnostic) {
        if let (Some((at, _)), Some((end, _))) = (
            Cursor::at(&self.index, diag.range.start),
            Cursor::at(&self.index, diag.range.end),
        ) {
            let after = self
                .notes
                .partition_point(|n| (n.at.line, n.at.column) <= (at.line, at.column));
            self.notes.insert(
                after,
                Note {
                    at,
                    end,
                    message: message(&diag),
                    severity: diag.severity.unwrap_or(DiagnosticSeverity::ERROR),
                },
            );
        }
    }

    pub fn count(&self) -> usize {
        self.lines.len()
    }
    pub fn line(&self, line: usize) -> &str {
        &self.index.source()[self.lines[line - 1].clone()]
    }
    pub fn last_column(&self, line: usize) -> usize {
        self.line(line).chars().count() + 1
    }
    pub fn width(&self) -> usize {
        self.count().to_string().len()
    }
    pub fn x(&self, at: Cursor) -> usize {
        self.line(at.line)
            .chars()
            .take(at.column - 1)
            .fold(0, |x, ch| x + cells(ch, x))
    }

    pub fn row(&self, line: usize, palette: Palette, skip: usize, width: usize) -> String {
        self.source_row(line, palette, skip, width, "", &BracketEmphasis::default())
    }

    pub fn pair(&self, at: Cursor, palette: Palette) -> BracketEmphasis {
        if palette == Palette::Plain {
            return BracketEmphasis::default();
        }
        let Some((byte, _)) = self.line(at.line).char_indices().nth(at.column - 1) else {
            return BracketEmphasis::default();
        };
        bracket_emphasis_at_tokens(
            self.index.source(),
            self.lines[at.line - 1].start + byte,
            &self.colors,
        )
    }

    pub fn source_row(
        &self,
        line: usize,
        palette: Palette,
        skip: usize,
        width: usize,
        search: &str,
        pair: &BracketEmphasis,
    ) -> String {
        let mut out = String::new();
        let start = self.lines[line - 1].start;
        let mut hits = self.line(line).match_indices(search).peekable();
        let mut highlighted_until = 0;
        let mut token = self
            .colors
            .partition_point(|t| t.span.end as usize <= start);
        let mut previous = (None, None, false);
        let mut x = 0;
        let first = self.notes.partition_point(|n| n.at.line < line);
        let mut notes = self.notes[first..]
            .iter()
            .take_while(|n| n.at.line == line)
            .peekable();
        let mut error_until = 0;
        let mut warning_until = 0;
        for (column, (byte, ch)) in self.line(line).char_indices().enumerate() {
            while let Some(note) = notes.next_if(|n| n.at.column == column + 1) {
                let until = if note.severity == DiagnosticSeverity::WARNING {
                    &mut warning_until
                } else {
                    &mut error_until
                };
                *until = (*until).max(if note.end.line == line {
                    note.end.column.max(column + 2)
                } else {
                    usize::MAX
                });
            }
            if !search.is_empty() && hits.next_if(|(at, _)| *at == byte).is_some() {
                highlighted_until = byte + search.len();
            }
            let ch = visible(ch);
            let size = cells(ch, x);
            let left = x;
            x += size;
            if x <= skip {
                continue;
            }
            if x > skip.saturating_add(width) {
                break;
            }
            while self
                .colors
                .get(token)
                .is_some_and(|t| t.span.end as usize <= start + byte)
            {
                token += 1;
            }
            let style = pair.style_at(start + byte).or_else(|| {
                let t = self
                    .colors
                    .get(token)
                    .filter(|t| t.span.start as usize <= start + byte)?;
                let spelling = self
                    .index
                    .source()
                    .get(t.span.start as usize..t.span.end as usize)?;
                palette.style_for_token(t.kind, spelling)
            });
            let marked = if palette == Palette::Plain {
                None
            } else if column + 1 < error_until {
                Some(tokens::style::error_underline().sgr)
            } else if column + 1 < warning_until {
                Some(tokens::style::WARNING_UNDERLINE)
            } else {
                None
            };
            let found = palette != Palette::Plain && byte < highlighted_until;
            let style = if found { None } else { style };
            if (style, marked, found) != previous {
                if previous != (None, None, false) {
                    out.push_str("\x1b[0m");
                }
                if let Some(style) = style {
                    out.push_str(style);
                }
                if let Some(underline) = marked {
                    out.push_str(underline);
                }
                if found {
                    out.push_str("\x1b[7m");
                }
                previous = (style, marked, found);
            }
            if left < skip || ch == '\t' {
                out.extend(std::iter::repeat_n(' ', size.min(x - skip)));
            } else {
                out.push(ch);
            }
        }
        if previous != (None, None, false) {
            out.push_str("\x1b[0m");
        }
        out
    }

    pub fn underline(&self, n: &Note) -> (usize, usize) {
        let start = self.x(n.at);
        let end = if n.end.line == n.at.line {
            self.x(n.end)
        } else {
            self.x(Cursor {
                line: n.at.line,
                column: self.last_column(n.at.line),
            })
        };
        (start, end.saturating_sub(start).max(1))
    }

    pub fn print(&self, out: &mut impl Write, palette: Palette) -> io::Result<()> {
        let width = self.width();
        let mut notes = self.notes.iter().peekable();
        for line in 1..=self.count() {
            if line > 1
                && line == self.count()
                && self.line(line).is_empty()
                && notes.peek().is_none()
            {
                break;
            }
            writeln!(
                out,
                "{line:>width$} │ {}",
                self.row(line, palette, 0, usize::MAX)
            )?;
            while let Some(n) = notes.next_if(|n| n.at.line == line) {
                let (start, length) = self.underline(n);
                writeln!(
                    out,
                    "{:width$} │ {}{} {}",
                    "",
                    " ".repeat(start),
                    "^".repeat(length),
                    n.message
                )?;
            }
        }
        for message in &self.other {
            writeln!(out, "{message}")?;
        }
        Ok(())
    }
}

fn message(diagnostic: &Diagnostic) -> String {
    let kind = if diagnostic.severity == Some(DiagnosticSeverity::WARNING) {
        "warning"
    } else {
        "error"
    };
    let code = diagnostic.code.as_ref().map(|code| match code {
        NumberOrString::String(name) => name.clone(),
        NumberOrString::Number(n) => n.to_string(),
    });
    crate::diagnostic::summary(
        kind,
        code.as_deref(),
        &printable(&diagnostic.message).replace('\n', " "),
        crate::diagnostic::ColorMode::Never,
    )
}

fn visible(ch: char) -> char {
    if ch.is_control() && ch != '\t' {
        '�'
    } else {
        ch
    }
}
pub(super) fn cells(ch: char, x: usize) -> usize {
    if ch == '\t' {
        4 - x % 4
    } else {
        visible(ch).width().unwrap_or(1)
    }
}

pub(super) fn fit(text: &str, width: usize) -> String {
    take_row(text, width).0
}

/// Return the remaining input by its original byte offset. Rendering a tab
/// or a control character can change both the byte count and the cell count.
pub(super) fn take_row(text: &str, width: usize) -> (String, &str) {
    let mut out = String::new();
    let mut x = 0;
    for (byte, ch) in text.char_indices() {
        let ch = visible(ch);
        let n = cells(ch, x);
        if x + n > width {
            return (out, &text[byte..]);
        }
        if ch == '\t' {
            out.extend(std::iter::repeat_n(' ', n));
        } else {
            out.push(ch);
        }
        x += n;
    }
    (out, "")
}
