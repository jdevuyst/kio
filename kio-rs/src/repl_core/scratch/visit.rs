//! Imports made during inspection belong to this visit alone. They have
//! no effect on either the inspected file or the scratch declarations.

mod projection;

use super::super::commands::module_path_key;
use super::{Prompt, Scratch, Session, names_in};
use crate::ast::{Import, ImportKind};
use crate::pass::{lexer::lex, parser::parse};
use std::collections::BTreeSet;

#[derive(Clone)]
pub(super) struct VisitImport {
    clause: Import,
    scratch: bool,
}

impl VisitImport {
    fn parse(input: &str) -> Result<Option<Self>, String> {
        let Ok(tokens) = lex(input) else {
            return Ok(None);
        };
        let word = |i: usize| {
            tokens
                .get(i)
                .and_then(|t| input.get(t.span.start as usize..t.span.end as usize))
        };
        if word(0) != Some("import") {
            return Ok(None);
        }
        // Give only the module token a parseable placeholder. Never replace
        // occurrences in arbitrary expressions, aliases, comments or files.
        let scratch = word(1) == Some("__scratch__");
        let mut text = input.to_owned();
        if scratch {
            let span = tokens[1].span;
            text.replace_range(span.start as usize..span.end as usize, "scratch");
        }
        let parsed = parse(&format!("mod visit;\n{text}\n"));
        let module = match parsed {
            Ok(m) => m,
            Err(e) if scratch => return Err(e.diag().1.to_owned()),
            Err(_) => return Ok(None),
        };
        let ([clause], []) = (module.imports.as_slice(), module.items.as_slice()) else {
            return Err("enter one import at a time".into());
        };
        if scratch
            && !matches!(&clause.kind,ImportKind::Qualified{path,..} if path.segments.len()==1)
        {
            return Err(
                "import scratch with a module alias, for example: import __scratch__ as s;".into(),
            );
        }
        Ok(Some(Self {
            clause: clause.clone(),
            scratch,
        }))
    }
}

pub(super) fn scratch_query(scope: &Session) -> Result<Session, String> {
    projection::query_scope(scope, &[], None)
}

impl Prompt {
    pub(in crate::repl_core) fn leave_visit(&mut self) {
        self.visiting = None;
        self.imports.clear();
    }

    pub(super) fn try_import(&mut self, saved: &Session, line: &str) -> Result<bool, String> {
        let Some(import) = VisitImport::parse(line)? else {
            return Ok(false);
        };
        let mut imports = self.imports.clone();
        imports.push(import);
        let (scope, _) = self.inspect(saved, &mut imports, false)?;
        self.imports = imports;
        self.visiting = Some(scope);
        Ok(true)
    }

    pub fn recheck(&mut self, saved: &Session) -> Vec<String> {
        self.visiting = None;
        let checked = self.recheck_scratch(saved);
        let mut notices = Vec::new();
        if saved.current().is_none() {
            self.leave_visit();
        } else if !self.imports.is_empty() {
            let mut imports = std::mem::take(&mut self.imports);
            let mut proposed = imports.clone();
            match self.inspect(saved, &mut proposed, true) {
                Ok((scope, messages)) => {
                    self.visiting = Some(scope);
                    notices = messages;
                    imports = proposed;
                }
                Err(e) => notices.push(format!(
                    "temporary imports are unavailable: {e}. Use :leave to discard them or correct the saved file."
                )),
            }
            self.imports = imports;
        }
        if let Err(e) = checked {
            notices.push(format!("scratch definitions need repair: {e}"));
        }
        notices
    }

    fn inspect(
        &mut self,
        saved: &Session,
        imports: &mut [VisitImport],
        reload: bool,
    ) -> Result<(Session, Vec<String>), String> {
        let current = saved.current().expect("a visit has a current module");
        let entry = saved
            .module(current)
            .expect("the current module was loaded");
        let with_scratch = imports.iter().any(|i| i.scratch);
        if with_scratch && self.checked.is_none() {
            self.checked = Some(Scratch::default().check(saved)?);
        }
        let scratch = self.checked.as_ref().filter(|_| with_scratch);
        let mut messages = Vec::new();
        let mut occupied = names_in(&entry.module);
        // Renaming one alias must not take a still-valid binding from
        // another import, even if that import was entered later.
        let mut reserved = BTreeSet::new();
        for import in imports.iter() {
            match &import.clause.kind {
                ImportKind::Qualified { alias, .. } => {
                    reserved.insert(alias.clone());
                }
                ImportKind::Selective { items, .. } => {
                    reserved.extend(
                        items
                            .iter()
                            .filter_map(|item| item.as_local_name().map(str::to_owned)),
                    );
                }
                _ => {}
            }
        }
        for import in imports.iter_mut() {
            if let ImportKind::Qualified { alias, path } = &mut import.clause.kind {
                if import.scratch {
                    *path = scratch
                        .and_then(|s| s.module(s.current()?))
                        .expect("checked scratch")
                        .module
                        .path
                        .clone();
                } else if scratch.is_some_and(|s| s.is_scratch(&module_path_key(path))) {
                    return Err("use import __scratch__ as s; to access scratch".into());
                }
                if occupied.contains(alias) {
                    let mut fresh = format!("{alias}_");
                    while occupied.contains(&fresh) || reserved.contains(&fresh) {
                        fresh.push('_');
                    }
                    if !reload {
                        return Err(format!(
                            "`{alias}` is already in scope. Use `as {fresh}` instead. :scope lists the existing bindings"
                        ));
                    }
                    messages.push(format!("renamed REPL import `{alias}` to `{fresh}` because `{alias}` is now in scope in {current}"));
                    *alias = fresh;
                }
                occupied.insert(alias.clone());
            } else if let ImportKind::Selective { items, .. } = &import.clause.kind {
                occupied.extend(
                    items
                        .iter()
                        .filter_map(|item| item.as_local_name().map(str::to_owned)),
                );
            }
        }
        let query = projection::query_scope(saved, imports, scratch)?;
        // Declaration queries must describe the original private items,
        // including their exact sources and visibility.
        let original = scratch.unwrap_or(saved);
        let (root, files) = original.saved_sources()?;
        let mut scope = Session::new_in_memory(root, files);
        scope
            .refresh()
            .map_err(|e| e.primary_error().error.diag().1.to_owned())?;
        if let Some(scratch) = scratch {
            scope.set_scratch(scratch.current().expect("checked scratch").to_owned());
            scope.bindings = scratch.bindings.clone();
            scope.original_scratch = scratch.original_scratch.clone();
            scope.inputs = scratch.inputs.clone();
        }
        for import in imports.iter() {
            let key = match &import.clause.kind {
                ImportKind::Qualified { path, .. } | ImportKind::Selective { from: path, .. } => {
                    module_path_key(path)
                }
                _ => continue,
            };
            let closure = scope.plan_load(&key)?;
            scope.commit_load(&key, &closure);
        }
        let closure = scope.plan_load(current)?;
        scope.commit_load(current, &closure);
        scope.attach_inspection(current, imports.iter().map(|i| i.clause.clone()), query);
        Ok((scope, messages))
    }
}
