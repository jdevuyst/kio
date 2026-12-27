//! LSP code-action support.
//!
//! Auto-import is a client-driven edit oracle, not a resolution rule.
//! It reads the typed package to suggest a fully-qualified import edit
//! for the current file; accepting the action changes only that file and
//! pins an explicit module path. Adding declarations elsewhere in the
//! package can add or remove suggestions, but it never changes how
//! existing code resolves unless the user applies an edit.

mod removal_docs;
use removal_docs::RemovalDocChecks;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams, CodeActionResponse,
    Diagnostic, DiagnosticSeverity, NumberOrString, Position, Range, TextEdit, Uri,
};

use crate::ast::{Item, Module, Surface};
use crate::cmd::check::LspAnalysis;
use crate::codes::ProblemCode;
use crate::lsp::positions::{LineIndex, LspPosition};
use crate::lsp::util::workspace_edit_from_changes;
use crate::package_collection::SourceOverlay;
use crate::span::Span;

#[derive(Clone, Copy)]
pub(crate) struct FixValidationContext<'a> {
    pub package_root: &'a Path,
    pub focus_file: &'a Path,
    pub overlay: &'a SourceOverlay,
}

pub(crate) fn handle_code_action(
    params: CodeActionParams,
    source: Option<&str>,
    module: Option<&Module<Surface>>,
    analysis: Option<&LspAnalysis>,
    refactoring_analysis: Option<&LspAnalysis>,
    document_version: Option<i32>,
    fix_validation: Option<FixValidationContext<'_>>,
) -> Option<CodeActionResponse> {
    let mut actions = Vec::new();
    let mut docs = RemovalDocChecks::default();
    if code_action_kind_requested(&params.context, &CodeActionKind::REFACTOR_REWRITE)
        && let (Some(source), Some(module), Some(analysis), Some(version)) =
            (source, module, refactoring_analysis, document_version)
        && let Some(path) = crate::lsp::util::analysis_path(&params.text_document.uri, analysis)
        && analysis
            .sources
            .get(&path)
            .is_some_and(|captured| captured == source)
        && let Some(module_path) = analysis.file_to_module.get(&path)
        && let Some(edit) =
            super::ufcs_refactor::edit(source, module, analysis, module_path, params.range)
        // The typed guard authenticates open overlays. A closed provider can
        // change without an editor notification. Check the captured inputs
        // only when the selection would actually produce a rewrite.
        && let Some(validation) = fix_validation
        && analysis.sources.iter().all(|(path, captured)| {
            validation.overlay.contains(path)
                || std::fs::read(path).is_ok_and(|bytes| bytes == captured.as_bytes())
        })
    {
        let uri = params.text_document.uri.clone();
        actions.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: "Convert nested calls to UFCS".to_owned(),
            kind: Some(CodeActionKind::REFACTOR_REWRITE),
            edit: Some(workspace_edit_from_changes(
                HashMap::from([(uri.clone(), vec![edit])]),
                Some(&BTreeMap::from([(uri, version)])),
            )),
            ..Default::default()
        }));
    }
    if code_action_kind_requested(&params.context, &CodeActionKind::QUICKFIX) {
        let mut name_index = None;
        for diagnostic in &params.context.diagnostics {
            if !diagnostic_matches_document_version(diagnostic, document_version) {
                continue;
            }
            add_eager_fix_actions(
                &mut actions,
                &params.text_document.uri,
                diagnostic,
                document_version,
                source,
                fix_validation,
                &mut docs,
            );
            // A diagnostic from before a close and reopen can carry the
            // current version even when its range names something else.
            if let Some((name, digest)) = unresolved_name(diagnostic)
                && let (Some(module), Some(source)) = (module, source)
            {
                let (index, current) = name_index.get_or_insert_with(|| {
                    (
                        LineIndex::new(source),
                        blake3::hash(source.as_bytes()).to_hex(),
                    )
                });
                if current.as_str() != digest {
                    continue;
                }
                let Some(span) = matching_name_span(index, diagnostic.range, name) else {
                    continue;
                };
                let auto_imports = auto_import_actions(
                    &params.text_document.uri,
                    diagnostic,
                    name,
                    (source, digest),
                    module,
                    analysis,
                    document_version,
                );
                let has_auto_import = !auto_imports.is_empty();
                actions.extend(auto_imports);
                if !has_auto_import && stub_location(module, name, span).is_some() {
                    add_stub_action(
                        &mut actions,
                        &params.text_document.uri,
                        diagnostic,
                        name,
                        digest,
                        document_version,
                    );
                }
            }
        }
    }
    if code_action_kind_requested(&params.context, &CodeActionKind::SOURCE_FIX_ALL) {
        add_fix_all_action(
            &mut actions,
            &params.text_document.uri,
            &params.context.diagnostics,
            document_version,
            source,
            fix_validation,
            &mut docs,
        );
    }
    Some(actions)
}

pub(super) fn code_action_kind_requested(
    context: &lsp_types::CodeActionContext,
    kind: &CodeActionKind,
) -> bool {
    context.only.as_ref().is_none_or(|requested| {
        requested.iter().any(|requested| {
            kind.as_str() == requested.as_str()
                || kind
                    .as_str()
                    .strip_prefix(requested.as_str())
                    .is_some_and(|suffix| suffix.starts_with('.'))
        })
    })
}

fn diagnostic_matches_document_version(
    diagnostic: &Diagnostic,
    current_version: Option<i32>,
) -> bool {
    let Some(current_version) = current_version else {
        return true;
    };
    diagnostic
        .data
        .as_ref()
        .and_then(|data| data.get("kioDocumentVersion"))
        .and_then(serde_json::Value::as_i64)
        .and_then(|version| i32::try_from(version).ok())
        == Some(current_version)
}

pub(super) fn handle_code_action_resolve(
    mut action: CodeAction,
    state: &super::state::ServerState,
    workspace_root: Option<&Path>,
) -> CodeAction {
    let Some(data) = action.data.clone() else {
        return action;
    };
    let Some(kind) = data.get("kind").and_then(|v| v.as_str()) else {
        return action;
    };
    action.edit = match kind {
        "autoImport" => resolve_auto_import(&data, state, workspace_root),
        "addStub" => resolve_add_stub(&data, state),
        _ => return action,
    };
    action
}

fn add_eager_fix_actions<'s>(
    actions: &mut Vec<CodeActionOrCommand>,
    uri: &Uri,
    diagnostic: &Diagnostic,
    document_version: Option<i32>,
    source: Option<&'s str>,
    fix_validation: Option<FixValidationContext<'_>>,
    docs: &mut RemovalDocChecks<'s>,
) {
    let Some(fixes) = diagnostic_fixes(diagnostic, source) else {
        return;
    };
    for fix in fixes {
        if let Some(validation) = fix_validation {
            let Some(source) = source else {
                continue;
            };
            let valid = if fix.scaffold {
                scaffold_is_current(source, &fix, validation, diagnostic)
            } else {
                fix_rechecks(
                    source,
                    &fix.edits,
                    validation,
                    std::slice::from_ref(diagnostic),
                    fix.follow_on_reanalysis_outside.as_ref(),
                    docs,
                ) == FixCheck::Valid
            };
            if !valid {
                continue;
            }
        } else if document_version.is_some() {
            // An edit for an open document must never be advertised without
            // authenticating its current source and checking the complete
            // repaired module. The context-free path remains for unit-level
            // conversion and closed documents only.
            continue;
        }
        let versions = document_versions(uri, document_version);
        let edit = workspace_edit_from_changes(
            HashMap::from([(uri.clone(), fix.edits)]),
            versions.as_ref(),
        );
        actions.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: fix.title,
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: Some(vec![diagnostic.clone()]),
            edit: Some(edit),
            is_preferred: Some(fix.machine_applicable),
            ..Default::default()
        }));
    }
}

fn add_fix_all_action<'s>(
    actions: &mut Vec<CodeActionOrCommand>,
    uri: &Uri,
    diagnostics: &[Diagnostic],
    document_version: Option<i32>,
    source: Option<&'s str>,
    fix_validation: Option<FixValidationContext<'_>>,
    docs: &mut RemovalDocChecks<'s>,
) {
    let (Some(source), Some(validation)) = (source, fix_validation) else {
        return;
    };
    let candidates: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic_matches_document_version(diagnostic, document_version))
        .filter_map(|diagnostic| {
            let fix = diagnostic_fixes(diagnostic, Some(source))?
                .into_iter()
                .find(|fix| fix.machine_applicable)?;
            Some((diagnostic.clone(), fix.edits))
        })
        .collect();
    if candidates.len() < 2 {
        return;
    }
    let mut pending: Vec<_> = candidates.iter().collect();
    let mut targets = Vec::new();
    let mut edits = Vec::new();
    let mut blocked = Vec::new();
    let line_index = LineIndex::new(source);
    for (diagnostic, candidate) in &candidates {
        targets.push(diagnostic.clone());
        edits.extend_from_slice(candidate);
    }
    // Overlapping fixes remain incompatible unless an authenticated removal
    // must be excluded for its surviving docs. In that case the inner repair
    // (for example an unused local) can coexist with independent removals.
    if byte_edits(&line_index, &edits).is_none() {
        if !crate::kiodoc::doc_comments::may_have_checked_docs(source) {
            return;
        }
        targets.clear();
        edits.clear();
        pending.retain(|candidate| {
            let (target, changes) = *candidate;
            if let FixCheck::ChangesDocs(span) = fix_rechecks(
                source,
                changes,
                validation,
                std::slice::from_ref(target),
                None,
                docs,
            ) {
                blocked.push((span, *candidate));
                false
            } else {
                targets.push(target.clone());
                edits.extend_from_slice(changes);
                true
            }
        });
        if blocked.is_empty() || pending.is_empty() {
            return;
        }
    }
    match fix_rechecks(source, &edits, validation, &targets, None, docs) {
        FixCheck::Valid => pending.clear(),
        FixCheck::Invalid => return,
        FixCheck::ChangesDocs(_) => {
            targets.clear();
            edits.clear();
        }
    }
    loop {
        for candidate in pending.drain(..) {
            let keep_len = edits.len();
            targets.push(candidate.0.clone());
            edits.extend_from_slice(&candidate.1);
            let result = fix_rechecks(source, &edits, validation, &targets, None, docs);
            if result != FixCheck::Valid {
                targets.pop();
                edits.truncate(keep_len);
                if let FixCheck::ChangesDocs(span) = result {
                    blocked.push((span, candidate));
                }
            }
        }
        if blocked.is_empty() {
            break;
        }
        // A subsequent removal can delete the particular comment that prevented
        // an earlier edit. Recheck that edit in the combined overlay. A retry
        // requires its previous blocking comment to be gone.
        let accepted = byte_edits(&line_index, &edits).expect("validated fix ranges");
        blocked.retain(|(span, candidate)| {
            let removed = accepted
                .iter()
                .any(|edit| edit.start <= span.start as usize && span.end as usize <= edit.end);
            if removed {
                pending.push(*candidate);
            }
            !removed
        });
        if pending.is_empty() {
            break;
        }
    }
    if targets.is_empty() {
        return;
    }
    let versions = document_versions(uri, document_version);
    let edit =
        workspace_edit_from_changes(HashMap::from([(uri.clone(), edits)]), versions.as_ref());
    actions.push(CodeActionOrCommand::CodeAction(CodeAction {
        title: "Fix all Kio diagnostics".to_owned(),
        kind: Some(CodeActionKind::SOURCE_FIX_ALL),
        diagnostics: Some(targets),
        edit: Some(edit),
        is_preferred: Some(false),
        ..Default::default()
    }));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecheckedDiagnostic {
    file: PathBuf,
    code: Option<ProblemCode>,
    message: String,
    span: crate::span::Span,
}

#[derive(Clone, Copy, Debug)]
struct ByteEdit {
    start: usize,
    end: usize,
    replacement_len: usize,
}

/// An unclosed group spans its contents through the last written
/// token. Replacing one diagnosed name leaves its opener in place and
/// moves that end point. The repaired analysis must find the same group.
fn enclosing_group_after_name_edit(
    group: &crate::pass::resolve::LocatedError,
    errors: &[crate::pass::resolve::LocatedError],
    edits: &[ByteEdit],
) -> Option<crate::span::Span> {
    use crate::span::Span;
    let [edit] = edits else { return None };
    let (span, _) = group.error.diag();
    if !group.error.is_unclosed_group()
        || edit.start <= span.start as usize
        || edit.end > span.end as usize
        || !errors.iter().any(|name| {
            let token = name.error.diag().0;
            name.file_path == group.file_path
                && name.error.is_definite_name_error()
                && edit.start == token.start as usize
                && edit.end == token.end as usize
        })
    {
        return None;
    }
    let end = map_unaffected_span(Span::new(span.end, span.end), edits)?;
    Some(Span::new(span.start, end.end))
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum FixCheck {
    Valid,
    Invalid,
    ChangesDocs(crate::span::Span),
}

fn fix_rechecks<'s>(
    source: &'s str,
    edits: &[TextEdit],
    validation: FixValidationContext<'_>,
    targets: &[Diagnostic],
    follow_on_reanalysis_outside: Option<&Range>,
    docs: &mut RemovalDocChecks<'s>,
) -> FixCheck {
    let Some(repaired_source) = apply_text_edits(source, edits) else {
        return FixCheck::Invalid;
    };

    let line_index = LineIndex::new(source);
    let Some(byte_edits) = byte_edits(&line_index, edits) else {
        return FixCheck::Invalid;
    };
    let follow_on_scope = follow_on_reanalysis_outside.and_then(|range| {
        Some(crate::span::Span::new(
            u32::try_from(exact_byte_offset(&line_index, range.start)?).ok()?,
            u32::try_from(exact_byte_offset(&line_index, range.end)?).ok()?,
        ))
    });
    if follow_on_reanalysis_outside.is_some() && follow_on_scope.is_none() {
        return FixCheck::Invalid;
    }

    // Authenticate the diagnostic set against the same exact overlay used to
    // validate the repair. This permits one quick fix to coexist with other
    // independent current errors, without accepting a repair that introduces
    // a new error or merely moves the target diagnostic.
    let severity = targets.first().and_then(|target| target.severity);
    if !matches!(
        severity,
        Some(DiagnosticSeverity::ERROR | DiagnosticSeverity::WARNING)
    ) || targets.iter().any(|target| target.severity != severity)
    {
        // A successful analysis publishes warnings; a failed analysis
        // publishes errors. One authentic response therefore never mixes the
        // two channels.
        return FixCheck::Invalid;
    }
    let targets_are_warnings = severity == Some(DiagnosticSeverity::WARNING);
    let analyze = |overlay: &SourceOverlay| {
        if targets_are_warnings {
            crate::cmd::check::analyze_workspace_at_with_overlay_lsp(
                validation.package_root,
                overlay,
            )
        } else {
            crate::cmd::check::analyze_module_at_with_overlay_lsp(
                validation.package_root,
                overlay,
                validation.focus_file,
            )
            .map_err(super::diagnostics::recover_spelling)
        }
    };
    let original = analyze(validation.overlay);
    let mut matched_targets = vec![false; targets.len()];
    let mut expected = Vec::new();
    let mut enclosing = None;
    let authenticated_removals = original.as_ref().ok().and_then(|analysis| {
        authenticated_unused_removals(
            source,
            edits,
            &analysis.warnings,
            targets,
            validation,
            &line_index,
        )
    });
    if authenticated_removals.is_none()
        && original.as_ref().is_ok_and(|analysis| {
            analysis.warnings.iter().any(|warning| {
                warning.kind != crate::cmd::check::LspWarningKind::LocalBinding
                    && targets.iter().any(|target| {
                        warning_matches_lsp_diagnostic(
                            warning,
                            target,
                            validation.package_root,
                            validation.focus_file,
                            &line_index,
                        )
                    })
            })
        })
    {
        // A clean recheck cannot authorize deleting extra declarations.
        return FixCheck::Invalid;
    }
    let original_was_clean = match &original {
        Err(failure) => {
            for located in &failure.errors {
                if let Some(target) =
                    targets
                        .iter()
                        .enumerate()
                        .find_map(|(target_index, target)| {
                            (!matched_targets[target_index]
                                && located_matches_lsp_diagnostic(
                                    located,
                                    target,
                                    validation.package_root,
                                    validation.focus_file,
                                    &line_index,
                                ))
                            .then_some(target_index)
                        })
                {
                    matched_targets[target] = true;
                    continue;
                }

                let mut diagnostic = rechecked_located_diagnostic(validation.package_root, located);
                if same_path(&diagnostic.file, validation.focus_file) {
                    if let Some(span) = map_unaffected_span(diagnostic.span, &byte_edits) {
                        diagnostic.span = span;
                    } else if let Some(span) =
                        enclosing_group_after_name_edit(located, &failure.errors, &byte_edits)
                    {
                        if targets.len() != 1 || enclosing.is_some() {
                            return FixCheck::Invalid;
                        }
                        diagnostic.span = span;
                        enclosing = Some(diagnostic.clone());
                    } else {
                        // An individual action must not rewrite an independent
                        // diagnostic. A combined fix lists every affected target.
                        return FixCheck::Invalid;
                    }
                }
                expected.push(diagnostic);
            }
            false
        }
        Ok(analysis) => {
            for warning in &analysis.warnings {
                if let Some(target) =
                    targets
                        .iter()
                        .enumerate()
                        .find_map(|(target_index, target)| {
                            (!matched_targets[target_index]
                                && warning_matches_lsp_diagnostic(
                                    warning,
                                    target,
                                    validation.package_root,
                                    validation.focus_file,
                                    &line_index,
                                ))
                            .then_some(target_index)
                        })
                {
                    matched_targets[target] = true;
                    continue;
                }

                let mut diagnostic = rechecked_warning(validation.package_root, warning);
                if same_path(&diagnostic.file, validation.focus_file) {
                    if authenticated_removals.as_ref().is_some_and(|removed| {
                        removed.iter().any(|span| {
                            span.start <= diagnostic.span.start && diagnostic.span.end <= span.end
                        })
                    }) {
                        continue;
                    }
                    let Some(span) = map_unaffected_span(diagnostic.span, &byte_edits) else {
                        return FixCheck::Invalid;
                    };
                    diagnostic.span = span;
                }
                expected.push(diagnostic);
            }
            true
        }
    };
    if matched_targets.iter().any(|matched| !matched) {
        return FixCheck::Invalid;
    }

    let mut overlay = validation.overlay.clone();
    overlay.insert(validation.focus_file.to_owned(), repaired_source.clone());
    let repaired = analyze(&overlay);
    if let Some(group) = enclosing
        && !repaired.as_ref().is_err_and(|failure| {
            failure.errors.iter().any(|located| {
                located.error.is_unclosed_group()
                    && rechecked_located_diagnostic(validation.package_root, located) == group
            })
        })
    {
        return FixCheck::Invalid;
    }
    let actual = match (original_was_clean, repaired) {
        (false, Ok(_)) => return FixCheck::Valid,
        (false, Err(failure)) => failure
            .errors
            .iter()
            .map(|located| rechecked_located_diagnostic(validation.package_root, located))
            .collect::<Vec<_>>(),
        // Removing an authenticated unused declaration/import can expose new
        // unused diagnostics. The full overlay must still typecheck cleanly.
        (true, Ok(_)) if let Some(removed) = &authenticated_removals => {
            if !crate::kiodoc::doc_comments::may_have_checked_docs(source) {
                return FixCheck::Valid;
            }
            let check = |docs: &mut RemovalDocChecks<'s>| {
                docs.check(
                    source,
                    &repaired_source,
                    validation,
                    &overlay,
                    &byte_edits,
                    removed,
                )
            };
            return if targets.len() == 1 {
                docs.check_single_edit_set(edits, check)
            } else {
                check(docs)
            };
        }
        (true, Ok(analysis)) => analysis
            .warnings
            .iter()
            .map(|warning| rechecked_warning(validation.package_root, warning))
            .collect::<Vec<_>>(),
        (true, Err(_)) => return FixCheck::Invalid,
    };
    for actual in actual {
        if let Some(index) = expected.iter().position(|candidate| candidate == &actual) {
            expected.swap_remove(index);
            continue;
        }
        let Some(scope) = follow_on_scope else {
            return FixCheck::Invalid;
        };
        if !same_path(&actual.file, validation.focus_file) {
            return FixCheck::Invalid;
        }
        let Some(original_span) = map_repaired_unaffected_span(actual.span, &byte_edits) else {
            return FixCheck::Invalid;
        };
        if spans_overlap(original_span, scope)
            || source.get(original_span.start as usize..original_span.end as usize)
                != repaired_source.get(actual.span.start as usize..actual.span.end as usize)
        {
            return FixCheck::Invalid;
        }
    }
    FixCheck::Valid
}

fn authenticated_unused_removals(
    source: &str,
    edits: &[TextEdit],
    warnings: &[crate::cmd::check::LspWarning],
    targets: &[Diagnostic],
    validation: FixValidationContext<'_>,
    line_index: &LineIndex,
) -> Option<Vec<crate::span::Span>> {
    use crate::cmd::check::LspWarningKind;

    let mut covered = vec![false; edits.len()];
    let mut removed_declarations = Vec::new();
    let mut has_unused_removal = false;
    for target in targets {
        let warning = warnings.iter().find(|warning| {
            warning_matches_lsp_diagnostic(
                warning,
                target,
                validation.package_root,
                validation.focus_file,
                line_index,
            )
        })?;
        // Client diagnostic data is only a request. This exception derives
        // from fresh compiler-owned kinds and an exact union of current fixes.
        let diagnostic = super::diagnostics::warning_to_diagnostic(warning, line_index);
        let (fix, matched) = diagnostic_fixes(&diagnostic, Some(source))?
            .into_iter()
            .filter(|fix| fix.machine_applicable && !fix.scaffold)
            .find_map(|fix| {
                let mut matched = Vec::new();
                for edit in &fix.edits {
                    let index = edits.iter().enumerate().find_map(|(index, requested)| {
                        (!covered[index] && !matched.contains(&index) && edit == requested)
                            .then_some(index)
                    })?;
                    matched.push(index);
                }
                Some((fix, matched))
            })?;
        for index in matched {
            covered[index] = true;
        }
        match warning.kind {
            LspWarningKind::LocalBinding => {}
            LspWarningKind::UnusedImport
            | LspWarningKind::UnusedPrivateDeclaration
            | LspWarningKind::UnusedScopedDeclaration => {
                if fix.edits.iter().any(|edit| !edit.new_text.is_empty()) {
                    return None;
                }
                has_unused_removal = true;
                if warning.kind == LspWarningKind::UnusedPrivateDeclaration {
                    for edit in byte_edits(line_index, &fix.edits)? {
                        removed_declarations.push(crate::span::Span::new(
                            u32::try_from(edit.start).ok()?,
                            u32::try_from(edit.end).ok()?,
                        ));
                    }
                }
            }
        }
    }
    (has_unused_removal && covered.into_iter().all(|matched| matched))
        .then_some(removed_declarations)
}

fn rechecked_located_diagnostic(
    package_root: &Path,
    located: &crate::pass::resolve::LocatedError,
) -> RecheckedDiagnostic {
    let (span, message) = located.error.diag();
    RecheckedDiagnostic {
        file: absolute_diagnostic_path(package_root, &located.file_path),
        code: Some(located.error.code()),
        message: message.to_owned(),
        span,
    }
}

fn rechecked_warning(
    package_root: &Path,
    warning: &crate::cmd::check::LspWarning,
) -> RecheckedDiagnostic {
    RecheckedDiagnostic {
        file: absolute_diagnostic_path(package_root, &warning.file_path),
        code: Some(warning.kind.code()),
        message: warning.message.clone(),
        span: warning.span,
    }
}

fn located_matches_lsp_diagnostic(
    located: &crate::pass::resolve::LocatedError,
    diagnostic: &Diagnostic,
    package_root: &Path,
    focus_file: &Path,
    line_index: &LineIndex,
) -> bool {
    if !same_path(
        &absolute_diagnostic_path(package_root, &located.file_path),
        focus_file,
    ) {
        return false;
    }
    let (span, message) = located.error.diag();
    if message != diagnostic.message {
        return false;
    }
    // These producers have the same candidate facts in focused and full
    // analysis. Provider edits can change the allowed repair without changing
    // the diagnostic's message or span, including withdrawing every fix.
    if (matches!(located.error, crate::error::Error::Import(_))
        || located.error.diagnostic().requires_current_fixes())
        && super::diagnostics::fixes_data(located.error.diagnostic().fixes(), line_index).as_ref()
            != diagnostic.data.as_ref().and_then(|data| data.get("fixes"))
    {
        return false;
    }
    let range = line_index.to_range(span);
    diagnostic.range.start.line == range.start.line
        && diagnostic.range.start.character == range.start.character
        && diagnostic.range.end.line == range.end.line
        && diagnostic.range.end.character == range.end.character
        && has_problem_code(diagnostic, located.error.code())
}

fn has_problem_code(diagnostic: &Diagnostic, code: ProblemCode) -> bool {
    let severity = if code.is_warning() {
        DiagnosticSeverity::WARNING
    } else {
        DiagnosticSeverity::ERROR
    };
    diagnostic.severity == Some(severity)
        && diagnostic.source.as_deref() == Some(super::diagnostics::DIAG_SOURCE)
        && matches!(&diagnostic.code, Some(NumberOrString::String(keyword)) if keyword == code.keyword())
}

fn warning_matches_lsp_diagnostic(
    warning: &crate::cmd::check::LspWarning,
    diagnostic: &Diagnostic,
    package_root: &Path,
    focus_file: &Path,
    line_index: &LineIndex,
) -> bool {
    if !same_path(
        &absolute_diagnostic_path(package_root, &warning.file_path),
        focus_file,
    ) || !has_problem_code(diagnostic, warning.kind.code())
        || diagnostic.message != warning.message
    {
        return false;
    }
    let range = line_index.to_range(warning.span);
    diagnostic.range.start.line == range.start.line
        && diagnostic.range.start.character == range.start.character
        && diagnostic.range.end.line == range.end.line
        && diagnostic.range.end.character == range.end.character
}

fn absolute_diagnostic_path(package_root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_owned()
    } else {
        package_root.join(path)
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    matches!(
        (left.canonicalize(), right.canonicalize()),
        (Ok(left), Ok(right)) if left == right
    )
}

fn byte_edits(index: &LineIndex, edits: &[TextEdit]) -> Option<Vec<ByteEdit>> {
    let mut result = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = exact_byte_offset(index, edit.range.start)?;
        let end = exact_byte_offset(index, edit.range.end)?;
        if start > end {
            return None;
        }
        result.push(ByteEdit {
            start,
            end,
            replacement_len: edit.new_text.len(),
        });
    }
    result.sort_unstable_by_key(|edit| (edit.start, edit.end));
    if result.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return None;
    }
    Some(result)
}

fn map_unaffected_span(span: crate::span::Span, edits: &[ByteEdit]) -> Option<crate::span::Span> {
    let start = span.start as usize;
    let end = span.end as usize;
    let mut delta = 0_i64;
    for edit in edits {
        let overlaps = if edit.start == edit.end {
            start < edit.start && edit.start < end
        } else {
            start < edit.end && edit.start < end
        };
        if overlaps {
            return None;
        }
        if edit.end <= start {
            delta += edit.replacement_len as i64 - (edit.end - edit.start) as i64;
        }
    }
    let mapped_start = i64::from(span.start).checked_add(delta)?;
    let mapped_end = i64::from(span.end).checked_add(delta)?;
    Some(crate::span::Span::new(
        u32::try_from(mapped_start).ok()?,
        u32::try_from(mapped_end).ok()?,
    ))
}

fn map_repaired_unaffected_span(
    span: crate::span::Span,
    edits: &[ByteEdit],
) -> Option<crate::span::Span> {
    let start = i64::from(span.start);
    let end = i64::from(span.end);
    let mut delta = 0_i64;
    for edit in edits {
        let repaired_start = i64::try_from(edit.start).ok()?.checked_add(delta)?;
        let repaired_end = repaired_start.checked_add(i64::try_from(edit.replacement_len).ok()?)?;
        let overlaps = if repaired_start == repaired_end {
            start < repaired_start && repaired_start < end
        } else {
            start < repaired_end && repaired_start < end
        };
        if overlaps {
            return None;
        }
        if repaired_end <= start {
            delta = delta.checked_add(
                i64::try_from(edit.replacement_len).ok()?
                    - i64::try_from(edit.end.checked_sub(edit.start)?).ok()?,
            )?;
        }
    }
    Some(crate::span::Span::new(
        u32::try_from(start.checked_sub(delta)?).ok()?,
        u32::try_from(end.checked_sub(delta)?).ok()?,
    ))
}

fn spans_overlap(left: crate::span::Span, right: crate::span::Span) -> bool {
    left.start < right.end && right.start < left.end
}

fn apply_text_edits(source: &str, edits: &[TextEdit]) -> Option<String> {
    let index = LineIndex::new(source);
    let mut byte_edits = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = exact_byte_offset(&index, edit.range.start)?;
        let end = exact_byte_offset(&index, edit.range.end)?;
        if start > end {
            return None;
        }
        byte_edits.push((start, end, edit.new_text.as_str()));
    }
    byte_edits.sort_unstable_by_key(|(start, end, _)| (*start, *end));
    if byte_edits.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return None;
    }
    let mut repaired = source.to_owned();
    for (start, end, replacement) in byte_edits.into_iter().rev() {
        repaired.replace_range(start..end, replacement);
    }
    Some(repaired)
}

fn exact_byte_offset(index: &LineIndex, position: Position) -> Option<usize> {
    let lsp_position = LspPosition {
        line: position.line,
        character: position.character,
    };
    let offset = index.position_to_offset(lsp_position);
    (index.to_position(offset) == lsp_position).then_some(offset as usize)
}

fn matching_name_span(index: &LineIndex, range: Range, name: &str) -> Option<Span> {
    let start = exact_byte_offset(index, range.start)?;
    let end = exact_byte_offset(index, range.end)?;
    (index.source().get(start..end) == Some(name)).then_some(Span::new(start as u32, end as u32))
}

enum ImportStyle {
    Qualified,
    Selective,
}

fn import_style(module: &Module, alias: &str, name: &str) -> Option<ImportStyle> {
    use crate::scope_walk::module_binds;
    if !module_binds(module, alias) {
        Some(ImportStyle::Qualified)
    } else if !module_binds(module, name) {
        Some(ImportStyle::Selective)
    } else {
        None
    }
}

fn dependencies<P: crate::ast::Phase>(module: &Module<P>) -> Vec<String> {
    module
        .imports
        .iter()
        .filter_map(crate::ast::Import::target_module)
        .collect()
}

/// Adding consumer → provider creates a cycle exactly when the provider
/// already reaches the consumer. Check the candidate snapshot at offer
/// time and follow the current files and overlays again at resolution.
fn can_import(
    consumer: &str,
    mut pending: Vec<String>,
    mut lookup: impl FnMut(&str) -> Option<Vec<String>>,
) -> bool {
    let mut seen = std::collections::HashSet::new();
    while let Some(path) = pending.pop() {
        if path == consumer {
            return false;
        }
        if seen.contains(&path) {
            continue;
        }
        let Some(next) = lookup(&path) else {
            return false;
        };
        seen.insert(path);
        pending.extend(next);
    }
    true
}

fn auto_import_actions(
    uri: &Uri,
    diagnostic: &Diagnostic,
    name: &str,
    (source, source_digest): (&str, &str),
    module: &Module<Surface>,
    analysis: Option<&LspAnalysis>,
    document_version: Option<i32>,
) -> Vec<CodeActionOrCommand> {
    let Some(analysis) = analysis else {
        return Vec::new();
    };
    if import_insert_range(module, source).is_none() {
        return Vec::new();
    }
    let current_path = module.path.segments.join("/");
    let package = &analysis.root_package_lowered;
    let mut candidates = package
        .modules()
        .filter_map(|(path, entry)| {
            if path == current_path {
                return None;
            }
            let kind = exported_selector_kind(&entry.module, name, &module.path)?;
            let alias = path.rsplit('/').next()?;
            let style = import_style(module, alias, name)?;
            can_import(&current_path, dependencies(&entry.module), |dep| {
                package.module(dep).map(|entry| dependencies(&entry.module))
            })
            .then_some((path, kind, style))
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(path, ..)| (path.matches('/').count(), *path));
    let is_unique = candidates.len() == 1;
    let mut actions = Vec::with_capacity(candidates.len());
    for (candidate, selector_kind, style) in candidates {
        let alias = candidate.rsplit('/').next().unwrap_or(candidate);
        let title = match style {
            ImportStyle::Selective => format!("Import `{name}` from `{candidate}`"),
            ImportStyle::Qualified => format!("Import `{candidate}` as `{alias}`"),
        };
        actions.push(CodeActionOrCommand::CodeAction(CodeAction {
            title,
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: Some(vec![diagnostic.clone()]),
            is_preferred: Some(is_unique),
            data: Some(serde_json::json!({
                "kind": "autoImport",
                "uri": uri.as_str(),
                "name": name,
                "modulePath": candidate,
                "selectorKind": selector_kind,
                "diagnosticRange": diagnostic.range,
                "documentVersion": document_version,
                "sourceDigest": source_digest,
            })),
            ..Default::default()
        }));
    }
    actions
}

fn add_stub_action(
    actions: &mut Vec<CodeActionOrCommand>,
    uri: &Uri,
    diagnostic: &Diagnostic,
    name: &str,
    source_digest: &str,
    document_version: Option<i32>,
) {
    actions.push(CodeActionOrCommand::CodeAction(CodeAction {
        title: format!("Create function `{name}` with placeholder types"),
        kind: Some(CodeActionKind::QUICKFIX),
        diagnostics: Some(vec![diagnostic.clone()]),
        is_preferred: Some(false),
        data: Some(serde_json::json!({
            "kind": "addStub",
            "uri": uri.as_str(),
            "name": name,
            "diagnosticRange": diagnostic.range,
            "documentVersion": document_version,
            "sourceDigest": source_digest,
        })),
        ..Default::default()
    }));
}

// A client can reopen a different document at the same URI and version.
// Derive lazy edits only from the text on which the action was offered.
fn current_consumer(
    data: &serde_json::Value,
    state: &super::state::ServerState,
) -> Option<(Uri, Module<Surface>, String)> {
    let uri = Uri::from_str_lossy(data.get("uri")?.as_str()?)?;
    let source_digest = data.get("sourceDigest")?.as_str()?;
    let document = state.document(&uri);
    if document.map(super::state::OpenDocument::version) != document_version(data) {
        return None;
    }
    let source = if let Some(document) = document {
        document.text().to_owned()
    } else {
        std::fs::read_to_string(super::util::uri_to_path(&uri)?).ok()?
    };
    if blake3::hash(source.as_bytes()).to_hex().as_str() != source_digest {
        return None;
    }
    match super::request_syntax_module_direct(&uri, source) {
        super::RequestSyntaxModule::Contextual { module, source }
        | super::RequestSyntaxModule::AuthenticatedLazy { module, source } => {
            Some((uri, module, source))
        }
        _ => None,
    }
}

fn resolve_auto_import(
    data: &serde_json::Value,
    state: &super::state::ServerState,
    workspace_root: Option<&Path>,
) -> Option<lsp_types::WorkspaceEdit> {
    let (uri, module, source) = current_consumer(data, state)?;
    let path = state.request_path(&uri)?;
    let name = data.get("name")?.as_str()?;
    let module_path = data.get("modulePath")?.as_str()?;
    let selector_kind = data.get("selectorKind")?.as_str()?;
    let diagnostic_range =
        serde_json::from_value::<Range>(data.get("diagnosticRange")?.clone()).ok()?;
    matching_name_span(&LineIndex::new(&source), diagnostic_range, name)?;
    let consumer = module.path.segments.join("/");
    if consumer == module_path {
        return None;
    }
    let provider =
        super::completion::current_provider_module(state, &path, workspace_root, module_path)?;
    if exported_selector_kind(&provider, name, &module.path) != Some(selector_kind) {
        return None;
    }
    let alias = module_path.rsplit('/').next()?;
    if !can_import(&consumer, dependencies(&provider), |dep| {
        super::completion::current_provider_module(state, &path, workspace_root, dep)
            .map(|module| dependencies(&module))
    }) {
        return None;
    }
    let insert_range = import_insert_range(&module, &source)?;
    let mut edits = Vec::new();
    if let ImportStyle::Selective = import_style(&module, alias, name)? {
        edits.push(TextEdit {
            range: insert_range,
            new_text: format!("\nimport {module_path} {{{selector_kind} {name}}}"),
        });
    } else {
        edits.push(TextEdit {
            range: insert_range,
            new_text: format!("\nimport {module_path} as {alias};"),
        });
        edits.push(TextEdit {
            range: diagnostic_range,
            new_text: format!("{alias}.{name}"),
        });
    }
    let versions = document_versions(&uri, document_version(data));
    Some(workspace_edit_from_changes(
        HashMap::from([(uri, edits)]),
        versions.as_ref(),
    ))
}

struct StubLocation {
    caller: usize,
    arity: usize,
}

// Offer and resolve use the same syntax and scope checks. A later declaration
// cannot satisfy this call, but still reserves the name in this module.
fn stub_location(module: &Module<Surface>, name: &str, span: Span) -> Option<StubLocation> {
    if !crate::naming::is_value_name(name) {
        return None;
    }
    let arity = super::signature_help::direct_call_arity(module, name, span)?;
    if crate::scope_walk::module_binds(module, name)
        || crate::scope_walk::in_scope_candidates(module, span.start)
            .iter()
            .any(|c| c.label == name)
        || module
            .items
            .iter()
            .any(|item| matches!(item,Item::Equiv(claim,_) if claim.name == name))
    {
        return None;
    }
    let caller = module
        .items
        .iter()
        .position(|item| item.span().start <= span.start && span.end <= item.span().end)?;
    Some(StubLocation { caller, arity })
}

fn resolve_add_stub(
    data: &serde_json::Value,
    state: &super::state::ServerState,
) -> Option<lsp_types::WorkspaceEdit> {
    let (uri, module, source) = current_consumer(data, state)?;
    let name = data.get("name")?.as_str()?;
    let range = serde_json::from_value::<Range>(data.get("diagnosticRange")?.clone()).ok()?;
    let index = LineIndex::new(&source);
    let span = matching_name_span(&index, range, name)?;
    let StubLocation { caller, arity } = stub_location(&module, name, span)?;
    let params = (0..arity)
        .map(|i| format!("_arg{i}: ."))
        .collect::<Vec<_>>()
        .join(", ");
    // Item spans may start at `fn`, after visibility and purity. Find the
    // first token after the preceding declaration, including any modifiers.
    // A doc comment can start on the previous declaration's last line.
    use crate::pass::lexer::{TokenKind, Trivia};
    let start = module.items[..caller]
        .last()
        .map(|item| item.span().end)
        .or_else(|| module.imports.last().map(|import| import.span.end))
        .unwrap_or(module.path.span.end) as usize;
    let item = source.get(start..module.items[caller].span().end as usize)?;
    let tokens = crate::pass::lexer::lex(item).ok()?;
    let first = tokens
        .iter()
        .find(|token| !matches!(token.kind, TokenKind::Semicolon))?;
    let leading = first
        .leading_trivia
        .iter()
        .find_map(|t| match t {
            Trivia::DocCommentLine { span, .. } => Some(span.start),
            _ => None,
        })
        .unwrap_or(first.span.start);
    let caller = start + leading as usize;
    let prefix = source.get(..caller)?;
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let line = prefix.rfind('\n').map_or(0, |end| end + 1);
    let (offset, before) = if prefix[line..].trim().is_empty() {
        let mut offset = line;
        for comment in prefix[..line].split_inclusive('\n').rev() {
            if !comment.trim_start().starts_with("//") {
                break;
            }
            offset -= comment.len();
        }
        (offset, "")
    } else {
        (caller, newline)
    };
    let pos = index.to_position(offset as u32);
    let position = Position::new(pos.line, pos.character);
    let edit = TextEdit {
        range: Range::new(position, position),
        new_text: format!("{before}pure fn {name}({params}) {{ () }}{newline}{newline}"),
    };
    let versions = document_versions(&uri, document_version(data));
    Some(workspace_edit_from_changes(
        HashMap::from([(uri, vec![edit])]),
        versions.as_ref(),
    ))
}

fn document_version(data: &serde_json::Value) -> Option<i32> {
    data.get("documentVersion")
        .and_then(serde_json::Value::as_i64)
        .and_then(|version| i32::try_from(version).ok())
}

fn document_versions(uri: &Uri, version: Option<i32>) -> Option<BTreeMap<Uri, i32>> {
    version.map(|version| BTreeMap::from([(uri.clone(), version)]))
}

struct EagerFix {
    title: String,
    edits: Vec<TextEdit>,
    machine_applicable: bool,
    scaffold: bool,
    follow_on_reanalysis_outside: Option<Range>,
}

fn diagnostic_fixes(diagnostic: &Diagnostic, source: Option<&str>) -> Option<Vec<EagerFix>> {
    let fixes = diagnostic.data.as_ref()?.get("fixes")?.as_array()?;
    let result = fixes
        .iter()
        .filter_map(|fix| {
            let title = fix.get("title")?.as_str()?.to_owned();
            let applicability = fix
                .get("applicability")
                .and_then(|v| v.as_str())
                .unwrap_or("maybeIncorrect");
            let follow_on_reanalysis_outside = fix
                .get("followOnReanalysisOutside")
                .and_then(|range| serde_json::from_value(range.clone()).ok());
            let edits = fix
                .get("edits")?
                .as_array()?
                .iter()
                .map(|edit| {
                    let range = serde_json::from_value(edit.get("range")?.clone()).ok()?;
                    let new_text = if let Some(replacement) =
                        edit.get("replacement").and_then(serde_json::Value::as_str)
                    {
                        replacement.to_owned()
                    } else {
                        materialize_replacement_parts(edit, source?)?
                    };
                    Some(TextEdit { range, new_text })
                })
                .collect::<Option<Vec<_>>>()?;
            (!edits.is_empty()).then_some(EagerFix {
                title,
                edits,
                machine_applicable: applicability == "machineApplicable",
                scaffold: fix
                    .get("scaffold")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                follow_on_reanalysis_outside,
            })
        })
        .collect::<Vec<_>>();
    (!result.is_empty()).then_some(result)
}

fn scaffold_is_current(
    source: &str,
    fix: &EagerFix,
    validation: FixValidationContext<'_>,
    target: &Diagnostic,
) -> bool {
    if fix.machine_applicable {
        return false;
    }
    let Some(repaired) = apply_text_edits(source, &fix.edits) else {
        return false;
    };
    if crate::pass::parser::parse_module_file(&repaired).is_err() {
        return false;
    }
    let Err(failure) = crate::cmd::check::analyze_module_at_with_overlay_lsp(
        validation.package_root,
        validation.overlay,
        validation.focus_file,
    ) else {
        return false;
    };
    let index = LineIndex::new(source);
    failure.errors.iter().any(|located| {
        located_matches_lsp_diagnostic(
            located,
            target,
            validation.package_root,
            validation.focus_file,
            &index,
        ) && located.error.diagnostic().fixes().iter().any(|actual| {
            actual.scaffold
                && actual.title == fix.title
                && actual.edits.len() == fix.edits.len()
                && actual
                    .edits
                    .iter()
                    .zip(&fix.edits)
                    .all(|(actual, requested)| {
                        actual.file.is_none()
                            && actual.replacement_parts.is_empty()
                            && actual.replacement == requested.new_text
                            && exact_byte_offset(&index, requested.range.start)
                                == Some(actual.span.start as usize)
                            && exact_byte_offset(&index, requested.range.end)
                                == Some(actual.span.end as usize)
                    })
        })
    })
}

fn materialize_replacement_parts(edit: &serde_json::Value, source: &str) -> Option<String> {
    let index = LineIndex::new(source);
    if let Some(guards) = edit.get("requiredWhitespace") {
        for guard in guards.as_array()? {
            let range: Range = serde_json::from_value(guard.clone()).ok()?;
            let start = exact_byte_offset(&index, range.start)?;
            let end = exact_byte_offset(&index, range.end)?;
            if start > end || !source.get(start..end)?.chars().all(char::is_whitespace) {
                return None;
            }
        }
    }
    let parts = edit.get("replacementParts")?.as_array()?;
    let mut replacement = String::new();
    for part in parts {
        if let Some(text) = part.get("text").and_then(serde_json::Value::as_str) {
            replacement.push_str(text);
            continue;
        }
        let range: Range = serde_json::from_value(part.get("sourceRange")?.clone()).ok()?;
        let start = exact_byte_offset(&index, range.start)?;
        let end = exact_byte_offset(&index, range.end)?;
        if start > end {
            return None;
        }
        replacement.push_str(source.get(start..end)?);
    }
    Some(replacement)
}

fn unresolved_name(diagnostic: &Diagnostic) -> Option<(&str, &str)> {
    let data = diagnostic.data.as_ref()?;
    Some((
        data.get("unresolvedName")?.as_str()?,
        data.get("sourceDigest")?.as_str()?,
    ))
}

fn exported_selector_kind<P: crate::ast::Phase>(
    module: &Module<P>,
    name: &str,
    importer: &crate::ast::ModulePath,
) -> Option<&'static str> {
    let mut kind = None;
    for item in &module.items {
        crate::pass::resolve::for_each_item_declaration(item, |declaration| {
            if declaration.fn_def().is_some_and(|d| {
                d.name == name && crate::pass::resolve::is_visible(&d.vis, importer)
            }) || declaration.host_fn().is_some_and(|h| h.name == name)
            {
                kind = Some("fn");
            } else if declaration.newtype().is_some_and(|n| {
                n.name == name && crate::pass::resolve::is_visible(&n.vis, importer)
            }) {
                kind = Some("type");
            }
        });
    }
    kind
}

fn import_insert_range(module: &Module<Surface>, source: &str) -> Option<Range> {
    let offset = if let Some(import_) = module.imports.last() {
        import_.span.end
    } else {
        // The path span excludes `;`; inspect only header trivia and its delimiter.
        let header_end = module
            .items
            .first()
            .map_or(module.meta.span.end, |item| item.span().start);
        let header = source.get(module.path.span.end as usize..header_end as usize)?;
        let tokens = crate::pass::lexer::lex(header).ok()?;
        let token = tokens.first()?;
        if !matches!(token.kind, crate::pass::lexer::TokenKind::Semicolon) {
            return None;
        }
        module.path.span.end + token.span.end
    };
    let index = LineIndex::new(source);
    let pos = index.to_position(offset);
    Some(Range {
        start: Position {
            line: pos.line,
            character: pos.character,
        },
        end: Position {
            line: pos.line,
            character: pos.character,
        },
    })
}

trait UriFromLossy {
    fn from_str_lossy(s: &str) -> Option<Self>
    where
        Self: Sized;
}

impl UriFromLossy for Uri {
    fn from_str_lossy(s: &str) -> Option<Self> {
        s.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{CodeActionContext, TextDocumentIdentifier};
    use std::str::FromStr;

    #[test]
    fn unused_removal_authentication_requires_exact_compiler_owned_edits() {
        use crate::cmd::check::{LspWarning, LspWarningKind};
        use crate::error::{Fix, FixEdit};
        use crate::span::Span;

        let source = "fn dead() { () }\nfn live() { () }\n";
        let index = LineIndex::new(source);
        let overlay = SourceOverlay::default();
        let root = Path::new("workspace");
        let file = root.join("main.kio");
        let validation = FixValidationContext {
            package_root: root,
            focus_file: &file,
            overlay: &overlay,
        };
        let mut warning = LspWarning {
            documentation_link: None,
            kind: LspWarningKind::UnusedPrivateDeclaration,
            declaration: Some("dead".to_owned()),
            file_path: PathBuf::from("main.kio"),
            span: Span::new(3, 7),
            message: "unused private function `dead`".to_owned(),
            fixes: vec![Fix::machine_applicable(
                "Remove transitively unused private function",
                vec![FixEdit::new(Span::new(0, 17), "")],
            )],
        };
        let mut target = super::super::diagnostics::warning_to_diagnostic(&warning, &index);
        let edits = diagnostic_fixes(&target, Some(source))
            .unwrap()
            .remove(0)
            .edits;
        let authenticate = |warning: &LspWarning, target: &Diagnostic, edits: &[TextEdit]| {
            authenticated_unused_removals(
                source,
                edits,
                std::slice::from_ref(warning),
                std::slice::from_ref(target),
                validation,
                &index,
            )
        };
        assert_eq!(
            authenticate(&warning, &target, &edits),
            Some(vec![Span::new(0, 17)])
        );

        let mut wider = edits.clone();
        wider[0].range.end = Position::new(2, 0);
        target.data.as_mut().unwrap()["unusedRemoval"] = serde_json::json!(true);
        assert_eq!(authenticate(&warning, &target, &wider), None);
        let mut replacement = edits.clone();
        replacement[0].new_text = "fn replacement() { () }\n".to_owned();
        assert_eq!(authenticate(&warning, &target, &replacement), None);
        let mut extra = edits.clone();
        extra.push(TextEdit {
            range: Range::new(Position::new(1, 0), Position::new(2, 0)),
            new_text: String::new(),
        });
        assert_eq!(authenticate(&warning, &target, &extra), None);

        warning.kind = LspWarningKind::LocalBinding;
        target = super::super::diagnostics::warning_to_diagnostic(&warning, &index);
        assert_eq!(authenticate(&warning, &target, &edits), None);
        warning.kind = LspWarningKind::UnusedImport;
        assert_eq!(authenticate(&warning, &target, &edits), None);
        target = super::super::diagnostics::warning_to_diagnostic(&warning, &index);
        assert_eq!(authenticate(&warning, &target, &edits), Some(Vec::new()));
        warning.fixes.clear();
        assert_eq!(authenticate(&warning, &target, &edits), None);
    }

    #[test]
    fn auto_import_insertion_preserves_header_and_import_boundaries() {
        for marked in [
            "mod main;|",
            "mod main \t;|\nfn f() -> . { () }\n",
            "mod main // header ; stays a comment\r\n;|\r\nfn f() -> . { () }\r\n",
            "mod main;|fn f() -> . { () }\n",
            "mod main;\nimport existing as e;|\nfn f() -> . { () }\n",
            "mod main;\nimport existing as e // import ; comment\r\n;|fn f() -> . { () }\n",
        ] {
            let (prefix, suffix) = marked.split_once('|').unwrap();
            let source = format!("{prefix}{suffix}");
            let module = crate::pass::parser::parse_module_file(&source)
                .unwrap()
                .module;
            let range = import_insert_range(&module, &source).expect("parsed insertion boundary");
            assert_eq!(range.start, range.end);
            assert_eq!(
                exact_byte_offset(&LineIndex::new(&source), range.start),
                Some(prefix.len()),
                "{marked}"
            );
            let edited = apply_text_edits(
                &source,
                &[TextEdit {
                    range,
                    new_text: "\nimport added as a;".to_owned(),
                }],
            )
            .unwrap();
            assert!(
                crate::pass::parser::parse_module_file(&edited).is_ok(),
                "{edited}"
            );
        }
    }

    #[test]
    fn auto_import_insertion_withholds_invalid_header_locations() {
        let module = crate::pass::parser::parse_module_file("mod main;\nfn f() -> . { () }\n")
            .unwrap()
            .module;
        for source in [
            "mod main \nfn f() -> . { () }\n",
            "mod main\"\nfn f() -> . { () }\n",
            "mod main",
        ] {
            assert_eq!(import_insert_range(&module, source), None, "{source}");
        }
    }

    #[test]
    fn comptime_literal_import_action_rechecks_and_rejects_stale_diagnostics() {
        let root = crate::lsp::util::test_file_path("/workspace/comptime-literal-action");
        let file = root.join("app/main.kio");
        let provider = "mod provider; import __comptime__; pub type Proof = __Comptime__; pub type Flag = Comptime_bool;";
        let source = "mod app/main; import provider {type Proof; type Flag} fn run(ct: Proof) -> Flag { __.t__(ct) }";
        let files = BTreeMap::from([
            (
                root.join("proof.pkg.kio"),
                "pkg proof; bridge { app/main; }".to_owned(),
            ),
            (root.join("provider.kio"), provider.to_owned()),
            (file.clone(), source.to_owned()),
        ]);
        let overlay = SourceOverlay::complete(root.clone(), files);
        let failure = crate::cmd::check::analyze_module_at_with_overlay_lsp(&root, &overlay, &file)
            .expect_err("missing import must be diagnosed");
        let located = failure
            .errors
            .iter()
            .find(|located| {
                located
                    .error
                    .diag()
                    .1
                    .contains("compile-time literal construction requires")
            })
            .unwrap_or_else(|| panic!("missing literal diagnostic: {:?}", failure.errors));
        let uri = crate::lsp::util::test_file_uri(&file);
        let diagnostic =
            super::super::diagnostics::locate_to_diagnostic(located, &LineIndex::new(source), &uri);
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: diagnostic.range,
            context: CodeActionContext {
                diagnostics: vec![diagnostic],
                ..CodeActionContext::default()
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        let validation = FixValidationContext {
            package_root: &root,
            focus_file: &file,
            overlay: &overlay,
        };
        let actions = handle_code_action(
            params.clone(),
            Some(source),
            None,
            None,
            None,
            None,
            Some(validation),
        )
        .expect("code actions");
        let action = actions
            .iter()
            .find_map(|action| match action {
                CodeActionOrCommand::CodeAction(action)
                    if action.title == "Import compile-time APIs" =>
                {
                    Some(action)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing import action: {actions:?}"));
        let edits = action
            .edit
            .as_ref()
            .and_then(|edit| edit.changes.as_ref())
            .and_then(|changes| changes.get(&uri))
            .expect("source edits");
        let repaired = apply_text_edits(source, edits).expect("applicable edits");
        assert!(repaired.contains("import __comptime__;"), "{repaired}");
        let mut repaired_overlay = overlay.clone();
        repaired_overlay.insert(file.clone(), repaired);
        crate::cmd::check::analyze_module_at_with_overlay_lsp(&root, &repaired_overlay, &file)
            .expect("the applied action rechecks");
        let stale = source.replace("__.t__", "__.f__");
        let mut stale_overlay = overlay.clone();
        stale_overlay.insert(file.clone(), stale.clone());
        let stale_validation = FixValidationContext {
            package_root: &root,
            focus_file: &file,
            overlay: &stale_overlay,
        };
        let mut stale_params = params;
        stale_params.context.diagnostics[0].data.as_mut().unwrap()["kioDocumentVersion"] =
            serde_json::json!(4);
        let stale_actions = handle_code_action(
            stale_params,
            Some(&stale),
            None,
            None,
            None,
            Some(5),
            Some(stale_validation),
        )
        .expect("stale response");
        assert!(!stale_actions.iter().any(|action| matches!(action, CodeActionOrCommand::CodeAction(action) if action.title == "Import compile-time APIs")));

        let commented = source.replace("mod app/main;", "mod app/main // header\n;");
        let mut commented_overlay = overlay.clone();
        commented_overlay.insert(file.clone(), commented.clone());
        let failure =
            crate::cmd::check::analyze_module_at_with_overlay_lsp(&root, &commented_overlay, &file)
                .expect_err("missing import remains diagnosed");
        let located = failure
            .errors
            .iter()
            .find(|located| {
                located
                    .error
                    .diag()
                    .1
                    .contains("compile-time literal construction requires")
            })
            .expect("literal diagnostic with header comment");
        let diagnostic = super::super::diagnostics::locate_to_diagnostic(
            located,
            &LineIndex::new(&commented),
            &uri,
        );
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri },
            range: diagnostic.range,
            context: CodeActionContext {
                diagnostics: vec![diagnostic],
                ..CodeActionContext::default()
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        let validation = FixValidationContext {
            package_root: &root,
            focus_file: &file,
            overlay: &commented_overlay,
        };
        let actions = handle_code_action(
            params,
            Some(&commented),
            None,
            None,
            None,
            None,
            Some(validation),
        )
        .expect("commented response");
        assert!(!actions.iter().any(|action| matches!(action, CodeActionOrCommand::CodeAction(action) if action.title == "Import compile-time APIs")), "header comment ownership must remain intact");
    }

    #[test]
    fn eager_fixes_do_not_require_a_parsed_syntax_context() {
        let uri = Uri::from_str("file:///workspace/a/b/c.kio").expect("file URI");
        let range = Range::default();
        let diagnostic = Diagnostic {
            range,
            message: "replace this".to_owned(),
            data: Some(serde_json::json!({
                "fixes": [{
                    "title": "Replace it",
                    "applicability": "machineApplicable",
                    "edits": [{ "range": range, "replacement": "fixed" }]
                }]
            })),
            ..Diagnostic::default()
        };
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri },
            range,
            context: CodeActionContext {
                diagnostics: vec![diagnostic],
                ..CodeActionContext::default()
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };

        let actions =
            handle_code_action(params, None, None, None, None, None, None).expect("code actions");
        assert_eq!(actions.len(), 1);
        let CodeActionOrCommand::CodeAction(action) = &actions[0] else {
            panic!("expected eager code action");
        };
        assert_eq!(action.title, "Replace it");
        assert!(action.edit.is_some());
    }

    #[test]
    fn eager_fixes_are_withheld_for_a_stale_document_version() {
        let uri = Uri::from_str("file:///workspace/a/b/c.kio").expect("file URI");
        let range = Range::default();
        let diagnostic = Diagnostic {
            range,
            message: "replace this".to_owned(),
            data: Some(serde_json::json!({
                "kioDocumentVersion": 4,
                "fixes": [{
                    "title": "Replace it",
                    "applicability": "machineApplicable",
                    "edits": [{ "range": range, "replacement": "fixed" }]
                }]
            })),
            ..Diagnostic::default()
        };
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri },
            range,
            context: CodeActionContext {
                diagnostics: vec![diagnostic],
                ..CodeActionContext::default()
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };

        let actions = handle_code_action(params, None, None, None, None, Some(5), None)
            .expect("code actions are a concrete empty response");
        assert!(actions.is_empty());
    }

    #[test]
    fn source_fix_all_requests_do_not_include_quickfix_actions() {
        let uri = Uri::from_str("file:///workspace/a/b/c.kio").expect("file URI");
        let range = Range::default();
        let diagnostic = Diagnostic {
            range,
            message: "replace this".to_owned(),
            data: Some(serde_json::json!({
                "fixes": [{
                    "title": "Replace it",
                    "applicability": "machineApplicable",
                    "edits": [{ "range": range, "replacement": "fixed" }]
                }]
            })),
            ..Diagnostic::default()
        };
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri },
            range,
            context: CodeActionContext {
                diagnostics: vec![diagnostic],
                only: Some(vec![CodeActionKind::SOURCE_FIX_ALL]),
                ..CodeActionContext::default()
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };

        let actions = handle_code_action(params, None, None, None, None, None, None)
            .expect("code actions are a concrete empty response");
        assert!(actions.is_empty());
    }

    #[test]
    fn source_slice_fix_materializes_exact_authenticated_text() {
        let source = "type User = Dependency;\ntype Dependency = .;";
        let edit = serde_json::json!({
            "replacementParts": [
                { "sourceRange": {
                    "start": { "line": 1, "character": 0 },
                    "end": { "line": 1, "character": 20 }
                }},
                { "text": "\n" },
                { "sourceRange": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 23 }
                }}
            ],
            "requiredWhitespace": []
        });

        assert_eq!(
            materialize_replacement_parts(&edit, source).as_deref(),
            Some("type Dependency = .;\ntype User = Dependency;")
        );
    }

    #[test]
    fn source_slice_fix_is_withheld_when_a_guard_owns_a_comment() {
        let source = "type A = .;\n// keep with B\ntype B = A;";
        let edit = serde_json::json!({
            "replacementParts": [{ "text": "replacement" }],
            "requiredWhitespace": [{
                "start": { "line": 0, "character": 11 },
                "end": { "line": 2, "character": 0 }
            }]
        });

        assert!(materialize_replacement_parts(&edit, source).is_none());
    }
}
