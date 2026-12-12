//! A single operator use folded with the current declaration headers. The
//! compiler supplies the actual calls and thunk wrappers. Distinct unit leaves
//! carry the written operand spans without feeding the edited expression back
//! into its own expected type.

use super::*;
use std::collections::HashSet;

pub(crate) struct OperandFold {
    pub expr: Expr,
    pub targets: HashMap<Vec<String>, ResolvedCallableTarget>,
}

fn decl_key(item: &Item) -> Option<OperatorDispatchKey> {
    match item {
        Item::Op(op, _) => Some(OperatorDispatchKey::from_body(&op.body)),
        Item::VariadicOperator(op, _) => Some(OperatorDispatchKey::from_variadic(op)),
        _ => None,
    }
}

fn retain_operator(module: &mut Module, selected: Option<&OperatorDispatchKey>) {
    module
        .items
        .retain(|i| decl_key(i).is_none_or(|k| Some(&k) == selected));
    for import in &mut module.imports {
        if let ImportKind::Selective { items, .. } = &mut import.kind {
            items.retain(|i| match i {
                ImportItem::OperatorPattern { grammar, alias, .. } => {
                    let local = alias.as_ref().map_or(grammar, |a| &a.local);
                    Some(&local.dispatch_key()) == selected
                }
                _ => true,
            });
        }
    }
}

fn handler_paths(item: &Item) -> Vec<&LexicalCallablePath> {
    match item {
        Item::Op(op, _) => {
            let OpBody::Normal { function, .. } = &op.body;
            vec![function]
        }
        Item::VariadicOperator(op, _) => std::iter::once(&op.spec.initializer)
            .chain(std::iter::once(&op.spec.step))
            .chain(op.spec.finalize.iter())
            .map(|call| &call.path)
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn fold_operands(
    module: &Module,
    expression: &Expr,
    load: &dyn Fn(&str) -> Option<Module>,
) -> Option<OperandFold> {
    let Expr::OpChain { kind, meta, .. } = expression else {
        return None;
    };
    let key = match kind {
        OpChainKind::Normal { pattern, .. } => OperatorDispatchKey::from_pattern(pattern),
        OpChainKind::Variadic { open_tokens, .. } => OperatorDispatchKey {
            expr_start: true,
            leading_run: open_tokens.clone(),
        },
    };
    let mut consumer = module.clone();
    retain_operator(&mut consumer, Some(&key));
    let mut modules = vec![(PathBuf::new(), consumer)];
    let mut owners = Vec::new();
    for import in &modules[0].1.imports {
        if let ImportKind::Selective { from, items } = &import.kind {
            for item in items {
                if let ImportItem::OperatorPattern { grammar, .. } = item {
                    owners.push((module_path_str(from), grammar.dispatch_key()));
                }
            }
        }
    }
    let owner = match owners.as_slice() {
        [] => 0,
        [(name, key)] if !modules[0].1.items.iter().any(|i| decl_key(i).is_some()) => {
            let mut provider = load(name)?;
            retain_operator(&mut provider, Some(key));
            modules.push((PathBuf::new(), provider));
            1
        }
        _ => return None,
    };
    let selected = &modules[owner].1;
    let mut decls = selected
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| decl_key(i).is_some());
    let (index, decl) = decls.next()?;
    if decls.next().is_some() {
        return None;
    }
    let paths = handler_paths(decl);
    let mut deps = HashSet::new();
    for imp in &selected.imports {
        match &imp.kind {
            ImportKind::Qualified { path, alias }
                if paths
                    .iter()
                    .any(|p| p.first().is_some_and(|head| head == alias)) =>
            {
                deps.insert(module_path_str(path));
            }
            ImportKind::Selective { from, items }
                if paths.iter().any(|p| {
                    items.iter().any(|i| {
                        i.as_local_name()
                            .is_some_and(|n| p.first().is_some_and(|head| head == n))
                    })
                }) =>
            {
                deps.insert(module_path_str(from));
            }
            _ => {}
        }
    }
    for path in deps {
        if !modules
            .iter()
            .any(|(_, m)| module_path_str(&m.path) == path)
        {
            let mut provider = load(&path)?;
            retain_operator(&mut provider, None);
            modules.push((PathBuf::new(), provider));
        }
    }
    let package = PackageOpScope::from_modules_named(&modules, None).ok()?;
    let (scope, _) = build_module_scope(&modules[0].1, &package, false).ok()?;
    let actual = package.resolved_callable_targets(&modules[owner].1, index);
    let routed: Vec<&LexicalCallablePath> = match kind {
        OpChainKind::Normal { .. } => vec![
            &scope
                .normal
                .get(&(key.leading_run, key.expr_start))?
                .function,
        ],
        OpChainKind::Variadic { .. } => {
            let spec = &scope.variadic.get(&key.leading_run)?.spec;
            std::iter::once(&spec.initializer)
                .chain(std::iter::once(&spec.step))
                .chain(spec.finalize.iter())
                .map(|call| &call.path)
                .collect()
        }
    };
    let targets = routed
        .into_iter()
        .zip(actual)
        .map(|(p, t)| (p.iter().map(|s| s.name.clone()).collect(), t.clone()))
        .collect();
    let mut marked = kind.clone();
    let operands = match &mut marked {
        OpChainKind::Normal { slots, .. } => slots,
        OpChainKind::Variadic { elements, .. } => elements,
    };
    for expr in operands {
        *expr = Expr::Unit {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            meta: Meta::new(expr.span()),
        };
    }
    let expr = resolve_op_chain(
        Expr::OpChain {
            kind: marked,
            occurrence: Default::default(),
            meta: meta.clone(),
            ext: (),
        },
        &scope,
    )
    .ok()?;
    Some(OperandFold { expr, targets })
}
