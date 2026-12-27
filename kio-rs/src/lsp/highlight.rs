//! LSP `textDocument/documentHighlight` handler.
//!
//! Highlights every occurrence of the binder under the cursor within
//! the current file using the structural binder-key matching shared with
//! [`super::references`] ([`binder_key_pub`] / [`binder_matches_key_pub`]).
//! The handler never walks
//! other files, so the handler stays cheap enough for cursor movement.
//!
//! Every occurrence is reported with [`DocumentHighlightKind::TEXT`].
//! The position index does not distinguish read sites from write sites,
//! so claiming `READ` / `WRITE` would be guesswork; `TEXT` is the honest
//! kind and clients render it with the default occurrence styling.

use lsp_types::{DocumentHighlight, DocumentHighlightKind, Position, Range, Uri};

use crate::cmd::check::LspAnalysis;
use crate::lsp::live_syntax::{LiveSyntaxSnapshot, NavigationCursor, typed_positions_are_current};
use crate::lsp::references::{binder_key_pub, binder_matches_key_pub};
use crate::span::Span;

/// Handle one `textDocument/documentHighlight` request.
///
/// Returns `None` (→ JSON `null`) when the cursor isn't on a
/// resolvable binder; otherwise returns the occurrences of that binder
/// in the current file (always at least the cursor occurrence), sorted
/// by span start.
pub fn handle_document_highlight(
    uri: &Uri,
    position: &Position,
    analysis: &LspAnalysis,
    overlay: Option<LiveSyntaxSnapshot<'_>>,
) -> Option<Vec<DocumentHighlight>> {
    let cursor = NavigationCursor::new(uri, position, analysis, overlay)?;
    highlights_at(&cursor)
}

pub(super) fn highlights_at(cursor: &NavigationCursor<'_>) -> Option<Vec<DocumentHighlight>> {
    let analysis = cursor.analysis;
    let canonical = &cursor.path;
    let module_path = cursor.module;
    let syntax = cursor.syntax;
    let source = syntax.source;
    let byte_offset = cursor.offset;
    let line_index = &cursor.lines;

    if let Some((alias, _)) = analysis.import_aliases.at(module_path, byte_offset) {
        if analysis.sources.get(canonical).map(String::as_str) != Some(source) {
            return None;
        }
        return Some(
            alias
                .occurrences
                .iter()
                .map(|span| DocumentHighlight {
                    range: to_lsp_range(line_index.to_range(*span)),
                    kind: Some(DocumentHighlightKind::TEXT),
                })
                .collect(),
        );
    }

    if let Some(literal) = analysis.import_aliases.literal_at(module_path, byte_offset) {
        if analysis.sources.get(canonical).map(String::as_str) != Some(source) {
            return None;
        }
        return Some(
            literal
                .occurrences
                .iter()
                .filter(|(owner, _)| owner == module_path)
                .map(|(_, span)| DocumentHighlight {
                    range: to_lsp_range(line_index.to_range(*span)),
                    kind: Some(DocumentHighlightKind::TEXT),
                })
                .collect(),
        );
    }

    if !typed_positions_are_current(canonical.as_path(), analysis, syntax) {
        return None;
    }

    // Find the binder at the cursor, restricting to the current module.
    let (_cursor_span, cursor_binder) = cursor.binder()?;

    let key = binder_key_pub(cursor_binder, module_path);

    // Collect matching spans within the current module only.
    let mut spans: Vec<Span> = Vec::new();
    for ((entry_module_path, entry_span), entry_binder) in analysis.position_index.binders_iter() {
        if entry_module_path != module_path {
            continue;
        }
        if analysis
            .import_aliases
            .contains(entry_module_path, *entry_span)
        {
            continue;
        }
        if binder_matches_key_pub(entry_binder, entry_module_path, &key) {
            spans.push(*entry_span);
        }
    }

    spans.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));

    let highlights = spans
        .into_iter()
        .map(|span| {
            let lsp_range = line_index.to_range(span);
            DocumentHighlight {
                range: Range {
                    start: Position {
                        line: lsp_range.start.line,
                        character: lsp_range.start.character,
                    },
                    end: Position {
                        line: lsp_range.end.line,
                        character: lsp_range.end.character,
                    },
                },
                kind: Some(DocumentHighlightKind::TEXT),
            }
        })
        .collect();

    Some(highlights)
}

fn to_lsp_range(range: crate::lsp::positions::LspRange) -> Range {
    Range {
        start: Position {
            line: range.start.line,
            character: range.start.character,
        },
        end: Position {
            line: range.end.line,
            character: range.end.character,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::util::{test_file_path, test_file_uri};
    use crate::pass::typecheck_full::{PositionIndex, ResolvedBinder};
    use std::collections::{BTreeMap, HashMap};

    fn make_analysis(entries: Vec<(&str, Span, ResolvedBinder, &str)>) -> LspAnalysis {
        let mut index = PositionIndex::new();
        let mut file_to_module = BTreeMap::new();
        let mut sources = HashMap::new();
        for (module_path, span, binder, source) in entries {
            index.record_binder(module_path, span, binder);
            let file_path = test_file_path(format!("/tmp/{module_path}.kio"));
            file_to_module
                .entry(file_path.clone())
                .or_insert_with(|| module_path.to_owned());
            sources
                .entry(file_path)
                .or_insert_with(|| source.to_owned());
        }
        LspAnalysis {
            position_index: index,
            file_to_module,
            import_aliases: Default::default(),
            sources,
            root_package_lowered: crate::pass::resolve::Package::from_parts(
                std::collections::BTreeMap::new(),
                None,
            ),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn highlight_returns_none_outside_any_binder() {
        let source = "mod pkg/main;\n";
        let analysis = make_analysis(vec![(
            "pkg/main",
            Span::new(20, 30),
            ResolvedBinder::Fn {
                module_path: "pkg/main".to_owned(),
                name: "run".to_owned(),
            },
            source,
        )]);
        let uri = test_file_uri("/tmp/pkg/main.kio");
        let pos = Position {
            line: 0,
            character: 0,
        };
        let result = handle_document_highlight(&uri, &pos, &analysis, None);
        assert!(result.is_none());
    }

    #[test]
    fn highlight_finds_two_uses_in_current_file() {
        let source = "mod pkg/main;\n  run  run  ";
        let binder1 = ResolvedBinder::Fn {
            module_path: "pkg/main".to_owned(),
            name: "run".to_owned(),
        };
        let binder2 = ResolvedBinder::Fn {
            module_path: "pkg/main".to_owned(),
            name: "run".to_owned(),
        };
        let analysis = make_analysis(vec![
            ("pkg/main", Span::new(16, 19), binder1, source),
            ("pkg/main", Span::new(21, 24), binder2, source),
        ]);
        let uri = test_file_uri("/tmp/pkg/main.kio");
        let pos = Position {
            line: 1,
            character: 2,
        };
        let result = handle_document_highlight(&uri, &pos, &analysis, None).expect("some");
        assert_eq!(result.len(), 2, "both occurrences highlighted");
        assert_eq!(result[0].range.start.line, 1);
    }

    #[test]
    fn highlight_excludes_same_named_binder_in_other_module() {
        // `pkg/main.run` at the cursor must not pull in `pkg/other.run`.
        let source_main = "mod pkg/main;\n  run  ";
        let source_other = "mod pkg/other;\n  run  ";
        let analysis = make_analysis(vec![
            (
                "pkg/main",
                Span::new(16, 19),
                ResolvedBinder::Fn {
                    module_path: "pkg/main".to_owned(),
                    name: "run".to_owned(),
                },
                source_main,
            ),
            (
                "pkg/other",
                Span::new(17, 20),
                ResolvedBinder::Fn {
                    module_path: "pkg/other".to_owned(),
                    name: "run".to_owned(),
                },
                source_other,
            ),
        ]);
        let uri = test_file_uri("/tmp/pkg/main.kio");
        let pos = Position {
            line: 1,
            character: 2,
        };
        let result = handle_document_highlight(&uri, &pos, &analysis, None).expect("some");
        assert_eq!(result.len(), 1, "only the current-module occurrence");
    }
}
