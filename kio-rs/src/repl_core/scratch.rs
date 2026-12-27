//! Scratch declarations are checked in dependency order. A recursive group
//! is one declaration for ordering, revision and removal.

mod bindings;
mod locations;
pub(super) use locations::Inputs;
mod recovery;
mod visit;

use super::session::Session;
use crate::ast::{Item, Module};
use crate::scope_walk::SourceBindingIndex;
use crate::tokens::{SourceReference, source_dependencies};
use bindings::Binding;

/// Only the checked tree contains implicit reads. Inspection uses the
/// original declarations and the inferred type of each prompt binding.
#[derive(Clone, Debug)]
pub(super) struct Value {
    pub statement: String,
    pub signature: String,
    pub ty: String,
}

use std::collections::BTreeSet;

/// Keep exactly what the user entered. Reordering never changes the order of
/// imports or splits a declaration that binds more than one name.
#[derive(Clone, Debug, Default)]
pub(super) struct Scratch {
    imports: Vec<String>,
    items: Vec<Definition>,
}

#[derive(Clone, Debug)]
struct Definition {
    names: BTreeSet<String>,
    source: String,
    binding: Option<Binding>,
    operator: bool,
}

impl Definition {
    fn from_item(item: &Item, source: &str) -> Self {
        let names = match item {
            Item::Equiv(e, _) => BTreeSet::from([e.name.clone()]),
            _ => crate::doc_entry::documented_entries_for_item(item)
                .into_iter()
                .map(|entry| entry.name().to_owned())
                .collect(),
        };
        Self {
            names,
            source: source.to_owned(),
            binding: None,
            operator: matches!(item, Item::Op(..) | Item::VariadicOperator(..)),
        }
    }

    fn label(&self) -> String {
        self.names.iter().cloned().collect::<Vec<_>>().join(", ")
    }
}

/// Experiments belong to the prompt. A failed revision cannot replace the
/// checked scope, and the saved program never depends on the experiments.
#[derive(Default)]
pub struct Prompt {
    draft: Scratch,
    checked: Option<Session>,
    unavailable: recovery::Unavailable,
    visiting: Option<Session>,
    imports: Vec<visit::VisitImport>,
}

fn names_in(module: &Module) -> BTreeSet<String> {
    crate::scope_walk::in_scope_candidates(module, u32::MAX)
        .into_iter()
        .chain(crate::scope_walk::type_candidates(module, u32::MAX))
        .map(|c| c.label)
        .collect()
}

impl Prompt {
    pub fn scope<'a>(&'a self, saved: &'a Session) -> &'a Session {
        if saved.current().is_some() {
            self.visiting.as_ref().unwrap_or(saved)
        } else {
            self.checked.as_ref().unwrap_or(saved)
        }
    }

    pub(super) fn scope_mut<'a>(&'a mut self, saved: &'a mut Session) -> &'a mut Session {
        if saved.current().is_some() {
            self.visiting.as_mut().unwrap_or(saved)
        } else {
            self.checked.as_mut().unwrap_or(saved)
        }
    }

    /// Prepare the empty scratch scope lazily, so entering a module or
    /// asking for help never needs a second package analysis.
    pub(super) fn prepare(&mut self, saved: &Session) -> Result<(), String> {
        if saved.current().is_none() && self.checked.is_none() && saved.analysis().is_some() {
            self.checked = Some(self.draft.check(saved)?);
        }
        Ok(())
    }

    pub(super) fn define(&mut self, saved: &Session, line: &str) -> Result<bool, String> {
        if saved.current().is_some() && self.try_import(saved, line)? {
            return Ok(true);
        }
        let session = self.scope(saved);
        let current = session.current().and_then(|path| session.module(path));
        let Some(next) = self
            .draft
            .propose(line, current.map(|entry| &entry.module))?
        else {
            return Ok(false);
        };
        self.apply(saved, next)?;
        Ok(true)
    }

    pub(super) fn undefine(
        &mut self,
        saved: &Session,
        name: &str,
        recursive: bool,
    ) -> Result<String, String> {
        let next = self.draft.without(name, recursive)?;
        let removed = self
            .draft
            .items
            .iter()
            .filter(|old| !next.items.iter().any(|d| d.names == old.names))
            .map(Definition::label)
            .collect::<Vec<_>>();
        self.apply(saved, next)?;
        Ok(format!("removed {}", removed.join(", ")))
    }
}

impl Scratch {
    /// A proposed revision remains separate from the session until the
    /// checker has accepted its complete program.
    fn propose(&self, input: &str, current: Option<&Module>) -> Result<Option<Self>, String> {
        let source = format!("mod scratch;\n{input}\n");
        let mut next = self.clone();
        // A revised body can use an operator entered later. Read only its
        // header here, then parse all bodies with the draft's grammar.
        let definition = match crate::pass::parser::parse_lazy(&source) {
            Ok(parsed) => match (
                parsed.module().imports.as_slice(),
                parsed.module().items.as_slice(),
            ) {
                ([], []) => return Ok(None),
                ([_], []) => {
                    next.imports.push(input.to_owned());
                    return Ok(Some(next));
                }
                ([], [item]) => Definition::from_item(item, input),
                _ => return Err("enter one import or declaration at a time".into()),
            },
            Err(_) => {
                let Some(binding) = Binding::parse(input, current) else {
                    return Ok(None);
                };
                Definition {
                    names: BTreeSet::from([binding.name.clone()]),
                    source: binding.declaration(),
                    binding: Some(binding),
                    operator: false,
                }
            }
        };
        if definition.names.is_empty() {
            return Err("the declaration has no name to revise".into());
        }
        match next
            .items
            .iter_mut()
            .find(|old| !old.names.is_disjoint(&definition.names))
        {
            Some(old) if old.names == definition.names => *old = definition,
            Some(old) => {
                return Err(format!(
                    "this would replace part of a declaration. Revise {} together or remove the declaration first",
                    old.label()
                ));
            }
            None => next.items.push(definition),
        }
        Ok(Some(next))
    }

    fn source(&self, name: &str, order: impl IntoIterator<Item = usize>) -> String {
        let mut source = format!("mod {name};\n");
        for input in self
            .imports
            .iter()
            .map(String::as_str)
            .chain(order.into_iter().map(|i| self.items[i].source.as_str()))
        {
            source.push_str(input);
            source.push('\n');
        }
        source
    }

    /// Analyse a revision in a private module alongside the exact saved
    /// inputs. A prompt cannot satisfy a missing import in the saved program.
    pub(super) fn check(&self, saved: &Session) -> Result<Session, String> {
        let (root, files) = saved.saved_sources()?;
        let mut occupied = std::collections::HashSet::new();
        for input in files
            .values()
            .chain(&self.imports)
            .chain(self.items.iter().map(|d| &d.source))
        {
            // Keep private qualifiers distinct even from authored text that
            // could appear in a diagnostic, including strings and comments.
            super::expr_query::collect_identifier_runs(input, &mut occupied);
        }
        let name = (0..=occupied.len())
            .map(|i| format!("_scratch{i}"))
            .find(|candidate| !occupied.contains(candidate))
            .expect("more candidate names than identifiers");
        let mut values = std::collections::BTreeMap::new();
        let mut inputs = Inputs::default();
        let mut source = format!("mod {name};\n");
        for import in &self.imports {
            let offset = inputs.append(import);
            inputs.record(source.len(), offset, import.len());
            source.push_str(import);
            source.push('\n');
        }
        let mut annotations = bindings::AnnotationImports {
            written: self.imports.len(),
            insertion: source.len(),
            reserved: occupied.into_iter().collect(),
            owners: Default::default(),
            aliases: Default::default(),
            text: String::new(),
        };
        let starts: Vec<_> = self
            .items
            .iter()
            .map(|item| {
                inputs.append(
                    item.binding
                        .as_ref()
                        .map_or(item.source.as_str(), |binding| &binding.statement),
                )
            })
            .collect();
        let order = self.order()?;
        for &i in &order {
            let item = &self.items[i];
            if let Some(binding) = &item.binding {
                let mut prefix = check_program(
                    &name,
                    root.clone(),
                    files.clone(),
                    source.clone(),
                    &annotations,
                    &mut inputs,
                )?;
                let open = ".() {\n";
                let probe = format!("{open}{}\n{}\n}}()", binding.statement, binding.name);
                let probe = bindings::read_bindings(&source, &probe, &values, true);
                let (modifier, ty, shown) =
                    binding.check(&mut prefix, &probe.text, &mut annotations)?;
                let id = &binding.name;
                source.push_str(modifier);
                source.push_str("fn ");
                inputs.record(source.len(), starts[i] + binding.name_start, id.len());
                source.push_str(&format!("{id}() -> {ty} {{\n"));
                probe.record(
                    &mut inputs,
                    source.len(),
                    starts[i],
                    open.len()..open.len() + binding.statement.len(),
                );
                source.push_str(&probe.text);
                source.push_str("\n}");
                values.insert(
                    id.clone(),
                    Value {
                        statement: binding.statement.clone(),
                        signature: format!("let {id}: {shown}"),
                        ty: shown,
                    },
                );
            } else {
                let expanded = bindings::read_bindings(&source, &item.source, &values, false);
                expanded.record(&mut inputs, source.len(), starts[i], 0..item.source.len());
                source.push_str(&expanded.text);
            }
            source.push('\n');
        }
        let mut checked = check_program(&name, root, files, source, &annotations, &mut inputs)?;
        inputs.shift_after(annotations.insertion, annotations.text.len());
        checked.inputs = Some(inputs.into());
        if !values.is_empty() {
            let original = self.source(&name, order);
            checked.original_scratch =
                Some(crate::pass::parser::parse(&original).map_err(|e| e.diag().1.to_owned())?);
        }
        checked.bindings = values;
        if !annotations.text.is_empty() {
            // Generated qualifiers may occur in signatures but must never be
            // in scope for a later expression, even if its author guesses one.
            let query = visit::scratch_query(&checked)?;
            checked.attach_inspection(&name, std::iter::empty(), query);
        }
        Ok(checked)
    }

    fn order(&self) -> Result<Vec<usize>, String> {
        self.dependencies()?.order().map_err(|cycle| {
            let path = cycle
                .into_iter()
                .map(|i| self.items[i].label())
                .collect::<Vec<_>>();
            format!(
                "dependency cycle: {}. Change one of these references and try again",
                path.join(" → ")
            )
        })
    }

    #[cfg(test)]
    fn ordered_source(&self, name: &str) -> Result<String, String> {
        Ok(self.source(name, self.order()?))
    }
    fn dependencies(&self) -> Result<Dependencies, String> {
        // Grammar must precede every body for this syntactic walk. The
        // checked module still places each implementation before its operator.
        let mut indices: Vec<_> = (0..self.items.len()).collect();
        indices.sort_by_key(|&i| !self.items[i].operator);
        let source = self.source("scratch", indices.iter().copied());
        let module = crate::pass::parser::parse(&source).map_err(|e| e.diag().1.to_owned())?;
        if module.items.len() != self.items.len() || module.imports.len() != self.imports.len() {
            return Err(
                "the declarations could not be read separately. Check their endings".into(),
            );
        }
        Dependencies::collect(&source, &module, &indices).map_err(|e| e.diag().1.to_owned())
    }

    pub(super) fn without(&self, name: &str, recursive: bool) -> Result<Self, String> {
        let Some(root) = self.items.iter().position(|item| item.names.contains(name)) else {
            return Err(format!(
                "no scratch definition named `{name}`. Use :scope to list names"
            ));
        };
        let affected = self.dependencies()?.affected(root);
        if !recursive && affected.len() > 1 {
            let users = affected
                .iter()
                .copied()
                .filter(|&i| i != root)
                .map(|i| self.items[i].label())
                .collect::<Vec<_>>();
            return Err(format!(
                "{} still {} on `{name}`. Revise {} first or use `:undef -r {name}` to remove them together",
                users.join(", "),
                if users.len() == 1 {
                    "depends"
                } else {
                    "depend"
                },
                if users.len() == 1 { "it" } else { "them" }
            ));
        }
        let items = self
            .items
            .iter()
            .enumerate()
            .filter(|(i, _)| !affected.contains(i))
            .map(|(_, item)| item.clone())
            .collect();
        Ok(Self {
            items,
            imports: self.imports.clone(),
        })
    }
}

fn check_program(
    name: &str,
    root: std::path::PathBuf,
    mut files: std::collections::BTreeMap<std::path::PathBuf, String>,
    mut source: String,
    annotations: &bindings::AnnotationImports,
    inputs: &mut Inputs,
) -> Result<Session, String> {
    source.insert_str(annotations.insertion, &annotations.text);
    let path = root.join(format!("{name}.kio"));
    if files.insert(path.clone(), source).is_some() {
        return Err("scratch module would mask an existing file".into());
    }
    let mut next = Session::new_in_memory(root, files);
    next.refresh().map_err(|failure| {
        let located = failure.primary_error();
        if located.file_path == path {
            let mut error = located.error.clone();
            if let crate::error::Error::Type(diag) = &mut error {
                let owners = annotations
                    .diagnostic_owners(&diag.message)
                    .with_scratch(name);
                owners.project_type_names(&mut diag.message);
                if let Some(extra) = &mut diag.extra {
                    for label in &mut extra.secondary {
                        owners.project_type_names(&mut label.text);
                    }
                    for text in extra.notes.iter_mut().chain(&mut extra.help) {
                        owners.project_type_names(text);
                    }
                }
            }
            // An error ends this draft. Successful prefixes keep recording
            // positions before the private imports are inserted.
            inputs.shift_after(annotations.insertion, annotations.text.len());
            let source =
                inputs.diagnostic_source(error.diagnostic_mut(), &path, &failure.sources[&path]);
            crate::diagnostic::render_with_sources(
                std::path::Path::new("__scratch__"),
                source,
                &failure.sources,
                None,
                &error,
                crate::diagnostic::ColorMode::Never,
            )
        } else {
            super::commands::render_failure(&failure, crate::diagnostic::ColorMode::Never)
        }
    })?;
    let closure = next.plan_load(name)?;
    next.commit_load(name, &closure);
    next.set_scratch(name.to_owned());
    Ok(next)
}

impl Session {
    pub(super) fn is_value(&self, name: &str) -> bool {
        if self.bindings.is_empty() {
            return false;
        }
        let Some(current) = self.current() else {
            return false;
        };
        if self.is_scratch(current) {
            return self.bindings.contains_key(name);
        }
        let Some((provider, key)) = name.split_once('.') else {
            return false;
        };
        self.module(current).is_some_and(|m|m.module.imports.iter().any(|i|{
            matches!(&i.kind,crate::ast::ImportKind::Qualified{path,alias}
                if alias==provider && self.binding(&super::commands::module_path_key(path),key).is_some())
        }))
    }
    pub(super) fn binding_expression(&self, input: &str) -> String {
        if self.bindings.is_empty() {
            return input.to_owned();
        }
        let module = self
            .current()
            .and_then(|name| self.module(name))
            .expect("scratch bindings require a checked module");
        let source = self
            .source_of(&module.file_path)
            .expect("checked scratch source");
        if self.is_scratch(&module.path) {
            bindings::read_bindings(source, input, &self.bindings, true).text
        } else {
            bindings::read_imported(&module.module, input, self)
        }
    }
}

/// Indices refer to the input items, including when a replacement must move
/// behind a helper entered later. Edges point from a caller to its helpers.
#[derive(Debug)]
pub(super) struct Dependencies {
    edges: Vec<Vec<usize>>,
}

impl Dependencies {
    fn collect(
        source: &str,
        module: &Module,
        indices: &[usize],
    ) -> Result<Self, crate::error::Error> {
        let bindings = SourceBindingIndex::new(module);
        let mut edges = vec![Vec::new(); module.items.len()];
        for reference in source_dependencies(source, module)? {
            if let Some((caller, helper)) = dependency(module, &bindings, &reference) {
                edges[indices[caller]].push(indices[helper]);
            }
        }
        super::operator_refs::local_dependencies(module, |caller, helper| {
            edges[indices[caller]].push(indices[helper]);
        });
        for row in &mut edges {
            row.sort_unstable();
            row.dedup();
        }
        Ok(Self { edges })
    }

    pub(super) fn order(&self) -> Result<Vec<usize>, Vec<usize>> {
        crate::pass::resolve::dependency_order(&self.edges)
    }

    /// Include the starting item and exactly its transitive callers.
    pub(super) fn affected(&self, item: usize) -> BTreeSet<usize> {
        let mut callers = vec![vec![]; self.edges.len()];
        for (caller, dependencies) in self.edges.iter().enumerate() {
            for &helper in dependencies {
                callers[helper].push(caller);
            }
        }
        let mut affected = BTreeSet::new();
        let mut todo = vec![item];
        while let Some(next) = todo.pop() {
            if affected.insert(next) {
                todo.extend(&callers[next]);
            }
        }
        affected
    }
}

fn dependency(
    module: &Module,
    bindings: &SourceBindingIndex<'_>,
    reference: &SourceReference,
) -> Option<(usize, usize)> {
    let (caller, helper) = bindings.scratch_dependency(reference)?;
    if caller == helper
        && matches!(
            module.items[caller],
            Item::RecGroup(..) | Item::TypeRecGroup(..)
        )
    {
        return None;
    }
    Some((caller, helper))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_is_atomic_and_retraction_follows_users_only() {
        let mut draft = Scratch::default();
        for input in [
            "fn a() -> . { () }",
            "fn caller() -> . { a() }",
            "fn b() -> . { () }",
            "fn a() -> . { b() }",
        ] {
            draft = draft.propose(input, None).unwrap().unwrap();
        }
        let accepted = draft.ordered_source("probe").unwrap();
        assert!(accepted.find("fn b").unwrap() < accepted.find("fn a").unwrap());
        assert!(accepted.find("fn a").unwrap() < accepted.find("fn caller").unwrap());
        assert_eq!(accepted.matches("fn a").count(), 1);
        let cyclic = draft.propose("fn b() -> . { a() }", None).unwrap().unwrap();
        assert!(
            cyclic
                .ordered_source("probe")
                .unwrap_err()
                .contains("a → b → a")
        );
        let rejection = draft.without("a", false).unwrap_err();
        assert!(rejection.contains("caller") && rejection.contains(":undef -r a"));
        assert_eq!(draft.ordered_source("probe").unwrap(), accepted);
        let retained = draft
            .without("a", true)
            .unwrap()
            .ordered_source("probe")
            .unwrap();
        assert_eq!(retained, "mod probe;\nfn b() -> . { () }\n");
    }

    #[test]
    fn contextual_calls_do_not_become_declarations() {
        for call in ["fn(())", "let(())", "import(())"] {
            assert!(
                Scratch::default().propose(call, None).unwrap().is_none(),
                "{call}"
            );
        }
    }

    #[test]
    fn checked_scratch_is_private_and_rechecked_after_a_replacement() {
        use super::super::{commands::Command, highlight::Palette};
        use std::collections::BTreeMap;
        let root = std::path::PathBuf::from("/demo");
        let files = BTreeMap::from([
            (
                root.join("billing.kio"),
                "mod billing; pub host type Money role(str);".into(),
            ),
            (root.join("_scratch0.kio"), "mod _scratch0;".into()),
        ]);
        let mut saved = Session::new_in_memory(root, files);
        saved.refresh().unwrap();
        let mut draft = Scratch::default();
        for input in [
            "import billing {type Money}",
            r#"pure fn currency() -> Money { "USD" }"#,
            "pure fn invoice() -> Money { currency() }",
            r#"pure fn euro() -> Money { "EUR" }"#,
        ] {
            draft = draft.propose(input, None).unwrap().unwrap();
        }
        let invoice = |scope: &mut Session| {
            Command::Normalize("invoice()".into())
                .run(
                    scope,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output
        };
        let mut accepted = draft.check(&saved).unwrap();
        assert_eq!(invoice(&mut accepted).trim(), "\"USD\"");
        let rejected = draft
            .propose("pure fn currency() -> Money { () }", None)
            .unwrap()
            .unwrap();
        assert!(rejected.check(&saved).is_err());
        assert_eq!(invoice(&mut accepted).trim(), "\"USD\"");
        let revised = draft
            .propose("pure fn currency() -> Money { euro() }", None)
            .unwrap()
            .unwrap();
        let mut changed = revised.check(&saved).unwrap();
        assert_eq!(invoice(&mut changed).trim(), "\"EUR\"");
        assert_eq!(invoice(&mut accepted).trim(), "\"USD\"");
        assert_eq!(saved.package_module_paths(), ["_scratch0", "billing"]);
        assert!(saved.current().is_none());
    }

    fn plan(source: &str) -> Dependencies {
        let source = format!("mod demo; {source}");
        let module = crate::pass::parser::parse(&source).unwrap();
        let indices: Vec<_> = (0..module.items.len()).collect();
        Dependencies::collect(&source, &module, &indices).unwrap()
    }

    #[test]
    fn a_later_helper_moves_before_its_consumers() {
        let graph = plan(
            "pure fn run() -> . { revised() }
            pure fn revised() -> . { helper() }
            pure fn helper() -> . { () }",
        );
        assert_eq!(graph.order(), Ok(vec![2, 1, 0]));
        assert_eq!(graph.affected(1), BTreeSet::from([0, 1]));
        assert_eq!(graph.affected(2), BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn types_locals_and_imports_keep_their_own_bindings() {
        let graph = plan(
            "import dep as d;
            fn take[T](helper: T) -> T { helper }
            fn nested() -> . { let helper = (); helper }
            fn from_dep() -> . { d.helper() }
            fn pass(value: T) -> T { value }
            type T = .;
            fn helper() -> . { () }",
        );
        assert_eq!(graph.affected(5), BTreeSet::from([5]));
        assert_eq!(graph.affected(4), BTreeSet::from([3, 4]));
        assert_eq!(graph.order(), Ok(vec![0, 1, 2, 4, 3, 5]));
    }

    #[test]
    fn cycle_reports_only_the_closed_path() {
        let graph = plan(
            "fn outside() -> . { a() }
            fn a() -> . { b() }
            fn b() -> . { a() }",
        );
        assert_eq!(graph.order(), Err(vec![1, 2, 1]));
        assert_eq!(plan("fn x() -> . { x() }").order(), Err(vec![0, 0]));
    }

    /// Compare every graph through four nodes with reachability computed by
    /// transitive closure, independent of the traversal used in the prompt.
    #[test]
    fn plans_match_reachability_including_self_edges() {
        for n in 0..=4 {
            for bits in 0..1u32 << (n * n) {
                let mut reach = [[false; 4]; 4];
                let mut graph = Dependencies {
                    edges: vec![vec![]; n],
                };
                for (i, targets) in graph.edges.iter_mut().enumerate() {
                    for (j, reachable) in reach[i].iter_mut().take(n).enumerate() {
                        if bits & (1 << (i * n + j)) != 0 {
                            targets.push(j);
                            *reachable = true;
                        }
                    }
                }
                for k in 0..n {
                    for i in 0..n {
                        for j in 0..n {
                            reach[i][j] |= reach[i][k] && reach[k][j];
                        }
                    }
                }
                let cyclic = (0..n).any(|i| reach[i][i]);
                match graph.order() {
                    Ok(order) => {
                        assert!(!cyclic);
                        let mut checked = BTreeSet::new();
                        for i in order {
                            assert!(graph.edges[i].iter().all(|p| checked.contains(p)));
                            assert!(checked.insert(i));
                        }
                        assert_eq!(checked.len(), n);
                    }
                    Err(cycle) => {
                        assert!(cyclic);
                        assert!(cycle.len() >= 2);
                        assert_eq!(cycle.first(), cycle.last());
                        assert!(
                            cycle
                                .windows(2)
                                .all(|pair| graph.edges[pair[0]].contains(&pair[1]))
                        );
                    }
                }
                for (removed, _) in graph.edges.iter().enumerate() {
                    let expected = (0..n)
                        .filter(|&i| i == removed || reach[i][removed])
                        .collect();
                    assert_eq!(graph.affected(removed), expected);
                }
            }
        }
    }

    #[test]
    fn removal_follows_both_arms_of_a_diamond() {
        let graph = plan(
            "fn base() -> . { () }
            fn left() -> . { base() }
            fn right() -> . { base() }
            fn top() -> . { let x = left(); right() }
            fn unrelated() -> . { () }",
        );
        assert_eq!(graph.affected(0), BTreeSet::from([0, 1, 2, 3]));
        assert_eq!(graph.affected(1), BTreeSet::from([1, 3]));
    }
}
