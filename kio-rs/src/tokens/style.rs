//! Display classified Kio without changing its text. Terminal colors follow the
//! user's theme. Only the browser has a known dark background.
use super::{ClassifiedToken, TokenKind};

pub(crate) const RESET: &str = "\x1b[0m";

pub(crate) struct Paint {
    pub sgr: &'static str,
    #[cfg(feature = "repl")]
    pub editor: nu_ansi_term::Style,
}

/// Keep the line editor's structured attributes with the corresponding SGR.
/// Other builds have no dependency on the line editor or its color library.
macro_rules! paint {
    ($sgr:expr, $editor:expr) => {
        Paint {
            sgr: $sgr,
            #[cfg(feature = "repl")]
            editor: $editor,
        }
    };
}

/// Request a straight line first so terminals without extended underline
/// styles still mark the same characters. Reedline only accepts a text
/// color and a boolean underline on its editable buffer.
#[cfg(feature = "repl-core")]
pub(crate) fn error_underline() -> Paint {
    paint!(
        "\x1b[4m\x1b[4:3m\x1b[58:5:1m",
        nu_ansi_term::Style::new()
            .fg(nu_ansi_term::Color::Red)
            .underline()
    )
}

#[cfg(feature = "repl")]
pub(crate) const WARNING_UNDERLINE: &str = "\x1b[4m\x1b[4:3m\x1b[58:5:3m";

macro_rules! rgb {
    ($r:literal, $g:literal, $b:literal) => {
        rgb!("", nu_ansi_term::Style::new(), $r, $g, $b)
    };
    ($prefix:literal, $style:expr, $r:literal, $g:literal, $b:literal) => {
        paint!(
            concat!($prefix, "\x1b[38;2;", $r, ";", $g, ";", $b, "m"),
            $style.fg(nu_ansi_term::Color::Rgb($r, $g, $b))
        )
    };
}

pub(crate) fn token(kind: TokenKind, text: &str, dark: bool) -> Option<Paint> {
    use TokenKind::*;
    #[cfg(feature = "repl")]
    use nu_ansi_term::{Color, Style};
    Some(match kind {
        Identifier | Slot => return None,
        // A dot can stand for Unit or separate parts of a path.
        PunctuationSeparator if !matches!(text, "," | ";") => return None,
        PunctuationSeparator | PunctuationBracket if dark => rgb!(154, 163, 180),
        PunctuationSeparator | PunctuationBracket => paint!("\x1b[2m", Style::new().dimmed()),
        CommentDocHeading | CommentDocStrong => paint!("\x1b[1m", Style::new().bold()),
        CommentDocEmphasis => paint!("\x1b[3m", Style::new().italic()),
        CommentDocLink if dark => rgb!("\x1b[4m", Style::new().underline(), 97, 175, 239),
        CommentDocLink => paint!("\x1b[4m\x1b[34m", Style::new().fg(Color::Blue).underline()),
        CommentLine | CommentDoc if dark => rgb!("\x1b[3m", Style::new().italic(), 154, 163, 180),
        CommentLine | CommentDoc => paint!("\x1b[2m", Style::new().dimmed()),
        KeywordDeclaration if dark => rgb!(229, 192, 123),
        EntityNameMacro | EntityNameMacroReference | EntityNameType if dark => rgb!(86, 182, 194),
        LiteralBool | LiteralNumber if dark => rgb!(209, 154, 102),
        KeywordControl | CommentDocMarker | CommentDocAttribute | CommentDocDirective
        | CommentDocFence
            if dark =>
        {
            rgb!(198, 120, 221)
        }
        KeywordControl
        | CommentDocMarker
        | CommentDocAttribute
        | CommentDocDirective
        | CommentDocFence
        | KeywordDeclaration
        | EntityNameMacro
        | EntityNameMacroReference
        | LiteralBool => paint!("\x1b[35m", Style::new().fg(Color::Magenta)),
        LiteralString | CommentDocCode if dark => rgb!(152, 195, 121),
        LiteralString | CommentDocCode => paint!("\x1b[32m", Style::new().fg(Color::Green)),
        OperatorBuiltin | OperatorUser if dark => rgb!(224, 108, 117),
        OperatorBuiltin | OperatorUser => paint!("\x1b[33m", Style::new().fg(Color::Yellow)),
        EntityNameFunction | EntityNameFunctionReference | CommentDocReference if dark => {
            rgb!(97, 175, 239)
        }
        EntityNameFunction | EntityNameFunctionReference | CommentDocReference => {
            paint!("\x1b[34m", Style::new().fg(Color::Blue))
        }
        EntityNameModule if dark => rgb!("\x1b[4m", Style::new().underline(), 171, 178, 191),
        EntityNameModule | EntityNameType | LiteralNumber => {
            paint!("\x1b[36m", Style::new().fg(Color::Cyan))
        }
        VariableParameter if dark => rgb!("\x1b[3m", Style::new().italic(), 224, 108, 117),
        VariableParameter => paint!("\x1b[31m", Style::new().fg(Color::Red)),
    })
}

/// The spans refer to bytes before styling. Preserve gaps and the trailing text.
pub(crate) fn render(
    src: &str,
    tokens: &[ClassifiedToken],
    mark: Option<(crate::span::Span, &'static str)>,
    style: impl Fn(&ClassifiedToken, &str) -> Option<&'static str>,
) -> String {
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0;
    for tok in tokens {
        let start = tok.span.start as usize;
        let end = tok.span.end as usize;
        let Some(slice) = src.get(start..end).filter(|_| start >= cursor) else {
            continue;
        };
        out.push_str(&src[cursor..start]);
        let ink = style(tok, slice);
        let line = mark
            .filter(|(span, _)| *span == tok.span)
            .map(|(_, sgr)| sgr);
        out.push_str(ink.unwrap_or_default());
        out.push_str(line.unwrap_or_default());
        out.push_str(slice);
        if ink.is_some() || line.is_some() {
            out.push_str(RESET);
        }
        cursor = end;
    }
    out.push_str(&src[cursor..]);
    out
}

pub(crate) fn terminal_fragment(text: &str) -> String {
    let Ok(tokens) = super::dump(text) else {
        return text.to_owned();
    };
    render(text, &tokens, None, |t, s| {
        token(t.kind, s, false).map(|paint| paint.sgr)
    })
}
