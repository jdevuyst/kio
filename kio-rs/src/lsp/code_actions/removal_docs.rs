//! Check the surviving Kiodoc attachments of an authenticated unused removal.
//! Imports and removable private declarations affect only the edited module.

use super::{
    ByteEdit, FixCheck, FixValidationContext, RecheckedDiagnostic, absolute_diagnostic_path,
    map_unaffected_span, rechecked_located_diagnostic, same_path,
};
use crate::doc_markup::{generated::DirectiveKeyword, parse, refs};
use crate::kiodoc::doc_comments::{self, DocCommentSnippet};
use crate::package_collection::SourceOverlay;
use crate::span::Span;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

#[derive(Default)]
pub(super) struct RemovalDocChecks<'s> {
    single_edits: HashMap<Vec<(lsp_types::Range, String)>, FixCheck>,
    original: OnceCell<Option<CheckedDocs<'s>>>,
    original_examples: HashMap<usize, CheckedExample>,
}

struct CheckedExample {
    exit: crate::exit_code::ExitCode,
    diagnostics: Vec<RecheckedDiagnostic>,
}

struct CheckedDocs<'s> {
    comments: HashMap<Span, CheckedComment>,
    examples: Vec<DocCommentSnippet<&'s str>>,
}

struct CheckedComment {
    owner: String,
    terms: Vec<(String, refs::ModuleRefTarget)>,
    examples: Range<usize>,
}

impl<'s> CheckedDocs<'s> {
    fn read(path: &Path, source: &'s str) -> Option<Self> {
        let mut comments = HashMap::new();
        let mut examples = Vec::new();
        let module = crate::pass::parser::parse(source).ok()?;
        let module_name = module.path.segments.join("/");
        let scope = OnceCell::new();
        for (owner, doc) in doc_comments::attached_comments(&module) {
            if !doc
                .lines
                .iter()
                .any(|line| line.contains("[`") || line.contains('@'))
            {
                continue;
            }
            let body = doc.lines.join("\n");
            let mut terms = Vec::new();
            if body.contains("[`") {
                let scope = scope.get_or_init(|| refs::module_scope_from_surface(&module));
                let overrides = refs::collect_ref_overrides(&body);
                let prose = parse::blank_fences(&body);
                let mut record = |term: String| {
                    if !overrides.contains(&term)
                        && let Some(target) = refs::module_ref_target(&term, scope)
                        && target != refs::ModuleRefTarget::External
                    {
                        terms.push((term, target));
                    }
                };
                for link in refs::scan_refs(&prose) {
                    record(link.name);
                }
                for directive in crate::kiodoc::directives::scan_directives(&prose).0 {
                    if directive.keyword != DirectiveKeyword::Type
                        || crate::kiodoc::refs::type_level_kind_in_module(&directive.term, scope)
                            .is_none()
                    {
                        record(directive.term);
                    }
                }
            }
            let start = examples.len();
            if body.contains('@') {
                doc_comments::extract_from_doc(
                    path,
                    source,
                    &module_name,
                    owner,
                    doc,
                    &mut examples,
                    &mut Vec::new(),
                );
            }
            let range = start..examples.len();
            if !terms.is_empty() || !range.is_empty() {
                comments.insert(
                    doc.span,
                    CheckedComment {
                        owner: owner.to_owned(),
                        terms,
                        examples: range,
                    },
                );
            }
        }
        Some(Self { comments, examples })
    }
}

pub(super) fn may_have_checked_docs(source: &str) -> bool {
    source.contains("///") && (source.contains('@') || source.contains("[`"))
}

impl<'s> RemovalDocChecks<'s> {
    /// A quick fix and a Fix All fallback can ask about the very same repair.
    /// A newly added edit can remove the documenting owner, so only an exact
    /// match against a previously authenticated edit set reuses the result.
    pub(super) fn check_single_edit_set(
        &mut self,
        edits: &[lsp_types::TextEdit],
        check: impl FnOnce(&mut Self) -> FixCheck,
    ) -> FixCheck {
        let key: Vec<_> = edits
            .iter()
            .map(|edit| (edit.range, edit.new_text.clone()))
            .collect();
        if let Some(&result) = self.single_edits.get(&key) {
            return result;
        }
        let result = check(self);
        self.single_edits.insert(key, result);
        result
    }

    pub(super) fn check(
        &mut self,
        source: &'s str,
        repaired: &str,
        validation: FixValidationContext<'_>,
        overlay: &SourceOverlay,
        edits: &[ByteEdit],
        removed: &[Span],
    ) -> FixCheck {
        let Some(before) = self
            .original
            .get_or_init(|| CheckedDocs::read(validation.focus_file, source))
        else {
            return FixCheck::Invalid;
        };
        if before.comments.is_empty() {
            return FixCheck::Valid;
        }
        let Some(after) = CheckedDocs::read(validation.focus_file, repaired) else {
            return FixCheck::Invalid;
        };
        let mut examples = Vec::new();
        for (span, comment) in &before.comments {
            if removed
                .iter()
                .any(|deletion| deletion.start <= span.start && span.end <= deletion.end)
            {
                continue;
            }
            let Some(revised) =
                map_unaffected_span(*span, edits).and_then(|span| after.comments.get(&span))
            else {
                return FixCheck::ChangesDocs(*span);
            };
            if comment.owner != revised.owner
                || comment
                    .terms
                    .iter()
                    .any(|term| !revised.terms.contains(term))
                || comment.examples.len() != revised.examples.len()
            {
                return FixCheck::ChangesDocs(*span);
            }
            examples.extend(
                comment
                    .examples
                    .clone()
                    .zip(revised.examples.clone())
                    .map(|(i, j)| (i, j, *span)),
            );
        }
        examples.sort_unstable_by_key(|(i, _, _)| *i);
        for (i, j, span) in examples {
            let example = &before.examples[i];
            let revised = &after.examples[j];
            let new = check_example(revised, validation.package_root, overlay);
            if example.check_exit_code == 0 && new.exit == crate::exit_code::ExitCode::Success {
                continue;
            }
            let old = self.original_examples.entry(i).or_insert_with(|| {
                check_example(example, validation.package_root, validation.overlay)
            });
            if old.exit.as_i32() != example.check_exit_code {
                continue;
            }
            // Compare every reported rejection by file, category, message and
            // location. Offsets in the appended example follow the module edits
            // plus the newline Kiodoc conditionally inserts at end of source.
            let mut augmented_edits = edits.to_vec();
            if source.ends_with('\n') != repaired.ends_with('\n') {
                augmented_edits.push(ByteEdit {
                    start: source.len(),
                    end: source.len() + usize::from(!source.ends_with('\n')),
                    replacement_len: usize::from(!repaired.ends_with('\n')),
                });
            }
            let augmented_file = validation
                .package_root
                .join(format!("{}.kio", example.module_name));
            let mut expected = old.diagnostics.clone();
            for diag in &mut expected {
                if same_path(&diag.file, &augmented_file) {
                    let Some(span) = map_unaffected_span(diag.span, &augmented_edits) else {
                        return FixCheck::ChangesDocs(span);
                    };
                    diag.span = span;
                }
            }
            if new.exit != old.exit || new.diagnostics != expected {
                return FixCheck::ChangesDocs(span);
            }
        }
        FixCheck::Valid
    }
}

fn check_example(
    example: &DocCommentSnippet<&str>,
    root: &Path,
    overlay: &SourceOverlay,
) -> CheckedExample {
    let (augmented, support) = doc_comments::snippet_package(example, overlay);
    // Kiodoc's self harness contains only these files. Real workspace siblings
    // must not change its result, particularly for expected import failures.
    let files = support
        .into_iter()
        .chain([augmented])
        .map(|file| (root.join(file.path), file.body))
        .collect();
    let inputs = SourceOverlay::complete(root.to_owned(), files);
    let start = crate::timing::lsp_enabled().then(std::time::Instant::now);
    let failure = crate::cmd::check::check_ephemeral_package(root, &inputs).err();
    if let Some(start) = start {
        eprintln!(
            "lsp-timing: removal-example total_ms={:.3}",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    let exit = failure
        .as_ref()
        .map_or(crate::exit_code::ExitCode::Success, |failure| {
            failure.primary_error().error.exit_code()
        });
    let mut diagnostics = Vec::new();
    for error in failure.into_iter().flat_map(|failure| failure.errors) {
        diagnostics.push(rechecked_located_diagnostic(root, &error));
        for label in error.error.diagnostic().secondary() {
            diagnostics.push(RecheckedDiagnostic {
                file: absolute_diagnostic_path(
                    root,
                    label.file.as_deref().unwrap_or(&error.file_path),
                ),
                code: None,
                message: label.text.clone(),
                span: label.span,
            });
        }
    }
    CheckedExample { exit, diagnostics }
}
