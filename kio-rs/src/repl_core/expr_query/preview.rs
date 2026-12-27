//! Frozen text for a speculative query. A worker receives no live session,
//! host values, or route to the evaluator. It checks a disposable overlay.

use super::super::{
    Prompt,
    highlight::{self, Palette},
    scratch::{self, bindings},
    session::Session,
};
use super::{
    InputKind, SyntheticWrap, analyze_prompt_expression, classify_input_for_repl, input_is_complete,
};
use crate::cmd::check::{AnalysisFailure, PreparedExpression, RootTypedAnalysis};
use crate::package_collection::SourceOverlay;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

/// The slot belongs to one immutable checked tree. A submission must still
/// reproduce the exact input, including the private wrapper and its counter.
/// Neither a rendered hint nor bytes from another process are authority.
#[derive(Default, Clone)]
pub(in crate::repl_core) struct Prepared(Arc<Mutex<Option<CheckedInput>>>);

struct CheckedInput {
    file: PathBuf,
    overlay: SourceOverlay,
    result: Result<PreparedExpression, AnalysisFailure>,
}

fn local_failure(wrap: &SyntheticWrap, file: &Path, failure: &AnalysisFailure) -> bool {
    let located = failure.primary_error();
    let (span, _) = located.error.diag();
    located.file_path == file
        && span.start as usize >= wrap.expr_start
        && span.end as usize <= wrap.expr_end
}

impl Prepared {
    fn save(&self, input: CheckedInput) {
        // Destruction can release a complete workspace. Keep it outside the
        // critical section so that a new submission never waits for it.
        let previous = self.0.lock().unwrap().replace(input);
        drop(previous);
    }

    pub(in crate::repl_core) fn transfer_to(&self, target: &Self) {
        let pending = self.0.lock().unwrap().take();
        if let Some(input) = pending {
            target.save(input);
        }
    }

    pub(super) fn submit(
        &self,
        root: &Path,
        overlay: &SourceOverlay,
        file: &Path,
        wrap: &SyntheticWrap,
    ) -> Result<RootTypedAnalysis, AnalysisFailure> {
        let pending = self.0.lock().unwrap().take();
        if let Some(input) = pending
            && input.file == file
            && input.overlay == *overlay
        {
            return input.result?.finish(file);
        }
        // A fast Enter can arrive before the worker has a result. Give it
        // the same short path, without waiting for an obsolete edit.
        match crate::cmd::check::inspect_prompt_expression(root, overlay, file, &wrap.fn_name) {
            Some(Err(failure)) if local_failure(wrap, file, &failure) => return Err(failure),
            Some(Ok((_, prepared))) => return prepared.finish(file),
            _ => {}
        }
        analyze_prompt_expression(root, overlay, file)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct PreviewScope {
    // Deserializing a worker message cannot establish a prior successful check.
    #[serde(skip)]
    prepared: Option<Prepared>,
    #[serde(skip)]
    counter: u64,
    // One parse per immutable snapshot, including when a worker decodes it.
    // Keep this local to the worker. A message cannot supply a parsed module.
    #[serde(skip)]
    grammar: OnceLock<
        Option<(
            crate::ast::Module,
            crate::pass::parser::ExpressionParseContext,
        )>,
    >,
    root: PathBuf,
    files: BTreeMap<PathBuf, String>,
    module: PathBuf,
    current: String,
    bindings: bindings::BindingReads,
    owners: Vec<String>,
}

impl Prompt {
    /// Capture exactly the scope used for the next expression, including
    /// private declarations and prompt imports. Do not prepare scratch or
    /// reload files just because someone started typing.
    pub fn preview_scope(&self, saved: &Session) -> Option<PreviewScope> {
        let prompt = self.scope(saved);
        let scope = prompt.expression_scope();
        let (root, mut files) = scope.saved_sources().ok()?;
        let mut owners = Vec::new();
        let bindings = prompt.binding_reads();
        let (current, module) = if let Some(key) = scope.current() {
            let entry = scope.module(key)?;
            let values = prompt.helpers().unwrap_or(prompt);
            for owner in [prompt, values] {
                if let Some(name) = owner.scratch_key()
                    && !owners.iter().any(|s| s == name)
                {
                    owners.push(name.to_owned());
                }
            }
            (key.to_owned(), entry.file_path.clone())
        } else {
            let (name, _) = scratch::Scratch::default().fresh_name(&files);
            let path = crate::file_kind::PackageSources::from_paths(&root, files.keys())
                .prompt_path(&root, &name);
            if files
                .insert(path.clone(), format!("mod {name};\n"))
                .is_some()
            {
                return None;
            }
            owners.push(name.clone());
            (name, path)
        };
        Some(PreviewScope {
            prepared: Some(scope.prepared().clone()),
            grammar: OnceLock::new(),
            counter: if scope.current().is_some() {
                prompt.upcoming_expression()
            } else {
                0
            },
            root,
            files,
            current,
            module,
            bindings,
            owners,
        })
    }
}

impl PreviewScope {
    /// Return a display-only hint. Leave commands, name lookups, declarations
    /// and unfinished input to their usual submission and completion paths.
    pub fn check(&self, input: &str, palette: Palette) -> Option<String> {
        self.check_with_progress(input, palette, || true)
    }

    /// Notify a front end only when parsing has succeeded and checking
    /// will begin. A superseded request can stop here by returning false.
    pub fn check_with_progress(
        &self,
        input: &str,
        palette: Palette,
        start: impl FnOnce() -> bool,
    ) -> Option<String> {
        let input = input.trim();
        if input.is_empty() || input.starts_with(':') {
            return None;
        }
        let original = self.files.get(&self.module)?;
        let (module, context) = self
            .grammar
            .get_or_init(|| {
                let module = crate::pass::parser::parse(original).ok()?;
                let context = crate::pass::parser::expression_parse_context(&module).ok()?;
                Some((module, context))
            })
            .as_ref()?;
        let probe = crate::pass::parser::probe_prompt(input, None, Some(context));
        let classification = classify_input_for_repl(input);
        let selector_error = classification.as_ref().err().map(|e| &e.error);
        if let Some(error) = super::name_error(&probe, selector_error) {
            return Some(crate::diagnostic::summary(
                "error",
                Some(error.code().keyword()),
                error.diag().1.lines().next()?,
                palette.mode(),
            ));
        }
        if !input_is_complete(input)
            || (!self.bindings.names.contains_key(input)
                && !matches!(classification, Ok(Some(InputKind::Compound(_)))))
            || scratch::parse_declaration(input).is_ok()
        {
            return None;
        }
        if bindings::Binding::parse(input, Some(module)).is_some() {
            return None;
        }
        let expanded = self.bindings.expand(input);
        let wrap = SyntheticWrap::build(original, expanded.text.trim(), self.counter);
        if let super::WrapperParse::Failed(error) =
            wrap.authenticate_parse_shape(module.items.len()).ok()?
        {
            // Only diagnose the user's own text. The terminator added by the
            // wrapper often points to an expression still being written.
            if expanded.text != input || (error.diag().0.start as usize) < wrap.expr_start {
                return None;
            }
            if crate::pass::parser::pending_item_header(input) {
                return None;
            }
            let cause = super::PromptSyntaxError::expression(input, probe.parse_error?);
            let cause =
                scratch::declaration_diagnostic(Some(module), input, &cause).unwrap_or(cause);
            let (span, message) = cause.error.diag();
            if span.start >= span.end {
                return None;
            }
            return Some(crate::diagnostic::summary(
                "error",
                Some(cause.error.code().keyword()),
                message.lines().next()?,
                palette.mode(),
            ));
        }
        if !start() {
            return None;
        }
        let mut files = self.files.clone();
        files.insert(self.module.clone(), wrap.source.clone());
        let overlay = SourceOverlay::complete(self.root.clone(), files);
        let inspected = self.prepared.as_ref().and_then(|_| {
            crate::cmd::check::inspect_prompt_expression(
                &self.root,
                &overlay,
                &self.module,
                &wrap.fn_name,
            )
        });
        let result = match inspected {
            Some(Ok((index, check))) => {
                if let Some(prepared) = &self.prepared {
                    prepared.save(CheckedInput {
                        file: self.module.clone(),
                        overlay: overlay.clone(),
                        result: Ok(check),
                    });
                }
                Ok(index)
            }
            Some(Err(failure)) => Err(failure),
            None => analyze_prompt_expression(&self.root, &overlay, &self.module)
                .map(|a| a.position_index),
        };
        match result {
            Ok(index) => {
                let mut ty = wrap.expr_type(&self.current, &index)?;
                for owner in &self.owners {
                    bindings::project_type(&mut ty, &self.current, &module.imports, owner);
                }
                let text = crate::pass::typecheck_core::display_type(&ty);
                Some(format!(
                    "type  {}",
                    highlight::highlight_type(&text, palette)
                ))
            }
            Err(failure) => {
                let located = failure.primary_error();
                let (span, message) = located.error.diag();
                if located.file_path != self.module
                    || (span.start as usize) < wrap.expr_start
                    || (span.start as usize) > wrap.expr_end
                {
                    return None;
                }
                let mut text = wrap.scrub_wrapper_framing(message.to_owned(), span.start);
                for owner in &self.owners {
                    bindings::project_message(Some(owner), located.error.diagnostic(), &mut text);
                }
                let summary = crate::diagnostic::summary(
                    "error",
                    Some(located.error.code().keyword()),
                    text.lines().next()?,
                    palette.mode(),
                );
                if let Some(prepared) = &self.prepared
                    && local_failure(&wrap, &self.module, &failure)
                {
                    prepared.save(CheckedInput {
                        file: self.module.clone(),
                        overlay,
                        result: Err(failure),
                    });
                }
                Some(summary)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repl_core::commands::parse_command;

    #[test]
    fn preview_rejects_the_same_wrapper_when_an_import_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        let provider = root.join("src/provider.kio");
        let main = root.join("src/main.kio");
        std::fs::write(root.join("demo.pkg.kio"), "pkg demo; bridge { main; }").unwrap();
        std::fs::write(&main, "mod main; import provider { fn answer; }").unwrap();
        std::fs::write(&provider, "mod provider; pub pure fn answer() { () }").unwrap();
        let load = || {
            let mut session = Session::new(root.clone());
            session.refresh().unwrap();
            let modules = session.plan_load("main").unwrap();
            session.commit_load("main", &modules);
            session
        };
        let input = "answer()";
        let mut session = load();
        let scope = Prompt::default().preview_scope(&session).unwrap();
        assert_eq!(
            scope.check(input, Palette::plain()).as_deref(),
            Some("type  .")
        );
        let pending = session.prepared().clone();

        std::fs::write(
            &provider,
            "mod provider; pub pure fn answer() -> . & . { ((), ()) }",
        )
        .unwrap();
        session.refresh().unwrap();
        let wrap = SyntheticWrap::build(
            session.source_of(&main).unwrap(),
            input,
            session.upcoming_expression(),
        );
        {
            let slot = pending.0.lock().unwrap();
            let old = slot.as_ref().expect("completed preview");
            assert!(old.result.is_ok());
            assert_eq!(old.file, main);
            assert_eq!(old.overlay.get(&main), Some(wrap.source.as_str()));
            assert_ne!(old.overlay.get(&provider), session.source_of(&provider));
        }
        // A refresh already replaces the slot. Deliberately offer the old
        // result to the new tree to exercise the overlay check independently.
        pending.transfer_to(session.prepared());
        let submit = |session: &mut Session| {
            parse_command(input)
                .unwrap()
                .run(session, &mut Prompt::default(), Palette::plain())
                .output
        };
        let expected = submit(&mut load());
        assert!(expected.contains("answer() : . & ."), "{expected}");
        assert_eq!(submit(&mut session), expected);
    }
}
