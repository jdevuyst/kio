//! Kio-aware ANSI highlighting for the `kio repl` inspector.
//!
//! Every chunk of Kio the REPL prints — a synthesized type, an item
//! signature, a `kio fmt` source span, a code span inside a rendered
//! Kiodoc snippet — runs through [`highlight`]. The classifier is the
//! same lexer-driven token walk `kio debug tokens` and the LSP
//! semantic-tokens provider use ([`crate::tokens::dump`]): one
//! [`crate::tokens::TokenKind`] per token, mapped here to an
//! ANSI SGR colour.
//!
//! Printed output and editable text share the same token styles. Only the
//! highlighted pair at the cursor is specific to interactive displays.

use crate::tokens::{ClassifiedToken, TokenKind, display_prefix, style};

/// ANSI SGR (Select Graphic Rendition) reset sequence. Closes every
/// open colour / attribute run opened by a [`Palette`] escape; the
/// two-line REPL prompt closes its styled context line with it so the
/// input line inherits no residual colour.
pub const RESET: &str = "\x1b[0m";

/// The dim (faint) SGR attribute — `\x1b[2m`. The two-line prompt's
/// "no module loaded" hint renders in it (de-emphasised guidance, not
/// content), the same faint attribute the classifier gives comments.
/// Closed by [`RESET`] at the call site.
pub const DIM: &str = "\x1b[2m";

/// Highlight both ends using the user's foreground and background.
pub const BRACKET_MATCH: &str = "\x1b[1;7m";
/// Mark an unmatched bracket in bold red.
pub const BRACKET_MISMATCH: &str = "\x1b[1;31m";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Palette {
    /// The browser REPL's fixed dark background.
    TrueColor,
    /// Colors from the user's terminal theme.
    Ansi,
    /// Preserve all text without color or emphasis.
    Plain,
}

impl Palette {
    pub fn truecolor() -> Self {
        Self::TrueColor
    }
    pub fn ansi() -> Self {
        Self::Ansi
    }
    pub fn plain() -> Self {
        Self::Plain
    }

    /// A terminal's RGB capability tells us nothing about its background.
    pub fn detect() -> Self {
        Self::from_mode(crate::diagnostic::ColorMode::for_stdout())
    }

    pub(crate) fn mode(self) -> crate::diagnostic::ColorMode {
        match self {
            Self::Plain => crate::diagnostic::ColorMode::Never,
            _ => crate::diagnostic::ColorMode::Always,
        }
    }

    pub(crate) fn from_mode(mode: crate::diagnostic::ColorMode) -> Self {
        match mode {
            crate::diagnostic::ColorMode::Always => Self::Ansi,
            crate::diagnostic::ColorMode::Never => Self::Plain,
        }
    }

    fn paint(self, kind: TokenKind, text: &str) -> Option<style::Paint> {
        if self == Self::Plain {
            return None;
        }
        style::token(kind, text, self == Self::TrueColor)
    }

    pub(crate) fn style_for_token(self, kind: TokenKind, text: &str) -> Option<&'static str> {
        self.paint(kind, text).map(|style| style.sgr)
    }

    /// For names with a known role. Use the actual spelling for punctuation.
    pub fn style_for_kind(self, kind: TokenKind) -> Option<&'static str> {
        self.style_for_token(kind, "")
    }

    #[cfg(feature = "repl")]
    pub fn style_for_kind_reedline(self, kind: TokenKind) -> Option<nu_ansi_term::Style> {
        self.paint(kind, "").map(|style| style.editor)
    }
}

/// Highlight a chunk of Kio source for terminal display.
///
/// Runs the [`crate::tokens`] classifier over `src` and wraps
/// each classified token in an ANSI colour escape per `palette`.
/// Bytes between tokens (whitespace, uncoloured punctuation) are
/// emitted verbatim. When `palette` is [`Palette::Plain`], or when
/// the lexer rejects `src` outright (so no token stream is
/// available), the input is returned unchanged — highlighting is
/// always a presentational nicety, never load-bearing.
pub fn highlight(src: &str, palette: Palette) -> String {
    render(src, palette, &BracketEmphasis::none())
}

/// Render caller-classified source without discarding its surrounding scope.
pub(crate) fn highlight_classified(
    src: &str,
    palette: Palette,
    tokens: &[ClassifiedToken],
) -> String {
    if palette == Palette::Plain {
        return src.to_owned();
    }
    render_tokens(src, palette, &BracketEmphasis::none(), tokens)
}

/// Highlight a standalone type rendered by the REPL through the type grammar,
/// so rendered type names and binders retain their grammatical roles.
pub fn highlight_type(src: &str, palette: Palette) -> String {
    if palette == Palette::Plain {
        return src.to_owned();
    }
    let Ok(tokens) = crate::tokens::dump_type_fragment(src) else {
        return src.to_owned();
    };
    render_tokens(src, palette, &BracketEmphasis::none(), &tokens)
}

/// Render `text` in the dim (faint) attribute — de-emphasised guidance,
/// not content (a self-advertising footer, a discoverability trailer).
/// Under [`Palette::Plain`] the text is returned bare; under any colour
/// palette it is wrapped in [`DIM`] … [`RESET`], the same faint
/// attribute the two-line prompt's no-module hint uses.
pub fn dim(text: &str, palette: Palette) -> String {
    match palette {
        Palette::Plain => text.to_owned(),
        _ => format!("{DIM}{text}{RESET}"),
    }
}

/// Highlight the live input line at the prompt for terminal display.
///
/// Same token colouring as [`highlight`], plus a **bracket-match
/// overlay**: when the cursor at byte offset `pos` sits on a paired
/// bracket (`(` `)` `[` `]` `{` `}`), that bracket and its match
/// render in [`BRACKET_MATCH`] (bold reverse video). When the bracket under
/// the cursor has no partner — unbalanced input mid-edit — only that
/// bracket renders, in [`BRACKET_MISMATCH`] (bold red), surfacing the
/// imbalance. Underline invalid names as soon as the parser can rule
/// out every spelling allowed at that position.
///
/// Plain output preserves the input. The styled version still highlights
/// the valid prefix of an unfinished line.
pub fn highlight_input(src: &str, pos: usize, palette: Palette) -> String {
    render_input(src, pos, palette, None, None)
}

/// Highlight browser or terminal input in the current session's lexical scope.
pub fn highlight_input_in_session(
    src: &str,
    pos: usize,
    palette: Palette,
    names: &super::completion::NameSet,
) -> String {
    render_input(
        src,
        pos,
        palette,
        names.expression_parse_context.as_deref(),
        names.expression_module.as_deref(),
    )
}

fn render_input(
    src: &str,
    pos: usize,
    palette: Palette,
    context: Option<&crate::pass::parser::ExpressionParseContext>,
    module: Option<&crate::ast::Module<crate::ast::Surface>>,
) -> String {
    if palette == Palette::Plain {
        return src.to_owned();
    }
    let Ok(display) = repl_display_tokens(src, context, module) else {
        return src.to_owned();
    };
    let emphasis = bracket_emphasis_at_tokens(src, pos, &display.tokens);
    let mark = display
        .invalid_name
        .map(|span| (span, style::error_underline().sgr));
    style::render(src, &display.tokens, mark, |t, slice| {
        emphasis
            .style_at(t.span.start as usize)
            .or_else(|| palette.style_for_token(t.kind, slice))
    })
}

fn repl_display_tokens(
    src: &str,
    context: Option<&crate::pass::parser::ExpressionParseContext>,
    module: Option<&crate::ast::Module<crate::ast::Surface>>,
) -> Result<crate::tokens::PromptDisplay, crate::error::Error> {
    if let Some(expression_start) = super::completion::expression_input_start(src) {
        return crate::tokens::dump_repl_input(src, expression_start, context, module);
    }
    Ok(crate::tokens::PromptDisplay {
        tokens: crate::tokens::display_prefix(src),
        invalid_name: super::commands::parse_command(src)
            .ok()
            .and_then(|command| command.selector_spelling_error())
            .and_then(|error| error.argument_span(src)),
    })
}

#[cfg(feature = "repl")]
fn bracket_emphasis_style(is_match: bool) -> nu_ansi_term::Style {
    use nu_ansi_term::{Color, Style};
    if is_match {
        Style::new().reverse().bold()
    } else {
        Style::new().fg(Color::Red).bold()
    }
}

/// Highlight the live input line as a reedline
/// [`StyledText`](reedline::StyledText) — the structured-segment
/// analogue of [`highlight_input`], which returns embedded SGR escapes.
///
/// reedline's [`Highlighter`](reedline::Highlighter) consumes a
/// `StyledText` (a list of `(nu_ansi_term::Style, String)` segments)
/// rather than a string with escapes baked in. This walks the same
/// classifier token stream [`render`] uses and emits one styled
/// segment per run, applying the same bracket-match overlay
/// [`highlight_input`] does. Plain output yields one unstyled segment.
/// When lexing stops early, the remaining text is unstyled.
#[cfg(feature = "repl")]
pub fn styled_input(src: &str, pos: usize, palette: Palette) -> reedline::StyledText {
    styled_input_with_context(src, pos, palette, None, None)
}

#[cfg(feature = "repl")]
pub(crate) fn styled_input_with_context(
    src: &str,
    pos: usize,
    palette: Palette,
    context: Option<&crate::pass::parser::ExpressionParseContext>,
    module: Option<&crate::ast::Module<crate::ast::Surface>>,
) -> reedline::StyledText {
    use nu_ansi_term::Style;
    use reedline::StyledText;

    let mut styled = StyledText::new();
    if palette == Palette::Plain {
        styled.push((Style::new(), src.to_owned()));
        return styled;
    }
    let crate::tokens::PromptDisplay {
        tokens,
        invalid_name,
    } = match repl_display_tokens(src, context, module) {
        Ok(t) => t,
        // Lexing failed — emit the raw text as one unstyled segment.
        Err(_) => {
            styled.push((Style::new(), src.to_owned()));
            return styled;
        }
    };
    let emphasis = bracket_emphasis_at_tokens(src, pos, &tokens);
    let bytes = src.as_bytes();
    let mut cursor: usize = 0;
    for tok in tokens {
        let start = tok.span.start as usize;
        let end = tok.span.end as usize;
        // Same defensive span guard as `render`: skip a malformed
        // token rather than panicking on a bad classifier span.
        if start > end || end > bytes.len() || start < cursor {
            continue;
        }
        // Gap before this token — whitespace / uncoloured punctuation —
        // emitted as an unstyled segment so the line round-trips.
        if start > cursor {
            styled.push((Style::new(), src[cursor..start].to_owned()));
        }
        let slice = src[start..end].to_owned();
        // A bracket the cursor emphasises overrides its palette colour;
        // otherwise fall back to the kind's reedline style.
        let style = match emphasis.style_at(start) {
            _ if Some(tok.span) == invalid_name => style::error_underline().editor,
            Some(mark) => bracket_emphasis_style(mark == BRACKET_MATCH),
            None => palette
                .paint(tok.kind, &slice)
                .map(|style| style.editor)
                .unwrap_or_default(),
        };
        styled.push((style, slice));
        cursor = end;
    }
    if cursor < src.len() {
        styled.push((Style::new(), src[cursor..].to_owned()));
    }
    styled
}

/// The bracket-emphasis overlay for the live input highlighter: the
/// byte offsets to wrap in a brighter style, and which style.
///
/// At most two offsets are ever set — the bracket under the cursor
/// and its match (or just the cursor's bracket, for a mismatch). The
/// offsets index the start byte of a one-byte bracket character.
#[derive(Default)]
pub(crate) struct BracketEmphasis {
    /// `(offset, style)` pairs keyed by bracket start byte.
    marks: Vec<(usize, &'static str)>,
}

impl BracketEmphasis {
    /// No bracket emphasis — the output-highlight path and the
    /// cursor-off-a-bracket input path.
    fn none() -> Self {
        Self { marks: Vec::new() }
    }

    /// The emphasis style for the bracket starting at byte `offset`,
    /// or `None` if that bracket is not emphasised.
    pub(crate) fn style_at(&self, offset: usize) -> Option<&'static str> {
        self.marks
            .iter()
            .find_map(|(o, style)| (*o == offset).then_some(*style))
    }
}

/// Render `src` under `palette`, applying any [`BracketEmphasis`]
/// overlay. Shared by [`highlight`] (no overlay) and
/// [`highlight_input`] (cursor bracket-match overlay).
///
/// Bytes between tokens (whitespace, uncoloured punctuation) are
/// emitted verbatim. When `palette` is [`Palette::Plain`], or when the
/// lexer rejects `src` outright (so no token stream is available), the
/// input is returned unchanged — highlighting is always a
/// presentational nicety, never load-bearing.
fn render(src: &str, palette: Palette, emphasis: &BracketEmphasis) -> String {
    if palette == Palette::Plain {
        return src.to_owned();
    }
    let tokens = display_prefix(src);
    render_tokens(src, palette, emphasis, &tokens)
}

fn render_tokens(
    src: &str,
    palette: Palette,
    emphasis: &BracketEmphasis,
    tokens: &[ClassifiedToken],
) -> String {
    style::render(src, tokens, None, |t, slice| {
        emphasis
            .style_at(t.span.start as usize)
            .or_else(|| palette.style_for_token(t.kind, slice))
    })
}

/// One end of a paired bracket, located by the bracket scanner.
#[derive(Clone, Copy)]
struct Bracket {
    /// Byte offset of the bracket character in the source.
    offset: usize,
    /// Which bracket family: `()` / `[]` / `{}`.
    family: BracketFamily,
    /// Whether this is the opener (`(` `[` `{`) rather than the
    /// closer.
    is_open: bool,
}

/// The three structural bracket families Kio source uses. Classification
/// excludes brackets inside literals and comments before matching reads each
/// bracket's family from its source byte.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BracketFamily {
    Paren,
    Square,
    Curly,
}

impl BracketFamily {
    /// The family of a bracket byte, or `None` if `b` is not a
    /// bracket.
    fn of(b: u8) -> Option<(Self, bool)> {
        match b {
            b'(' => Some((BracketFamily::Paren, true)),
            b')' => Some((BracketFamily::Paren, false)),
            b'[' => Some((BracketFamily::Square, true)),
            b']' => Some((BracketFamily::Square, false)),
            b'{' => Some((BracketFamily::Curly, true)),
            b'}' => Some((BracketFamily::Curly, false)),
            _ => None,
        }
    }
}

/// Check the same classified stream as the interactive highlighter.
#[cfg(test)]
fn bracket_emphasis_at(src: &str, pos: usize) -> BracketEmphasis {
    let bytes = src.as_bytes();
    // The cursor must sit on a one-byte bracket character. Bracket
    // bytes are ASCII, so a `pos` that lands inside a multibyte UTF-8
    // sequence never matches one (the lead/continuation bytes are all
    // ≥ 0x80) — multibyte input is safe.
    let Some(at) = bytes.get(pos).copied() else {
        return BracketEmphasis::none();
    };
    if BracketFamily::of(at).is_none() {
        return BracketEmphasis::none();
    }
    let tokens = display_prefix(src);
    bracket_emphasis_at_tokens(src, pos, &tokens)
}

pub(crate) fn bracket_emphasis_at_tokens(
    src: &str,
    pos: usize,
    tokens: &[ClassifiedToken],
) -> BracketEmphasis {
    let bytes = src.as_bytes();
    let Some(at) = bytes.get(pos).copied() else {
        return BracketEmphasis::none();
    };
    if BracketFamily::of(at).is_none() {
        return BracketEmphasis::none();
    }
    let Some(index) = tokens
        .binary_search_by_key(&pos, |t| t.span.start as usize)
        .ok()
    else {
        return BracketEmphasis::none();
    };
    let bracket = |t: &ClassifiedToken| {
        if t.in_documentation || t.kind != TokenKind::PunctuationBracket {
            return None;
        }
        let offset = t.span.start as usize;
        let (family, is_open) = BracketFamily::of(*bytes.get(offset)?)?;
        Some(Bracket {
            offset,
            family,
            is_open,
        })
    };
    let Some(start) = bracket(&tokens[index]) else {
        return BracketEmphasis::none();
    };
    // An intervening opener must close in the right order, including when
    // walking backwards from a closing delimiter.
    let partner = if start.is_open {
        find_match(start, tokens[index + 1..].iter().filter_map(bracket))
    } else {
        find_match(start, tokens[..index].iter().rev().filter_map(bracket))
    };
    BracketEmphasis {
        marks: match partner {
            Some(other) => vec![(pos, BRACKET_MATCH), (other, BRACKET_MATCH)],
            None => vec![(pos, BRACKET_MISMATCH)],
        },
    }
}

fn find_match(start: Bracket, rest: impl Iterator<Item = Bracket>) -> Option<usize> {
    let mut pending = vec![start.family];
    for b in rest {
        if b.is_open == start.is_open {
            pending.push(b.family);
        } else if b.family != pending.pop()? {
            return None;
        } else if pending.is_empty() {
            return Some(b.offset);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_cannot_cross_another_pair_or_a_comment() {
        for pos in 0..4 {
            let emphasis = bracket_emphasis_at("([)]", pos);
            assert_eq!(emphasis.style_at(pos), Some(BRACKET_MISMATCH));
        }
        let src = "/// ```kio\n/// (\n/// ```\n)";
        let bracket = src.find('(').unwrap();
        assert!(display_prefix(src).iter().any(|t| t.in_documentation
            && t.kind == TokenKind::PunctuationBracket
            && t.span.start as usize == bracket));
        assert!(bracket_emphasis_at(src, bracket).marks.is_empty());
        assert_eq!(
            bracket_emphasis_at(src, src.len() - 1).style_at(src.len() - 1),
            Some(BRACKET_MISMATCH)
        );
    }

    #[test]
    fn separators_keep_dots_at_full_contrast() {
        let src = "(., .);";
        for (palette, quiet) in [
            (Palette::ansi(), DIM),
            (Palette::truecolor(), "\x1b[38;2;154;163;180m"),
        ] {
            let out = highlight(src, palette);
            assert_eq!(
                out,
                format!("{quiet}({RESET}.{quiet},{RESET} .{quiet}){RESET}{quiet};{RESET}")
            );
            assert_eq!(strip_ansi(&out), src);
        }
    }

    #[test]
    fn plain_palette_is_identity() {
        let src = "mod pkg/main;\npub fn run() -> . { () }\n";
        assert_eq!(highlight(src, Palette::plain()), src);
    }

    #[test]
    fn ansi_palette_wraps_keywords() {
        let out = highlight("pub fn run() -> . { () }", Palette::ansi());
        // The `fn` keyword should be wrapped in an SGR escape + reset.
        assert!(out.contains("\x1b["));
        assert!(out.contains(RESET));
        // Stripping every escape sequence recovers the original text.
        assert_eq!(strip_ansi(&out), "pub fn run() -> . { () }");
    }

    #[test]
    fn ansi_output_preserves_source_text() {
        // Highlighting must be lossless: the visible characters,
        // ignoring escapes, equal the input exactly.
        let src = "type Pair[A][B] = (A & B);";
        let out = highlight(src, Palette::ansi());
        assert_eq!(strip_ansi(&out), src);
    }

    #[test]
    fn lexer_failure_falls_back_to_raw() {
        // A byte the lexer rejects: highlighting must not panic and
        // must return the input.
        let weird = "\u{0}\u{0}";
        let out = highlight(weird, Palette::ansi());
        assert_eq!(out, weird);
    }

    #[test]
    fn empty_input_is_empty() {
        assert_eq!(highlight("", Palette::ansi()), "");
        assert_eq!(highlight("", Palette::plain()), "");
    }

    #[test]
    fn truecolor_palette_wraps_keyword() {
        let out = highlight("pub fn run() -> . { () }", Palette::truecolor());
        // `fn` is a declaration keyword — gold (#e5c07b) under the
        // truecolor palette — and the run is reset afterwards.
        assert!(out.contains("\x1b[38;2;229;192;123m"));
        assert!(out.contains(RESET));
        // Lossless: stripping escapes recovers the source.
        assert_eq!(strip_ansi(&out), "pub fn run() -> . { () }");
    }

    #[test]
    fn truecolor_un_collapses_keyword_classes() {
        // The 8-colour palette maps control / declaration / macro
        // keywords to one magenta; truecolor gives each its own hue.
        let control = Palette::truecolor()
            .style_for_kind(TokenKind::KeywordControl)
            .expect("control keyword is coloured");
        let decl = Palette::truecolor()
            .style_for_kind(TokenKind::KeywordDeclaration)
            .expect("declaration keyword is coloured");
        let macro_style = Palette::truecolor()
            .style_for_kind(TokenKind::EntityNameMacro)
            .expect("macro name is coloured");
        assert_ne!(control, decl);
        assert_ne!(decl, macro_style);
        assert_ne!(control, macro_style);
    }

    #[test]
    fn terminal_colors_respect_output_mode() {
        use crate::diagnostic::ColorMode;
        assert_eq!(ColorMode::classify(true, false, false), ColorMode::Always);
        for (tty, no_color, dumb) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            assert_eq!(ColorMode::classify(tty, no_color, dumb), ColorMode::Never);
        }
        for palette in [Palette::ansi(), Palette::truecolor()] {
            assert!(
                palette
                    .style_for_kind(TokenKind::PunctuationBracket)
                    .is_some()
            );
        }
    }

    #[test]
    fn highlight_marks_matched_bracket() {
        // Cursor on the opening `(` of `(a + b)` → both parens wrapped
        // in the bracket-match style.
        let src = "(a + b)";
        let out = highlight_input(src, 0, Palette::truecolor());
        // Two BRACKET_MATCH wraps: one for `(`, one for `)`.
        let matches = out.matches(BRACKET_MATCH).count();
        assert_eq!(matches, 2, "both brackets emphasised: {out:?}");
        assert_eq!(strip_ansi(&out), src);
    }

    #[test]
    fn highlight_marks_unmatched_bracket_as_mismatch() {
        // Cursor on a `(` with no closer → mismatch warning style on
        // that bracket alone.
        let src = "(a + b";
        let out = highlight_input(src, 0, Palette::truecolor());
        assert!(out.contains(BRACKET_MISMATCH), "mismatch marked: {out:?}");
        assert!(!out.contains(BRACKET_MATCH));
        assert_eq!(strip_ansi(&out), src);
    }

    #[test]
    fn highlight_input_no_bracket_under_cursor_matches_output() {
        // Cursor off any bracket → identical to the output highlight.
        let src = "(a + b)";
        let input = highlight_input(src, 2, Palette::truecolor());
        let output = highlight(src, Palette::truecolor());
        assert_eq!(input, output);
    }

    #[test]
    fn spellings_are_marked_on_the_actual_input_token_only() {
        for src in [
            "edge__Xyz",
            "pkg/path.edge__Xyz",
            "  :which pkg/path.edge__Xyz  ",
            ":signature demo/edge__Xyz.(op _ + _)",
            ":source __scratch__.edge__Xyz",
            "edges(edge__Xyz, \"",
            ":doc edge__Xyz",
            "edges(edge__Xyz,",
            "let a = edges(edge__Xyz,",
            "fn probe() { edges(edge__Xyz,",
            ":t edges(\"🧪\", edge__Xyz,",
        ] {
            let painted = highlight_input(src, src.len(), Palette::truecolor());
            assert!(
                painted.contains("\x1b[4m\x1b[4:3m\x1b[58:5:1medge__Xyz\x1b[0m"),
                "{src}: {painted:?}"
            );
            assert_eq!(highlight_input(src, 0, Palette::plain()), src);
            #[cfg(feature = "repl")]
            {
                let styled = styled_input(src, 0, Palette::ansi());
                assert_eq!(styled.raw_string(), src);
                let marked: Vec<_> = styled
                    .buffer
                    .iter()
                    .filter(|(style, _)| {
                        style.is_underline && style.foreground == Some(nu_ansi_term::Color::Red)
                    })
                    .map(|(_, text)| text.as_str())
                    .collect();
                assert_eq!(marked, ["edge__Xyz"], "{src}");
            }
        }
        for src in [
            "edges(edge__",
            "edges(edge_xyz",
            "id[m",
            "edges(T",
            "edges(\"edge__Xyz\")",
            "edges( // edge__Xyz",
        ] {
            assert!(
                !highlight_input(src, 0, Palette::truecolor()).contains("\x1b[4:3m"),
                "{src}"
            );
        }
    }

    #[test]
    fn highlight_input_plain_palette_is_identity() {
        let src = "(a + b)";
        assert_eq!(highlight_input(src, 0, Palette::plain()), src);
    }

    #[test]
    fn bracket_match_survives_multibyte_input() {
        // A string literal with a multibyte char before the closer:
        // byte offsets must still line up. Cursor on the closing `)`.
        let src = "(\"héllo\")";
        let close = src.rfind(')').expect("closing bracket present");
        let out = highlight_input(src, close, Palette::truecolor());
        assert_eq!(out.matches(BRACKET_MATCH).count(), 2);
        // Lossless on multibyte input.
        assert_eq!(strip_ansi(&out), src);
    }

    #[test]
    fn bracket_match_respects_families() {
        let src = "(f [x] )";
        let open = src.find('(').expect("open paren");
        let close = src.rfind(')').expect("close paren");
        let out = highlight_input(src, open, Palette::truecolor());
        // The `)` is emphasised; verify by checking the byte right
        // before the close paren style sits at `close` after strip.
        assert_eq!(out.matches(BRACKET_MATCH).count(), 2);
        assert_eq!(strip_ansi(&out), src);
        // Sanity: the matcher really pairs `(`↔`)`.
        let emphasis = bracket_emphasis_at(src, open);
        assert!(emphasis.style_at(open).is_some());
        assert!(emphasis.style_at(close).is_some());
    }

    #[test]
    fn bracket_match_includes_source_local_square_frames() {
        let forall = "mod x; type Id = [A] A -> A;";
        let open = forall.find('[').expect("forall opener present");
        let close = forall.find(']').expect("forall closer present");
        let emphasis = bracket_emphasis_at(forall, open);
        assert!(emphasis.style_at(open).is_some());
        assert!(emphasis.style_at(close).is_some());

        for frame in ["[]", "[x]", "[**]", "[* x *]", "[* [**] *]"] {
            let emphasis = bracket_emphasis_at(frame, 0);
            assert!(emphasis.style_at(0).is_some(), "{frame}");
            assert!(emphasis.style_at(frame.len() - 1).is_some(), "{frame}");
            assert_eq!(emphasis.marks.len(), 2, "{frame}");
        }
        let nested = "[* [**] *]";
        let inner = bracket_emphasis_at(nested, 3);
        assert!(inner.style_at(3).is_some());
        assert!(inner.style_at(6).is_some());
        for source in ["\"[*\"", "// [*", "/// [*\n"] {
            let bracket = source.find('[').unwrap();
            assert!(bracket_emphasis_at(source, bracket).marks.is_empty());
        }
        assert_eq!(bracket_emphasis_at("[*", 0).marks.len(), 1);
    }

    #[cfg(feature = "repl")]
    #[test]
    fn reedline_style_agrees_with_sgr_on_which_kinds_colour() {
        // The reedline `Style` mapping and the SGR-string mapping are
        // two renderings of the *same* colour decisions; they must
        // agree on which kinds are coloured at all. A kind is `None`
        // in one exactly when it is `None` in the other, under every
        // palette.
        use TokenKind::*;
        let all = [
            KeywordControl,
            KeywordDeclaration,
            EntityNameMacro,
            LiteralBool,
            LiteralString,
            LiteralNumber,
            CommentLine,
            CommentDoc,
            CommentDocReference,
            CommentDocDirective,
            CommentDocFence,
            CommentDocCode,
            CommentDocHeading,
            CommentDocStrong,
            CommentDocEmphasis,
            CommentDocMarker,
            CommentDocLink,
            CommentDocAttribute,
            OperatorBuiltin,
            OperatorUser,
            EntityNameFunction,
            EntityNameFunctionReference,
            EntityNameType,
            EntityNameModule,
            VariableParameter,
            PunctuationBracket,
            PunctuationSeparator,
            Identifier,
            Slot,
        ];
        for palette in [Palette::Plain, Palette::Ansi, Palette::TrueColor] {
            for kind in all {
                assert_eq!(
                    palette.style_for_kind(kind).is_some(),
                    palette.style_for_kind_reedline(kind).is_some(),
                    "SGR vs reedline disagree on whether {kind:?} is coloured under {palette:?}"
                );
            }
        }
    }

    #[cfg(feature = "repl")]
    #[test]
    fn styled_input_is_lossless_under_truecolor() {
        // Concatenating the styled segments recovers the source text,
        // the structured analogue of the SGR path's strip-recovers-src
        // invariant.
        let src = "pub fn run() -> . { () }";
        let styled = styled_input(src, 0, Palette::truecolor());
        let joined: String = styled.buffer.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(joined, src);
        // At least one segment carries a non-default style (`fn`, …).
        assert!(
            styled
                .buffer
                .iter()
                .any(|(style, _)| *style != nu_ansi_term::Style::new())
        );
    }

    #[cfg(feature = "repl")]
    #[test]
    fn styled_input_plain_palette_is_one_unstyled_segment() {
        let src = "(a + b)";
        let styled = styled_input(src, 0, Palette::plain());
        assert_eq!(styled.buffer.len(), 1);
        assert_eq!(styled.buffer[0].0, nu_ansi_term::Style::new());
        assert_eq!(styled.buffer[0].1, src);
    }

    #[cfg(feature = "repl")]
    #[test]
    fn styled_input_emphasises_matched_bracket() {
        // Cursor on the opening `(` of `(a + b)` → the bracket segments
        // carry the bold bracket-match style, distinct from the
        // ordinary punctuation style.
        let src = "(a + b)";
        let styled = styled_input(src, 0, Palette::truecolor());
        let emphasis = bracket_emphasis_style(true);
        let emphasised = styled
            .buffer
            .iter()
            .filter(|(style, text)| *style == emphasis && (text == "(" || text == ")"))
            .count();
        assert_eq!(
            emphasised, 2,
            "both brackets emphasised: {:?}",
            styled.buffer
        );
        // Lossless.
        let joined: String = styled.buffer.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(joined, src);
    }

    #[cfg(feature = "repl")]
    #[test]
    fn styled_input_lexer_failure_falls_back_to_raw_segment() {
        // A byte the lexer rejects: one unstyled segment with the raw
        // input, never a panic.
        let weird = "\u{0}\u{0}";
        let styled = styled_input(weird, 0, Palette::truecolor());
        assert_eq!(styled.buffer.len(), 1);
        assert_eq!(styled.buffer[0].1, weird);
    }

    /// Strip every ANSI SGR escape (`\x1b[...m`) from `s`, leaving
    /// the visible text. Test-only helper.
    fn strip_ansi(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                // Consume up to and including the terminating `m`.
                for e in chars.by_ref() {
                    if e == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }
}
