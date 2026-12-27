//! A saved edit is authoritative even if a prompt experiment now fails.
//! Keep the original inputs for repair, and build a smaller checked snapshot
//! only on that error path. Never evaluate against a previous saved tree.

use super::{Prompt, Scratch, Session, names_in};
use std::collections::BTreeSet;

/// Key suspended input by the text entered at the prompt. Replacing that
/// text is a new proposal and must itself check, even during recovery.
#[derive(Default, Clone)]
pub(super) struct Unavailable {
    inputs: BTreeSet<String>,
    labels: Vec<String>,
}

impl Unavailable {
    fn check_names(&self, draft: &Scratch) -> Result<(), String> {
        let mut suspended = BTreeSet::new();
        let mut active = BTreeSet::new();
        for input in draft
            .imports
            .iter()
            .chain(draft.items.iter().map(|d| &d.source))
        {
            let module = crate::pass::parser::parse_lazy(&format!("mod scratch;\n{input}\n"))
                .map_err(|e| e.diag().1.to_owned())?;
            if self.inputs.contains(input) {
                suspended.extend(names_in(module.module()));
            } else {
                active.extend(names_in(module.module()));
            }
        }
        if let Some(name) = active.intersection(&suspended).next() {
            return Err(format!(
                "`{name}` is reserved by a suspended scratch input. Use a different name or repair the original input. :scope lists affected inputs"
            ));
        }
        Ok(())
    }
}

impl Prompt {
    pub(in crate::repl_core) fn needs_recheck(&self, saved: &Session) -> bool {
        let Some(experiments) = self.visiting.as_ref().or(self.checked.as_ref()) else {
            return !self.modules.is_empty();
        };
        !experiments.matches_saved_program(saved)
    }

    pub(super) fn recheck_scratch(&mut self, saved: &Session) -> Result<(), String> {
        self.checked = None;
        self.unavailable = Unavailable::default();
        if self.draft.imports.is_empty() && self.draft.items.is_empty() {
            return Ok(());
        }
        match self.draft.check(saved) {
            Ok(checked) => self.checked = Some(checked),
            Err(first) => {
                let (checked, missing) = self.draft.recover(saved)?;
                self.checked = Some(checked);
                self.unavailable = missing;
                let mut advice = self.repair_advice();
                if saved.current().is_some() && !advice.is_empty() {
                    advice.push_str(
                        " Use :leave to return to scratch before running these commands.",
                    );
                }
                return Err(format!("{first}\n{advice}"));
            }
        }
        Ok(())
    }

    pub(super) fn apply(&mut self, saved: &Session, next: Scratch) -> Result<(), String> {
        debug_assert!(saved.current().is_none());
        let (checked, missing) = match next.check(saved) {
            Ok(checked) => (checked, Unavailable::default()),
            Err(e) if !self.unavailable.inputs.is_empty() => {
                // Check the full draft's bindings before removing unavailable
                // imports. Otherwise a new alias could silently take the place
                // of a missing provider in a suspended definition.
                self.unavailable.check_names(&next)?;
                let (checked, missing) = next.recover(saved)?;
                if !missing.inputs.is_subset(&self.unavailable.inputs) {
                    return Err(e);
                }
                (checked, missing)
            }
            Err(e) => return Err(e),
        };
        self.visiting = None;
        self.checked = Some(checked);
        self.unavailable = missing;
        self.draft = next;
        Ok(())
    }

    pub(in crate::repl_core) fn repair_advice(&self) -> String {
        self.unavailable.advice(&self.draft, "scratch")
    }

    pub(in crate::repl_core) fn active_advice(&self, key: Option<&str>) -> String {
        match key {
            None => self.repair_advice(),
            Some(key) => self.modules.get(key).map_or_else(String::new, |local| {
                local.unavailable.advice(&local.draft, key)
            }),
        }
    }

    pub(in crate::repl_core) fn unavailable_source(
        &self,
        key: Option<&str>,
        name: &str,
    ) -> Option<&str> {
        if let Some(key) = key {
            let local = self.modules.get(key)?;
            return local.unavailable.source(&local.draft, name);
        }
        self.unavailable.source(&self.draft, name)
    }
}

impl Unavailable {
    pub(super) fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }
    pub(super) fn contains(&self, source: &str) -> bool {
        self.inputs.contains(source)
    }

    pub(super) fn suspend_import(&mut self, input: String) {
        self.inputs.insert(input.clone());
        self.labels.push(input);
    }

    pub(super) fn contained_in(&self, prior: &Self) -> bool {
        self.inputs.is_subset(&prior.inputs)
    }
    pub(super) fn advice(&self, draft: &Scratch, scope: &str) -> String {
        if self.labels.is_empty() {
            return String::new();
        }
        let mut advice = format!(
            "unavailable in {scope}: {}. Fix the saved code or revise the affected input.",
            self.labels.join(", ")
        );
        if let Some(item) = draft
            .items
            .iter()
            .find(|item| self.inputs.contains(&item.source))
            && let Some(name) = item.names.first()
        {
            advice.push_str(&format!(" Use :source {name} to inspect it."));
            if item.names.len() > 1 {
                advice.push_str(&format!(
                    " Use :undef -r {name} to remove {} and all dependent declarations.",
                    item.label()
                ));
            } else {
                advice.push_str(&format!(
                    " Use :undef {name} to remove it once nothing depends on it."
                ));
            }
        }
        advice
    }

    fn source<'a>(&self, draft: &'a Scratch, name: &str) -> Option<&'a str> {
        let item = draft.items.iter().find(|item| item.names.contains(name))?;
        self.inputs.contains(&item.source).then(|| {
            item.binding
                .as_ref()
                .map_or(item.source.as_str(), |v| v.statement.as_str())
        })
    }
}

impl Scratch {
    fn recover(&self, saved: &Session) -> Result<(Session, Unavailable), String> {
        self.recover_with(&self.inherited, |subset| subset.check(saved))
    }

    pub(super) fn recover_with(
        &self,
        inherited: &[String],
        mut check: impl FnMut(&Scratch) -> Result<Session, String>,
    ) -> Result<(Session, Unavailable), String> {
        let order = self.order()?;
        let dependencies = self.dependencies()?;
        let mut working = Scratch {
            inherited: inherited.to_vec(),
            ..Default::default()
        };
        let mut checked = check(&working)?;
        let mut missing = Unavailable::default();
        for import in &self.imports {
            working.imports.push(import.clone());
            match check(&working) {
                Ok(next) => checked = next,
                Err(_) => {
                    working.imports.pop();
                    missing.suspend_import(import.clone());
                }
            }
        }
        let mut skipped = BTreeSet::new();
        for i in order {
            let item = &self.items[i];
            // No caller may accidentally resolve a missing helper to another
            // declaration. Check dependants only after all their helpers pass.
            if !dependencies.edges[i].iter().any(|j| skipped.contains(j)) {
                working.items.push(item.clone());
                if let Ok(next) = check(&working) {
                    checked = next;
                    continue;
                }
                working.items.pop();
            }
            skipped.insert(i);
            missing.inputs.insert(item.source.clone());
            missing.labels.push(item.label());
        }
        Ok((checked, missing))
    }
}
