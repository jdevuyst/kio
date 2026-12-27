use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use lsp_types::{Position, Uri};

use super::positions::{LineIndex, LspPosition};
use super::state::{ServerState, StoredAnalysis};
use super::util::{analysis_path, smallest_containing_span};
use crate::cmd::check::LspAnalysis;
use crate::pass::typecheck_full::ResolvedBinder;
use crate::span::Span;

/// Current source text paired with whether its full parse succeeded.
#[derive(Debug, Clone, Copy)]
pub struct LiveSyntaxSnapshot<'a> {
    pub source: &'a str,
    pub parsed: bool,
}

pub fn snapshot_for<'a>(
    path: &Path,
    analysis: &'a crate::cmd::check::LspAnalysis,
    overlay: Option<LiveSyntaxSnapshot<'a>>,
) -> Option<LiveSyntaxSnapshot<'a>> {
    overlay.or_else(|| {
        analysis.sources.get(path).map(|source| LiveSyntaxSnapshot {
            source,
            parsed: true,
        })
    })
}

/// Typed positions are usable for the analyzed source or a parsed overlay.
pub fn typed_positions_are_current(
    path: &Path,
    analysis: &crate::cmd::check::LspAnalysis,
    snapshot: LiveSyntaxSnapshot<'_>,
) -> bool {
    analysis
        .sources
        .get(path)
        .is_some_and(|source| source == snapshot.source)
        || snapshot.parsed
}

/// One navigation request, including the exact syntax used for UTF-16 positions.
/// The live guard and the handler share its selection. Saved queries may finish
/// on an import alias or documentation without inspecting the binder index.
pub(crate) struct NavigationCursor<'a> {
    pub analysis: &'a LspAnalysis,
    pub path: PathBuf,
    pub module: &'a str,
    pub syntax: LiveSyntaxSnapshot<'a>,
    pub lines: LineIndex,
    pub offset: u32,
    binder: OnceCell<Option<(Span, &'a ResolvedBinder)>>,
}

impl<'a> NavigationCursor<'a> {
    pub(crate) fn new(
        uri: &Uri,
        position: &Position,
        analysis: &'a LspAnalysis,
        overlay: Option<LiveSyntaxSnapshot<'a>>,
    ) -> Option<Self> {
        let path = analysis_path(uri, analysis)?;
        let module = analysis.file_to_module.get(&path)?;
        let syntax = snapshot_for(&path, analysis, overlay)?;
        let lines = LineIndex::new(syntax.source);
        let offset = lines.position_to_offset(LspPosition {
            line: position.line,
            character: position.character,
        });
        Some(Self {
            analysis,
            path,
            module,
            syntax,
            lines,
            offset,
            binder: OnceCell::new(),
        })
    }

    pub(crate) fn for_request(
        state: &'a ServerState,
        entry: &'a StoredAnalysis,
        uri: &Uri,
        position: &Position,
        parsed: bool,
    ) -> Option<Self> {
        let overlay = state.document(uri).map(|doc| LiveSyntaxSnapshot {
            source: doc.text(),
            parsed,
        });
        let cursor = Self::new(uri, position, entry.analysis(), overlay)?;
        cursor.analysis.sources.get(&cursor.path)?;
        state
            .block_label_query_is_current(entry, uri, cursor.binder())
            .then_some(cursor)
    }

    pub(crate) fn binder(&self) -> Option<(Span, &'a ResolvedBinder)> {
        *self.binder.get_or_init(|| {
            smallest_containing_span(
                self.offset,
                self.analysis
                    .position_index
                    .binders_iter()
                    .filter(|((module, _), _)| module == self.module)
                    .map(|((_, span), binder)| (*span, binder)),
            )
        })
    }
}
