//! A saved edit is authoritative even if a prompt experiment now fails.
//! Keep the original inputs for repair, and build a smaller checked snapshot
//! only on that error path. Never evaluate against a previous saved tree.

use super::{Prompt, Scratch, Session, names_in};
use std::collections::BTreeSet;

/// Key suspended input by the text entered at the prompt. Replacing that
/// text is a new proposal and must itself check, even during recovery.
#[derive(Default)]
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
            return false;
        };
        let Some(program) = saved.analysis() else {
            return true;
        };
        let sources = &experiments.analysis().expect("checked experiments").sources;
        let extra = usize::from(experiments.scratch_key().is_some());
        sources.len() != program.sources.len() + extra
            || program
                .sources
                .iter()
                .any(|(path, text)| sources.get(path) != Some(text))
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
                return Err(format!("{first}\n{}", self.repair_advice()));
            }
        }
        Ok(())
    }

    pub(super) fn apply(&mut self, saved: &Session, next: Scratch) -> Result<(), String> {
        if let Some(module) = saved.current() {
            return Err(format!(
                "`{module}` is read-only. Use :leave to edit scratch definitions"
            ));
        }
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
        self.checked = Some(checked);
        self.unavailable = missing;
        self.draft = next;
        Ok(())
    }

    pub(in crate::repl_core) fn repair_advice(&self) -> String {
        if self.unavailable.labels.is_empty() {
            return String::new();
        }
        let mut advice = format!(
            "unavailable in scratch: {}. Fix the saved code or revise the affected input.",
            self.unavailable.labels.join(", ")
        );
        if let Some(name) = self
            .draft
            .items
            .iter()
            .find(|item| self.unavailable.inputs.contains(&item.source))
            .and_then(|item| item.names.first())
        {
            advice.push_str(&format!(
                " Use :source {name} to inspect it or :undef {name} to remove it."
            ));
        }
        advice
    }

    pub(in crate::repl_core) fn unavailable_source(&self, name: &str) -> Option<&str> {
        let item = self
            .draft
            .items
            .iter()
            .find(|item| item.names.contains(name))?;
        self.unavailable.inputs.contains(&item.source).then(|| {
            item.binding
                .as_ref()
                .map_or(item.source.as_str(), |v| v.statement.as_str())
        })
    }
}

impl Scratch {
    fn recover(&self, saved: &Session) -> Result<(Session, Unavailable), String> {
        let order = self.order()?;
        let dependencies = self.dependencies()?;
        let mut working = Scratch::default();
        let mut checked = working.check(saved)?;
        let mut missing = Unavailable::default();
        for import in &self.imports {
            working.imports.push(import.clone());
            match working.check(saved) {
                Ok(next) => checked = next,
                Err(_) => {
                    working.imports.pop();
                    missing.inputs.insert(import.clone());
                    missing.labels.push(import.clone());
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
                if let Ok(next) = working.check(saved) {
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
