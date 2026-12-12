use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::codes::ProblemCode;
use crate::error::{self, FixReplacementPart};
use crate::span::Span;

/// The severity of one compiler message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Severity {
    Error,
    Warning,
}

/// A source location. Byte offsets refer to the original UTF-8 input.
#[derive(Clone, Debug)]
pub struct Location {
    file: Option<PathBuf>,
    span: Option<Span>,
}

impl Location {
    /// A logical source filename, when one was supplied or identified.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The half-open byte range in the source buffer, when available.
    pub fn byte_range(&self) -> Option<Range<usize>> {
        self.span.map(byte_range)
    }
}

/// A compiler-authored message and its source context.
#[derive(Debug)]
pub struct Diagnostic {
    severity: Severity,
    code: Option<ProblemCode>,
    location: Option<Location>,
    payload: error::Diagnostic,
    related: Vec<(Location, String)>,
    fixes: Vec<Fix>,
}

impl Diagnostic {
    /// The severity of this diagnostic.
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// The published diagnostic keyword, when the compiler supplies one.
    pub fn code(&self) -> Option<&'static str> {
        self.code.map(ProblemCode::keyword)
    }

    /// The compiler's authored message.
    pub fn message(&self) -> &str {
        &self.payload.message
    }

    /// The primary source location, when available.
    pub fn location(&self) -> Option<&Location> {
        self.location.as_ref()
    }

    /// A suggested next action, when supplied with this diagnostic.
    pub fn help(&self) -> Option<&str> {
        self.payload.help()
    }

    /// Additional notes from the compiler.
    pub fn notes(&self) -> &[String] {
        self.payload.notes()
    }

    /// Related labels and the source locations to which they belong.
    pub fn related(&self) -> impl Iterator<Item = (&Location, &str)> {
        self.related
            .iter()
            .map(|(location, label)| (location, label.as_str()))
    }

    /// Authored fixes whose edits could be prepared from the compiler's inputs.
    pub fn fixes(&self) -> &[Fix] {
        &self.fixes
    }

    pub(super) fn from_error<'a>(
        error: &error::Error,
        file: Option<&Path>,
        logical: impl Fn(&Path) -> PathBuf,
        source: impl Fn(Option<&Path>) -> Option<&'a str>,
    ) -> Self {
        Self::from_payload(
            Severity::Error,
            error.code(),
            error.diagnostic(),
            file,
            logical,
            source,
        )
    }

    pub(super) fn from_payload<'a>(
        severity: Severity,
        code: ProblemCode,
        payload: &error::Diagnostic,
        file: Option<&Path>,
        logical: impl Fn(&Path) -> PathBuf,
        source: impl Fn(Option<&Path>) -> Option<&'a str>,
    ) -> Self {
        let locate = |path: Option<&Path>, span| Location {
            file: path.map(&logical),
            span: source(path).is_some().then_some(span),
        };
        let related = payload
            .secondary()
            .iter()
            .map(|label| {
                (
                    locate(label.file.as_deref().or(file), label.span),
                    label.text.clone(),
                )
            })
            .collect();
        let fixes = payload
            .fixes()
            .iter()
            .filter_map(|fix| prepare_fix(fix, file, &locate, &source))
            .collect();
        Self {
            severity,
            code: Some(code),
            location: Some(locate(file, payload.span)),
            payload: payload.clone(),
            related,
            fixes,
        }
    }

    pub(super) fn notice(
        severity: Severity,
        code: Option<ProblemCode>,
        file: Option<PathBuf>,
        span: Option<Span>,
        message: String,
    ) -> Self {
        let location = if file.is_some() || span.is_some() {
            Some(Location { file, span })
        } else {
            None
        };
        Self {
            severity,
            code,
            location,
            payload: error::Diagnostic::new(span.unwrap_or(Span::new(0, 0)), message),
            related: Vec::new(),
            fixes: Vec::new(),
        }
    }
}

/// A compiler-authored set of text edits.
#[derive(Debug)]
pub struct Fix {
    title: String,
    machine_applicable: bool,
    edits: Vec<Edit>,
}

impl Fix {
    /// The compiler's description of this change.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether the compiler classified the complete edit as machine-applicable.
    pub fn is_machine_applicable(&self) -> bool {
        self.machine_applicable
    }

    /// Edits to apply to the original inputs as a group.
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }
}

/// One replacement in an authored fix.
#[derive(Debug)]
pub struct Edit {
    location: Location,
    replacement: String,
}

impl Edit {
    /// The source and byte range to replace.
    pub fn location(&self) -> &Location {
        &self.location
    }

    /// The replacement text.
    pub fn replacement(&self) -> &str {
        &self.replacement
    }
}

fn prepare_fix<'a>(
    fix: &error::Fix,
    primary: Option<&Path>,
    locate: &impl Fn(Option<&Path>, Span) -> Location,
    source: &impl Fn(Option<&Path>) -> Option<&'a str>,
) -> Option<Fix> {
    let edits = fix
        .edits
        .iter()
        .map(|edit| {
            let path = edit.file.as_deref().or(primary);
            let original = source(path)?;
            original.get(byte_range(edit.span))?;
            for guard in &edit.required_whitespace {
                if !original
                    .get(byte_range(*guard))?
                    .chars()
                    .all(char::is_whitespace)
                {
                    return None;
                }
            }
            let replacement = if edit.replacement_parts.is_empty() {
                edit.replacement.clone()
            } else {
                let mut replacement = String::new();
                for part in &edit.replacement_parts {
                    match part {
                        FixReplacementPart::Text(text) => replacement.push_str(text),
                        FixReplacementPart::Source(span) => {
                            replacement.push_str(original.get(byte_range(*span))?)
                        }
                    }
                }
                replacement
            };
            Some(Edit {
                location: locate(path, edit.span),
                replacement,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Fix {
        title: fix.title.clone(),
        machine_applicable: !fix.scaffold
            && fix.applicability == error::Applicability::MachineApplicable,
        edits,
    })
}

pub(super) fn byte_range(span: Span) -> Range<usize> {
    span.start as usize..span.end as usize
}

/// A failed compiler operation, with its structured diagnostics.
#[derive(Debug)]
pub struct Error {
    diagnostics: Vec<Diagnostic>,
}

impl Error {
    /// The diagnostics emitted by the failed operation.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub(super) fn from_diagnostics(diagnostics: Vec<Diagnostic>) -> Self {
        Self { diagnostics }
    }

    pub(super) fn message(file: Option<PathBuf>, message: String) -> Self {
        Self::from_diagnostics(vec![Diagnostic::notice(
            Severity::Error,
            None,
            file,
            None,
            message,
        )])
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(first) = self.diagnostics.first() {
            if let Some(file) = first.location().and_then(Location::file) {
                write!(out, "{}: ", file.display())?;
            }
            out.write_str(first.message())
        } else {
            out.write_str("Kio compiler operation failed")
        }
    }
}

impl std::error::Error for Error {}
