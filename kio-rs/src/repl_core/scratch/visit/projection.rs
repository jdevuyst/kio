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

pub(super) fn query_scope(
    scope: &Session,
    imports: &[VisitImport],
    scratch: Option<&Session>,
) -> Result<Session, String> {
    let current = scope.current().expect("a visit has a module");
    let entry = scope.module(current).expect("a visit loaded its module");
    let mut parent = entry.module.clone();
    let (root, mut files) = scope.saved_sources()?;
    let path = (0..=files.len())
        .map(|n| format!("{current}/_visit{n}"))
        .find(|key| !files.contains_key(&root.join(format!("{key}.kio"))))
        .expect("more names than files");
    let mut source = format!("mod {path};\n");
    let visible = scope
        .original_scratch
        .as_ref()
        .filter(|_| scope.is_scratch(current))
        .map_or(parent.imports.len(), |module| module.imports.len());
    for import in &parent.imports[..visible] {
        source.push_str(&pretty_import(import));
        source.push('\n');
    }
    let selectors = crate::doc_entry::documented_items_module(&parent)
        .into_iter()
        .map(|entry| match entry {
            DocEntry::Op(_, name) | DocEntry::VariadicOperator(_, name) => name,
            DocEntry::HostFn(_) => format!("fn {}", entry.name()),
            DocEntry::HostType(_) => format!("type {}", entry.name()),
            _ => format!("{} {}", entry.kind(), entry.name()),
        })
        .collect::<Vec<_>>();
    if !selectors.is_empty() {
        source.push_str(&format!(
            "import {current} {{ {} }}\n",
            selectors.join("; ")
        ));
    }
    let subtree = Visibility::PublicIn(parent.path.clone());
    expose(&mut parent, &subtree);
    files.insert(entry.file_path.clone(), pretty_module(&parent));
    if let Some(scratch) = scratch {
        let provider = scratch
            .current()
            .and_then(|key| scratch.module(key))
            .expect("checked scratch");
        // The public scope omits private imports used in generated headers.
        let mut module = scratch.parse_saved_module(&provider.path)?.module;
        expose(&mut module, &Visibility::Public);
        files.insert(provider.file_path.clone(), pretty_module(&module));
    }
    for import in imports {
        source.push_str(&pretty_import(&import.clause));
        source.push('\n');
    }
    files.insert(root.join(format!("{path}.kio")), source);
    let mut query = Session::new_in_memory(root, files);
    query
        .refresh()
        .map_err(|e| e.primary_error().error.diag().1.to_owned())?;
    let closure = query.plan_load(&path)?;
    query.commit_load(&path, &closure);
    Ok(query)
}

fn expose(module: &mut Module, access: &Visibility) {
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
            Item::FnDef(f) => allow(&mut f.vis),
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
