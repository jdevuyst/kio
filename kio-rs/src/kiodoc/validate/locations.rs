use super::AssembledFile;
use crate::cmd::check::AnalysisFailure;
use crate::path_display::DisplayPath;
use crate::span::Span;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub(in crate::kiodoc) struct Origin {
    external: Option<Box<(PathBuf, Option<String>)>>,
    pieces: Vec<Piece>,
    edits: Vec<(Range<usize>, usize)>,
}

#[derive(Clone, Debug)]
struct Piece {
    assembled: Range<usize>,
    source: Range<usize>,
    placeholder: bool,
}

impl Origin {
    pub(in crate::kiodoc) fn external(path: PathBuf, original: Option<String>) -> Self {
        Self {
            external: Some(Box::new((path, original))),
            ..Self::default()
        }
    }

    pub(in crate::kiodoc) fn copy(&mut self, at: usize, source: usize, len: usize) {
        self.pieces.push(Piece {
            assembled: at..at + len,
            source: source..source + len,
            placeholder: false,
        });
    }

    pub(super) fn placeholder(&mut self, assembled: Range<usize>, source: Range<usize>) {
        self.pieces.push(Piece {
            assembled,
            source,
            placeholder: true,
        });
    }

    pub(super) fn wrap(&mut self, prefix: usize) {
        for piece in &mut self.pieces {
            piece.assembled.start += prefix;
            piece.assembled.end += prefix;
        }
    }

    // Package splitting, generated headers and bridge insertions operate on
    // the complete program. Undo those edits before selecting a source piece.
    pub(super) fn edit(&mut self, removed: Range<usize>, inserted: usize) {
        if (removed.is_empty() && inserted == 0)
            || (self.external.is_none() && self.pieces.is_empty())
        {
            return;
        }
        self.edits
            .push((removed.start..removed.start + inserted, removed.len()));
    }

    fn project(&self, span: Span) -> Option<Span> {
        let (mut start, mut end) = (span.start as usize, span.end as usize);
        for (inserted, removed) in self.edits.iter().rev() {
            if start >= inserted.end {
                start = start - inserted.len() + removed;
                end = end - inserted.len() + removed;
            } else if start >= inserted.start {
                return None;
            } else {
                end = end.min(inserted.start);
            }
        }
        if self.external.is_some() {
            return Some(Span::new(start as u32, end as u32));
        }
        let piece = self
            .pieces
            .iter()
            .find(|p| p.assembled.contains(&start))
            .or_else(|| {
                self.pieces
                    .iter()
                    .find(|p| start == end && p.assembled.end == start)
            })?;
        if piece.placeholder {
            return Some(Span::new(
                piece.source.start as u32,
                piece.source.end as u32,
            ));
        }
        let offset = |i: usize| (piece.source.start + (i - piece.assembled.start)) as u32;
        Some(Span::new(
            offset(start),
            offset(end.min(piece.assembled.end)),
        ))
    }
}

pub(super) fn render<'a>(
    mut failure: AnalysisFailure,
    scratch: &Path,
    files: impl Iterator<Item = &'a AssembledFile>,
    path: &Path,
    text: &str,
    fence: Span,
    output: &mut String,
) {
    let root = std::fs::canonicalize(scratch).unwrap_or_else(|_| scratch.to_owned());
    let files: HashMap<_, _> = files.map(|file| (root.join(&file.path), file)).collect();
    let mut locate = |file: &Path, span: Span, secondary: bool| {
        let file = file
            .strip_prefix(scratch)
            .map(|p| root.join(p))
            .unwrap_or_else(|_| root.join(file));
        let Ok(relative) = file.strip_prefix(&root) else {
            return (file, span);
        };
        if let Some(input) = files.get(&file)
            && input
                .body
                .get(span.start as usize..span.end as usize)
                .is_some()
            && let Some(mapped) = input.origin.project(span)
        {
            let (owner, source) = match input.origin.external.as_deref() {
                Some((external, original)) => (
                    external.as_path(),
                    original.as_deref().unwrap_or(&input.body),
                ),
                None => (path, text),
            };
            if source
                .get(mapped.start as usize..mapped.end as usize)
                .is_some()
            {
                failure
                    .sources
                    .entry(owner.to_owned())
                    .or_insert_with(|| source.to_owned());
                return (owner.to_owned(), mapped);
            }
        }
        if secondary {
            // A generated or unavailable related site has no span in the document.
            return (relative.to_owned(), span);
        }
        failure
            .sources
            .entry(path.to_owned())
            .or_insert_with(|| text.to_owned());
        (path.to_owned(), Span::new(fence.start, fence.start))
    };
    let primary = &mut failure.errors[0];
    let diag = primary.error.diagnostic_mut();
    let (target, span) = locate(&primary.file_path, diag.span, false);
    diag.span = span;
    if let Some(extra) = &mut diag.extra {
        for label in &mut extra.secondary {
            let (file, span) = locate(
                label.file.as_deref().unwrap_or(&primary.file_path),
                label.span,
                true,
            );
            label.file = Some(file);
            label.span = span;
        }
    }
    primary.file_path = target;
    // Walk errors can name the package directory in their message too.
    for dir in [root.as_path(), scratch] {
        let prefix = DisplayPath(dir).to_string();
        diag.message = diag
            .message
            .replace(&format!("{prefix}/"), "")
            .replace(&prefix, ".");
    }
    // A package and a workspace can use different spellings of the same
    // working directory. Match the root used to collect the original text.
    let display_root = std::env::current_dir().ok().map(|cwd| {
        if path.starts_with(&cwd) {
            cwd
        } else {
            std::fs::canonicalize(&cwd).unwrap_or(cwd)
        }
    });
    crate::cmd::check::render_analysis_failure_from(&failure, display_root.as_deref(), output);
}
