//! Each saved module has its own prompt inputs. Keep at most the last
//! checked projection alongside the saved session and scratch.

mod projection;

use super::super::commands::module_path_key;
use super::{Prompt, Scratch, Session, names_in};
use crate::ast::{Import, ImportItem, ImportKind};
use crate::pass::{lexer::lex, parser::parse};
use std::collections::BTreeSet;

#[derive(Clone)]
pub(super) struct VisitImport {
    clause: Import,
    scratch: bool,
}

pub(super) type Operators = std::collections::HashSet<crate::ast::OperatorDispatchKey>;

impl VisitImport {
    fn operators(&self) -> impl Iterator<Item = crate::ast::OperatorDispatchKey> + '_ {
        let items = match &self.clause.kind {
            ImportKind::Selective { items, .. } => items.as_slice(),
            _ => &[],
        };
        items.iter().filter_map(|item| match item {
            ImportItem::OperatorPattern { grammar, alias, .. } => {
                Some(alias.as_ref().map_or(grammar, |a| &a.local).dispatch_key())
            }
            _ => None,
        })
    }

    fn names(&self) -> BTreeSet<String> {
        match &self.clause.kind {
            ImportKind::Qualified { alias, .. } => BTreeSet::from([alias.clone()]),
            ImportKind::Selective { items, .. } => items
                .iter()
                .map(|item| match item {
                    ImportItem::Name { name, alias, .. } => {
                        alias.as_ref().map_or(name, |a| &a.local).clone()
                    }
                    ImportItem::OperatorPattern { grammar, alias, .. } => {
                        alias.as_ref().map_or(grammar, |a| &a.local).render()
                    }
                })
                .collect(),
            _ => BTreeSet::new(),
        }
    }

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
            Err(e) if scratch => return Err(crate::repl_core::commands::prompt_diagnostic(&e)),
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
    let draft = Scratch {
        inherited: projection::inherited(scope, &[]),
        ..Default::default()
    };
    projection::query_scope(scope, &[], None, &draft)
}

#[derive(Default, Clone)]
pub(super) struct Workspace {
    imports: Vec<VisitImport>,
    pub(super) draft: Scratch,
    pub(super) unavailable: super::recovery::Unavailable,
}

impl Prompt {
    pub(in crate::repl_core) fn leave_visit(&mut self) {
        if let Some(view) = &mut self.visiting {
            view.restart_queries();
        }
    }

    pub(super) fn define_here(
        &mut self,
        saved: &Session,
        key: &str,
        line: &str,
    ) -> Result<bool, String> {
        let mut next = self.modules.get(key).cloned().unwrap_or_default();
        if let Some(import) = VisitImport::parse(line)? {
            if !next.unavailable.is_empty() {
                let names = import.names();
                for existing in &next.imports {
                    if let Some(name) = existing.names().intersection(&names).next() {
                        return Err(format!(
                            "import name `{name}` is still reserved. Choose a different alias"
                        ));
                    }
                }
            }
            next.imports.push(import);
        } else {
            let scope = self.scope(saved).expression_scope();
            let module = scope.current().and_then(|path| scope.module(path));
            let inactive = next
                .imports
                .iter()
                .filter(|import| {
                    next.unavailable
                        .contains(&crate::pretty::pretty_import(&import.clause))
                })
                .flat_map(VisitImport::operators)
                .collect();
            let Some(draft) = next
                .draft
                .propose_with(line, module.map(|m| &m.module), inactive)?
            else {
                return Ok(false);
            };
            if !next.unavailable.is_empty() {
                let imported = next
                    .imports
                    .iter()
                    .flat_map(VisitImport::names)
                    .collect::<BTreeSet<_>>();
                if let Some(name) = draft
                    .items
                    .iter()
                    .flat_map(|item| &item.names)
                    .find(|name| imported.contains(*name))
                {
                    return Err(format!(
                        "the import name `{name}` is still reserved. Choose another name"
                    ));
                }
            }
            next.draft = draft;
        }
        self.apply_here(saved, key, next)?;
        Ok(true)
    }

    pub(super) fn undefine_here(
        &mut self,
        saved: &Session,
        key: &str,
        name: &str,
        recursive: bool,
    ) -> Result<String, String> {
        let mut next = self.modules.get(key).cloned().unwrap_or_default();
        if !next
            .draft
            .items
            .iter()
            .any(|item| item.names.contains(name))
        {
            return Err(format!(
                "no prompt definition named `{name}` in {key}. Use :scope to list names"
            ));
        }
        let remaining = next.draft.without(name, recursive)?;
        let removed = next.draft.removed(&remaining);
        next.draft = remaining;
        self.apply_here(saved, key, next)?;
        Ok(format!("removed {}", removed.join(", ")))
    }

    fn apply_here(
        &mut self,
        saved: &Session,
        key: &str,
        mut next: Workspace,
    ) -> Result<(), String> {
        let existing =
            super::reserved_declarations(&saved.module(key).expect("entered module").module);
        if let Some(name) = next
            .draft
            .items
            .iter()
            .flat_map(|d| d.names.iter())
            .find(|n| existing.contains(*n))
        {
            return Err(format!(
                "`{name}` is already in scope in the file for {key}. Choose another name"
            ));
        }
        let (scope, _) = self.inspect(saved, &mut next, false)?;
        self.modules.insert(key.into(), next);
        self.visiting = Some(scope);
        Ok(())
    }

    pub(in crate::repl_core) fn entry_hint(&self, saved: &Session) -> Option<String> {
        let key = saved.current()?;
        if self.draft.items.is_empty()
            || self
                .modules
                .get(key)
                .is_some_and(|local| local.imports.iter().any(|i| i.scratch))
        {
            return None;
        }
        let scope = self.scope(saved);
        let mut taken = names_in(&scope.module(key)?.module);
        if let Some(local) = self.modules.get(key) {
            taken.extend(local.imports.iter().flat_map(VisitImport::names));
            taken.extend(
                local
                    .draft
                    .items
                    .iter()
                    .flat_map(|d| d.names.iter().cloned()),
            );
        }
        let mut alias = "s".to_owned();
        while taken.contains(&alias) {
            alias.push('_');
        }
        Some(format!(
            "To use your scratch definitions here, enter `import __scratch__ as {alias};`"
        ))
    }

    pub fn recheck(&mut self, saved: &Session) -> Vec<String> {
        self.visiting = None;
        let mut notices = Vec::new();
        if let Err(e) = self.recheck_scratch(saved) {
            notices.push(format!("scratch definitions need repair: {e}"));
        }
        // Inspect changed files even when another module is active. An
        // intervening save can take a name before the user returns.
        for (key, workspace) in &mut self.modules {
            if workspace.draft.items.is_empty() {
                continue;
            }
            let Ok(entry) = saved.parse_saved_module(key) else {
                continue;
            };
            let existing = super::reserved_declarations(&entry.module);
            workspace.draft.items.retain(|d|{
                if let Some(name)=d.names.intersection(&existing).next(){
                    notices.push(format!("removed prompt definition {} from {key} because the file now defines `{name}`",d.label()));
                    false
                }else {true}
            });
        }
        if let Some(key) = saved.current() {
            notices.extend(self.restore(saved, key));
        }
        notices
    }

    pub(in crate::repl_core) fn restore(&mut self, saved: &Session, key: &str) -> Vec<String> {
        // The caller has checked the saved inputs. A successful scratch
        // edit or saved reload discards this view. Suspended inputs still
        // need their recovery pass and notices on each return.
        if self
            .visiting
            .as_ref()
            .is_some_and(|view| view.current() == Some(key))
            && self
                .modules
                .get(key)
                .is_some_and(|local| local.unavailable.is_empty())
        {
            return Vec::new();
        }
        self.visiting = None;
        let Some(mut local) = self.modules.remove(key) else {
            return Vec::new();
        };
        let notices = match self.inspect(saved, &mut local, true) {
            Ok((scope, notices)) => {
                self.visiting = Some(scope);
                notices
            }
            Err(e) => vec![format!("prompt definitions in {key} need repair: {e}")],
        };
        self.modules.insert(key.to_owned(), local);
        notices
    }

    fn inspect(
        &mut self,
        saved: &Session,
        local: &mut Workspace,
        reload: bool,
    ) -> Result<(Session, Vec<String>), String> {
        let imports = &mut local.imports;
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
        occupied.extend(
            local
                .draft
                .items
                .iter()
                .flat_map(|item| item.names.iter().cloned()),
        );
        // Renaming one alias must not take a still-valid binding from
        // another import, even if that import was entered later.
        let mut reserved = std::collections::HashSet::new();
        // A file may both remove one alias and take another. A fresh
        // spelling cannot capture a use of the removed alias.
        for item in &local.draft.items {
            crate::repl_core::expr_query::collect_identifier_runs(&item.source, &mut reserved);
        }
        for import in imports.iter() {
            reserved.extend(import.names());
        }
        let mut reserve = |draft: &mut Scratch,
                           name: &str,
                           qualified: bool|
         -> Result<Option<String>, String> {
            if occupied.insert(name.to_owned()) {
                return Ok(None);
            }
            let mut fresh = format!("{name}_");
            while occupied.contains(&fresh) || reserved.contains(&fresh) {
                fresh.push('_');
            }
            if !reload {
                return Err(format!(
                    "`{name}` is already in scope. Use `as {fresh}` instead. :scope lists the existing bindings"
                ));
            }
            messages.push(format!("renamed REPL import `{name}` to `{fresh}` because `{name}` is now in scope in {current}"));
            draft.rename_import(name, &fresh, qualified)?;
            occupied.insert(fresh.clone());
            Ok(Some(fresh))
        };
        for import in imports.iter_mut() {
            let original = crate::pretty::pretty_import(&import.clause);
            if let ImportKind::Qualified { alias, path } = &mut import.clause.kind {
                if import.scratch {
                    *path = scratch
                        .and_then(|s| s.module(s.current()?))
                        .expect("checked scratch")
                        .module
                        .path
                        .clone();
                }
                if let Some(fresh) = reserve(&mut local.draft, alias, true)? {
                    *alias = fresh;
                }
            } else if let ImportKind::Selective { items, .. } = &mut import.clause.kind {
                for item in items {
                    if let ImportItem::Name {
                        name, alias, span, ..
                    } = item
                        && let Some(local) = reserve(
                            &mut local.draft,
                            alias.as_ref().map_or(name, |a| &a.local),
                            false,
                        )?
                    {
                        *alias = Some(crate::ast::ImportAlias { local, span: *span });
                    }
                }
            }
            // A simultaneous grammar change can force the dependency
            // walk to use the previous prefix. Move its aliases as well.
            if let Some(line) = local.draft.inherited.iter_mut().find(|s| **s == original) {
                *line = crate::pretty::pretty_import(&import.clause);
            }
        }
        let previous = std::mem::replace(
            &mut local.draft.inherited,
            projection::inherited(saved, imports),
        );
        let mut active = imports.as_slice();
        let mut usable = Vec::new();
        let query = match local
            .draft
            .check_operator_sources(&Operators::new())
            .and_then(|()| projection::query_scope(saved, active, scratch, &local.draft))
        {
            Ok(query) => {
                local.unavailable = Default::default();
                for item in &mut local.draft.items {
                    item.suspended = None;
                }
                query
            }
            Err(first) if reload || !local.unavailable.is_empty() => {
                // Rebuild from the new file. An unavailable import must not
                // disable independent helpers or prevent a later repair.
                let mut suspended = Vec::new();
                let mut blocked = std::collections::HashSet::new();
                for import in imports.iter() {
                    usable.push(import.clone());
                    let empty = Scratch {
                        inherited: projection::inherited(saved, &usable),
                        ..Default::default()
                    };
                    if projection::query_scope(saved, &usable, scratch, &empty).is_err() {
                        usable.pop();
                        blocked.extend(import.operators());
                        suspended.push(crate::pretty::pretty_import(&import.clause));
                    }
                }
                active = &usable;
                let inherited = projection::inherited(saved, active);
                // The new grammar may be unable to read a prompt body. Use
                // the previous one for ordering only, never for evaluation.
                if local.draft.dependencies().is_err() {
                    local.draft.inherited = previous;
                }
                let (scope, mut missing) = local.draft.recover_with(&inherited, |draft| {
                    draft.check_operator_sources(&blocked)?;
                    projection::query_scope(saved, active, scratch, draft)
                })?;
                for input in suspended {
                    missing.suspend_import(input);
                }
                if !reload && !missing.contained_in(&local.unavailable) {
                    return Err(first);
                }
                local.draft.remember_suspended(&missing, imports)?;
                local.draft.inherited = inherited;
                local.unavailable = missing;
                messages.push(format!(
                    "{first}\n{}",
                    local.unavailable.advice(&local.draft, current)
                ));
                scope
            }
            Err(e) => return Err(e),
        };
        // Declaration queries must describe the original private items,
        // including their exact sources and visibility.
        let mut scope = saved.declaration_view(scratch, self.visiting.as_ref())?;
        for import in active {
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
        scope.attach_inspection(current, active.iter().map(|i| i.clause.clone()), query);
        Ok((scope, messages))
    }
}

/// Only needed while an input cannot be checked. Its original import
/// uses and dependency edges survive edits to the grammar in the file.
#[derive(Clone, Debug, Default)]
pub(super) struct Suspended {
    pub(super) dependencies: Vec<String>,
    imports: std::collections::BTreeMap<usize, String>,
}

impl Scratch {
    fn check_operator_sources(&self, blocked: &Operators) -> Result<(), String> {
        if self
            .items
            .iter()
            .all(|item| item.inactive_operators == *blocked)
        {
            return Ok(());
        }
        let order = self.order()?;
        let source = self.source("scratch", order.iter().copied());
        let module =
            parse(&source).map_err(|e| crate::repl_core::commands::prompt_diagnostic(&e))?;
        let owners = order.into_iter().flat_map(|i| {
            let d = &self.items[i];
            std::iter::repeat_n(d, d.binding.as_ref().map_or(1, |b| b.names.len()))
        });
        for (item, d) in module.items.iter().zip(owners) {
            if super::super::operator_refs::changed_provider(item, &d.inactive_operators, blocked) {
                return Err(format!(
                    "the operator in `{}` now comes from a different module. Revise the definition to use the current operator",
                    d.label()
                ));
            }
        }
        Ok(())
    }

    fn remember_suspended(
        &mut self,
        missing: &super::recovery::Unavailable,
        imports: &[VisitImport],
    ) -> Result<(), String> {
        let dependencies = self.dependencies()?;
        let mut pending = Vec::new();
        for (item, row) in self.items.iter().zip(dependencies.edges) {
            if !missing.contains(&item.source) {
                pending.push(None);
                continue;
            }
            let mut held = item.suspended.clone().unwrap_or_default();
            held.dependencies = row.into_iter().map(|i| self.items[i].label()).collect();
            pending.push(Some(held));
        }
        if self
            .items
            .iter()
            .zip(&pending)
            .any(|(d, p)| p.is_some() && d.suspended.is_none())
        {
            for import in imports {
                let qualified = matches!(import.clause.kind, ImportKind::Qualified { .. });
                for name in import.names() {
                    for (i, offset) in self.import_sites(&name, qualified)? {
                        if let Some(held) = &mut pending[i] {
                            held.imports.insert(offset, name.clone());
                        }
                    }
                }
            }
        }
        for (item, next) in self.items.iter_mut().zip(pending) {
            item.suspended = next;
        }
        Ok(())
    }

    fn import_sites(&self, old: &str, qualified: bool) -> Result<Vec<(usize, usize)>, String> {
        let mut hits = Vec::new();
        let mut indices = Vec::new();
        for (i, d) in self.items.iter().enumerate() {
            if let Some(held) = &d.suspended {
                hits.extend(
                    held.imports
                        .iter()
                        .filter(|(_, name)| *name == old)
                        .map(|(&offset, _)| (i, offset)),
                );
            } else {
                indices.push(i);
            }
        }
        if !indices.iter().any(|&i| self.items[i].source.contains(old)) {
            return Ok(hits);
        }
        indices.sort_by_key(|&i| !self.items[i].operator);
        let source = self.source("scratch", indices.iter().copied());
        let module =
            parse(&source).map_err(|e| crate::repl_core::commands::prompt_diagnostic(&e))?;
        let edits = if qualified {
            crate::tokens::qualifier_offsets(&source, &module, old)
                .map_err(|e| crate::repl_core::commands::prompt_diagnostic(&e))?
        } else {
            let uses = crate::tokens::source_dependencies(&source, &module)
                .map_err(|e| crate::repl_core::commands::prompt_diagnostic(&e))?;
            let bindings = crate::scope_walk::SourceBindingIndex::new(&module, &uses.members);
            uses.references
                .iter()
                .filter(|r| {
                    r.path == old
                        && matches!(
                            bindings.origin(r),
                            Some(crate::scope_walk::CandidateOrigin::Import { .. })
                        )
                })
                .map(|r| r.span.start as usize)
                .collect()
        };
        let mut start = self.source("scratch", []).len();
        for i in indices {
            let end = start + self.items[i].source.len();
            hits.extend(edits.range(start..end).map(|pos| (i, *pos - start)));
            start = end + 1;
        }
        Ok(hits)
    }

    /// Rename bound uses only. In particular a parameter shadowing a
    /// selective import must retain its spelling.
    fn rename_import(&mut self, old: &str, new: &str, qualified: bool) -> Result<(), String> {
        for (i, pos) in self.import_sites(old, qualified)?.into_iter().rev() {
            let item = &mut self.items[i];
            if let Some(held) = &mut item.suspended {
                held.imports.insert(pos, new.to_owned());
                let later = held.imports.split_off(&(pos + 1));
                held.imports.extend(
                    later
                        .into_iter()
                        .map(|(p, n)| (p - old.len() + new.len(), n)),
                );
            }
            if let Some(binding) = &mut item.binding {
                let at = pos - binding.statement_start();
                binding.statement.replace_range(at..at + old.len(), new);
                for (_, position) in &mut binding.names {
                    if *position > at {
                        *position = *position - old.len() + new.len();
                    }
                }
            }
            item.source.replace_range(pos..pos + old.len(), new);
        }
        Ok(())
    }
}
