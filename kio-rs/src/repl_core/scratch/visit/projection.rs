//! An expression entered during inspection is downstream of both the
//! inspected module and any modules imported at the prompt. In particular,
//! scratch may itself depend on the inspected module. Inserting an import
//! into the file would reverse that edge and could create a cycle.
//!
//! Check a private child module instead. Its inputs are copies solely for
//! this query. Give the child access to the parent's private declarations
//! using ordinary subtree visibility. All nominal types retain their owner.
//! Source display and declaration lookup use the unmodified originals.

use super::{Session, VisitImport};
use crate::ast::{Item, Labels, Module, Newtype, TypeRecMember, Visibility};
use crate::doc_entry::DocEntry;
use crate::pretty::{pretty_import, pretty_module};

pub(super) fn inherited(scope: &Session, imports: &[VisitImport]) -> Vec<String> {
    let current = scope.current().expect("a visit has a module");
    let parent = &scope
        .module(current)
        .expect("a visit loaded its module")
        .module;
    let mut inputs = Vec::new();
    let visible = scope
        .original_scratch
        .as_ref()
        .filter(|_| scope.is_scratch(current))
        .map_or(parent.imports.len(), |module| module.imports.len());
    for import in &parent.imports[..visible] {
        inputs.push(pretty_import(import));
    }
    let selectors = crate::doc_entry::documented_items_module(parent)
        .into_iter()
        .filter(|entry| !scope.is_initializer(current, entry.name()))
        .map(|entry| match entry {
            DocEntry::Op(_, name) | DocEntry::VariadicOperator(_, name) => name,
            DocEntry::HostFn(_) => format!("fn {}", entry.name()),
            DocEntry::HostType(_) => format!("type {}", entry.name()),
            _ => format!("{} {}", entry.kind(), entry.name()),
        })
        .collect::<Vec<_>>();
    if !selectors.is_empty() {
        inputs.push(format!("import {current} {{ {} }}\n", selectors.join("; ")));
    }
    for import in imports {
        inputs.push(pretty_import(&import.clause));
    }
    inputs
}

pub(super) fn query_scope(
    scope: &Session,
    imports: &[VisitImport],
    scratch: Option<&Session>,
    draft: &super::Scratch,
) -> Result<Session, String> {
    if let Some(shared) = scratch {
        for import in imports.iter().filter(|i| !i.scratch) {
            let path = match &import.clause.kind {
                crate::ast::ImportKind::Qualified { path, .. }
                | crate::ast::ImportKind::Selective { from: path, .. } => path,
                _ => continue,
            };
            if shared.is_scratch(&super::module_path_key(path)) {
                return Err("use import __scratch__ as s; to access scratch".into());
            }
        }
    }
    let current = scope.current().expect("a visit has a module");
    let entry = scope.module(current).expect("a visit loaded its module");
    let mut parent = entry.module.clone();
    let (root, mut files) = scope.saved_sources()?;
    // The saved package has already passed bridge validation. Its host
    // interface excludes prompt-only declarations, even when a recursive
    // glob happens to include the private child used for evaluation.
    if let Some(pkg) = scope
        .analysis()
        .and_then(|a| a.root_package_lowered.package_file())
        && let Some(bridge) = &pkg.package_file.bridge
    {
        let span = bridge.span;
        let source = files.get_mut(&pkg.file_path).expect("checked manifest");
        source.replace_range(span.start as usize..span.end as usize, "");
    }
    let subtree = Visibility::PublicIn(parent.path.clone());
    expose(&mut parent, &subtree, |name| {
        !scope.is_initializer(current, name)
    });
    files.insert(entry.file_path.clone(), pretty_module(&parent));
    if let Some(scratch) = scratch {
        let provider = scratch
            .current()
            .and_then(|key| scratch.module(key))
            .expect("checked scratch");
        // The public scope omits private imports used in generated headers.
        let mut module = scratch.parse_saved_module(&provider.path)?.module;
        expose(&mut module, &Visibility::Public, |name| {
            !scratch.is_initializer(&provider.path, name)
        });
        files.insert(provider.file_path.clone(), pretty_module(&module));
    }
    // A generated child must not accidentally enter a pre-existing
    // subtree and gain access to its restricted declarations.
    let mut reserved = std::collections::HashSet::new();
    for text in files
        .values()
        .chain(&draft.inherited)
        .chain(draft.items.iter().map(|item| &item.source))
    {
        crate::repl_core::expr_query::collect_identifier_runs(text, &mut reserved);
    }
    let child = (0..=reserved.len())
        .map(|n| format!("_visit{n}"))
        .find(|name| !reserved.contains(name))
        .expect("more names than identifiers");
    let path = format!("{current}/{child}");
    if !draft.items.is_empty() {
        let mut values = std::collections::BTreeMap::new();
        if let Some(scratch) = scratch {
            for import in imports.iter().filter(|import| import.scratch) {
                if let crate::ast::ImportKind::Qualified { alias, .. } = &import.clause.kind {
                    for (name, binding) in &scratch.bindings {
                        values.insert(format!("{alias}.{name}"), binding.clone());
                    }
                }
            }
        }
        return draft.check_at(
            root,
            files,
            path,
            values,
            reserved.into_iter().collect(),
            scratch,
        );
    }
    let source = format!("mod {path};\n{}\n", draft.inherited.join("\n"));
    let file =
        crate::file_kind::PackageSources::from_paths(&root, files.keys()).prompt_path(&root, &path);
    files.insert(file.clone(), source);
    let mut query = Session::new_in_memory(root, files);
    query
        .check_prompt(&file)
        .map_err(|e| crate::repl_core::commands::prompt_diagnostic(&e.primary_error().error))?;
    let closure = query.plan_load(&path)?;
    query.commit_load(&path, &closure);
    Ok(query)
}

fn expose(module: &mut Module, access: &Visibility, visible: impl Fn(&str) -> bool) {
    let allow = |vis: &mut Visibility| {
        if matches!(vis, Visibility::Private) {
            *vis = access.clone()
        }
    };
    let nominal = |ty: &mut Newtype| {
        allow(&mut ty.vis);
        allow(&mut ty.constructor.vis);
        allow(&mut ty.projector.vis);
    };
    let compact = |ty: &mut Labels| {
        allow(&mut ty.vis);
        for label in ty.entries.iter_mut().chain(
            ty.type_alias_arms
                .iter_mut()
                .flatten()
                .flat_map(|arm| &mut arm.entries),
        ) {
            if let Some(members) = &mut label.members {
                allow(&mut members.constructor.vis);
                allow(&mut members.projector.vis);
            }
        }
    };
    for item in &mut module.items {
        match item {
            Item::FnDef(f) if visible(&f.name) => allow(&mut f.vis),
            Item::FnDef(_) => {}
            Item::RecGroup(group, _) => group.members.iter_mut().for_each(|m| allow(&mut m.vis)),
            Item::TypeRecGroup(group) => {
                for m in &mut group.members {
                    match m {
                        TypeRecMember::Newtype(ty) => nominal(ty),
                        TypeRecMember::TypeAlias(t) => allow(&mut t.vis),
                        TypeRecMember::Labels(ty, _) => compact(ty),
                    }
                }
            }
            Item::TypeAlias(t) => allow(&mut t.vis),
            Item::LiteralAlias(l, _) => allow(&mut l.vis),
            Item::Newtype(ty) => nominal(ty),
            Item::Labels(ty, _) => compact(ty),
            Item::Macro(m, _) => allow(&mut m.vis),
            Item::Op(op, _) => allow(&mut op.vis),
            Item::VariadicOperator(op, _) => allow(&mut op.vis),
            Item::HostType(_) | Item::HostFn(_) | Item::Equiv(..) => {}
        }
    }
}
