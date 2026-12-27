//! A prompt binding uses ordinary Kio let inference. Its initializer is
//! checked at the declaration site, outside the scope of any later caller.

use super::super::{commands, expr_query, session::Session};
use super::locations::Expansion;
use crate::ast::{Expr, Import, ImportKind, Item, Lowered, Module, Type};
use crate::pass::parser::parse;
use crate::pass::typecheck_core::{PrimeTypeRequalifier, display_type};
use crate::scope_walk::SourceBindingIndex;
use crate::tokens::source_dependencies;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(super) struct Binding {
    pub name: String,
    pub statement: String,
    pub name_start: usize,
}

pub(super) struct AnnotationImports {
    pub written: usize,
    pub insertion: usize,
    pub reserved: BTreeSet<String>,
    pub text: String,
    pub owners: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, String>,
}

pub(super) struct DiagnosticOwners<'a>(BTreeMap<&'a str, &'a str>);

fn type_heads(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let separator = |ch: char| ch != '_' && !ch.is_ascii_alphanumeric();
    text.match_indices('.').filter_map(move |(dot, _)| {
        let alias = text[..dot].rsplit(separator).next()?;
        let leaf = text[dot + 1..].split(separator).next()?;
        let start = dot - alias.len();
        (!alias.is_empty()
            && !text[..start].ends_with('.')
            && crate::naming::is_type_reference_name(leaf))
        .then_some((start, alias))
    })
}

impl AnnotationImports {
    /// The checker sees two distinct qualifiers until the generated one
    /// is projected. Choose names for the entire diagnostic before editing.
    pub(super) fn diagnostic_owners(&self, message: &str) -> DiagnosticOwners<'_> {
        let mut names: BTreeMap<_, _> = self
            .owners
            .iter()
            .map(|(generated, owner)| (generated.as_str(), owner.as_str()))
            .collect();
        if type_heads(message).any(|(_, alias)| {
            self.owners
                .get(alias)
                .is_some_and(|owner| self.aliases.get(owner).is_some_and(|path| path != owner))
        }) {
            // Resolve all aliases in one pass so a chain of aliases
            // does not reinterpret a module name a second time.
            names.extend(
                self.aliases
                    .iter()
                    .map(|(alias, owner)| (alias.as_str(), owner.as_str())),
            );
        }
        DiagnosticOwners(names)
    }
}

impl<'a> DiagnosticOwners<'a> {
    pub(super) fn with_scratch(mut self, key: &'a str) -> Self {
        self.0.insert(key, "__scratch__");
        self
    }

    pub(super) fn project_type_names(&self, text: &mut String) {
        if self.0.is_empty() {
            return;
        }
        let replacements: Vec<_> = type_heads(text)
            .filter_map(|(start, alias)| Some((start..start + alias.len(), *self.0.get(alias)?)))
            .collect();
        for (range, owner) in replacements.into_iter().rev() {
            text.replace_range(range, owner);
        }
    }
}

impl Binding {
    /// A complete statement must occupy exactly one let node. A call such
    /// as let(()) is still an expression, as it is in a source file.
    pub(super) fn parse(input: &str, current: Option<&Module>) -> Option<Self> {
        use crate::pass::parser::{ToolingSyntax, expression_parse_context, probe_tooling};

        let prefix = ".() {\n";
        let wrapped = format!("{prefix}{input}\n()\n}}\n");
        let context = current.map(expression_parse_context).transpose().ok()?;
        let probe = probe_tooling(&wrapped, None, None, context.as_ref());
        if probe.lexical_error.is_some() {
            return None;
        }
        let ToolingSyntax::Expression(Expr::FnExpr { body, .. }) = probe.syntax? else {
            return None;
        };
        let Expr::Let {
            name,
            name_span,
            body,
            pattern: None,
            ..
        } = body.as_ref()
        else {
            return None;
        };
        if name == "_"
            || !matches!(body.as_ref(), Expr::Unit { .. })
            || (body.span().start as usize) < prefix.len() + input.len()
        {
            return None;
        }
        Some(Self {
            name: name.clone(),
            statement: input.to_owned(),
            name_start: name_span.start as usize - prefix.len(),
        })
    }

    /// For ordering purposes the binder introduces one value and its
    /// initializer is a normal function body. This is never evaluated.
    pub(super) fn declaration(&self) -> String {
        format!("fn {}() {{\n{}\n()\n}}", self.name, self.statement)
    }

    pub(super) fn check(
        &self,
        scope: &mut Session,
        probe: &str,
        annotations: &mut AnnotationImports,
    ) -> Result<(&'static str, String, String), String> {
        let render = |mut error: expr_query::ReplExprQueryError| {
            if let expr_query::ReplExprQueryError::Query(expr_query::ExprQueryError::TypeError(
                message,
            )) = &mut error
            {
                annotations
                    .diagnostic_owners(message)
                    .project_type_names(message);
            }
            commands::render_expr_error(&error)
        };
        let result = expr_query::query_expr_for_repl(scope, probe).map_err(render)?;
        let purity = expr_query::query_expr_purity_for_repl(scope, probe).map_err(render)?;
        let modifier = match purity {
            expr_query::PurityVerdict::Pure => "pure ",
            expr_query::PurityVerdict::Impure => "",
        };
        let current = scope.current().expect("the query has a current module");
        let module = &scope
            .module(current)
            .expect("the checked scratch module is present")
            .module;
        let written = &module.imports[..annotations.written];
        let mut ty = result.ty;
        protect_type_binders(&mut ty, |path| {
            respell_type(path, current, written, None, &mut |_| None)
        });
        let mut shown = ty.clone();
        respell_type(&mut shown, current, written, None, &mut |_| None);
        let mut qualifier = None;
        respell_type(&mut ty, current, written, None, &mut |owner| {
            let imports = qualifier.get_or_insert_with(|| {
                let checked = scope
                    .analysis()
                    .and_then(|analysis| analysis.root_package_lowered.module(current))
                    .expect("checked scratch prefix");
                PrimeTypeRequalifier::new(&checked.module)
            });
            let alias = imports.ensure_module_import_avoiding(owner, &annotations.reserved);
            if annotations.owners.is_empty() {
                for import in written {
                    if let ImportKind::Qualified { path, alias } = &import.kind {
                        annotations.aliases.insert(
                            alias.clone(),
                            commands::module_path_key(path).replace('/', "."),
                        );
                    }
                }
            }
            annotations
                .owners
                .insert(alias.clone(), owner.replace('/', "."));
            Some(alias)
        });
        if let Some(mut qualifier) = qualifier {
            for import in qualifier.take_imports() {
                annotations
                    .text
                    .push_str(&crate::pretty::pretty_import(&import));
                annotations.text.push('\n');
            }
        }
        Ok((modifier, display_type(&ty), display_type(&shown)))
    }
}

/// Keep a projected nominal such as `provider.Text` selected as `A`
/// free under a surrounding `[A]`. Rename only parameters whose own
/// bodies introduce a bare type of the same name.
fn protect_type_binders(ty: &mut Type<Lowered>, project: impl FnMut(&mut Type<Lowered>)) {
    use crate::pass::typecheck_core::{collect_free_type_vars, fresh_type_var, subst_type};
    use crate::pass::visit_mut::{TypecheckVisitMut, walk_type};
    use std::collections::{HashMap, HashSet};

    struct Binders<F> {
        project: F,
        bare: HashSet<String>,
        bound: HashSet<String>,
    }
    impl<F: FnMut(&mut Type<Lowered>)> TypecheckVisitMut<Lowered> for Binders<F> {
        fn visit_type(&mut self, ty: &mut Type<Lowered>) {
            if let Type::Forall { param, body, .. } = ty {
                let outer = std::mem::take(&mut self.bare);
                self.bound.insert(param.name.clone());
                self.visit_type(body);
                if self.bare.contains(&param.name) {
                    let mut taken = self.bound.clone();
                    taken.extend(self.bare.iter().cloned());
                    collect_free_type_vars(body, &mut taken);
                    let fresh = fresh_type_var(&param.name, &taken);
                    let replacement = Type::synth_path(vec![fresh.clone()], Vec::new(), param.span);
                    **body = subst_type(body, &HashMap::from([(param.name.clone(), replacement)]));
                    self.bound.insert(fresh.clone());
                    param.rename(fresh);
                }
                self.bare.extend(outer);
                return;
            }
            if !self.bound.is_empty()
                && let Type::Path { segments, meta, .. } = ty
                && segments.len() > 1
            {
                let mut path = Type::synth_path_segments(segments.clone(), Vec::new(), meta.span);
                (self.project)(&mut path);
                if let Type::Path { segments, .. } = path
                    && let [bare] = segments.as_slice()
                {
                    self.bare.insert(bare.name.clone());
                }
            }
            walk_type(self, ty);
        }
    }
    Binders {
        project,
        bare: HashSet::new(),
        bound: HashSet::new(),
    }
    .visit_type(ty);
}

impl Session {
    pub(in crate::repl_core) fn show_scratch_owner(
        &self,
        diagnostic: &crate::error::Diagnostic,
        message: &mut String,
    ) {
        if let Some(key) = self.scratch_key()
            && diagnostic
                .extra
                .as_ref()
                .is_some_and(|extra| extra.displayed_type_owners.contains(key))
        {
            DiagnosticOwners(BTreeMap::new())
                .with_scratch(key)
                .project_type_names(message);
        }
    }

    /// Preserve the usual canonical paths for saved modules. Only the
    /// scratch key is private to this snapshot and has to be projected.
    pub(in crate::repl_core) fn displayed_type(&self, ty: &Type<Lowered>) -> String {
        if let Some(key) = self.scratch_key()
            && let Some(current) = self.current()
            && let Some(entry) = self.module(current)
        {
            let mut shown = ty.clone();
            protect_type_binders(&mut shown, |path| {
                respell_type(path, current, &entry.module.imports, Some(key), &mut |_| {
                    None
                })
            });
            respell_type(
                &mut shown,
                current,
                &entry.module.imports,
                Some(key),
                &mut |_| None,
            );
            display_type(&shown)
        } else {
            display_type(ty)
        }
    }
}

/// User-facing types keep canonical paths when no visible spelling exists.
/// A generated function header must instead bind every such provider.
fn respell_type(
    ty: &mut Type<Lowered>,
    current: &str,
    imports: &[Import],
    only: Option<&str>,
    missing: &mut impl FnMut(&str) -> Option<String>,
) {
    match ty {
        Type::Unit { .. } | Type::Bottom { .. } | Type::Infer { .. } | Type::Goal { .. } => {}
        Type::Function {
            param: left,
            ret: right,
            ..
        }
        | Type::Product { left, right, .. }
        | Type::Sum { left, right, .. } => {
            respell_type(left, current, imports, only, missing);
            respell_type(right, current, imports, only, missing);
        }
        Type::Forall { body, .. } => respell_type(body, current, imports, only, missing),
        Type::Path { segments, args, .. } => {
            for ty in args {
                respell_type(ty, current, imports, only, missing);
            }
            let Some((last, owner)) = segments.split_last() else {
                return;
            };
            if owner.is_empty() {
                return;
            }
            let owner = owner
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("/");
            let mut last = last.clone();
            if only.is_some_and(|key| key != owner) {
                return;
            }
            if owner == current {
                *segments = vec![last];
                return;
            }
            for import in imports {
                match &import.kind {
                    ImportKind::Qualified { path, alias, .. }
                        if commands::module_path_key(path) == owner =>
                    {
                        let mut alias_segment = segments[0].clone();
                        alias_segment.name = alias.clone();
                        *segments = vec![alias_segment, last];
                        return;
                    }
                    ImportKind::Selective { from, items }
                        if commands::module_path_key(from) == owner =>
                    {
                        if let Some(local) = items
                            .iter()
                            .find(|item| item.as_name() == Some(last.name.as_str()))
                            .and_then(|item| item.as_local_name())
                        {
                            last.name = local.to_owned();
                            *segments = vec![last];
                            return;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(alias) = missing(&owner) {
                let mut head = segments[0].clone();
                head.name = alias;
                *segments = vec![head, last];
            }
        }
    }
}

/// An entered module can refer to a prompt value only through a written
/// scratch alias. A parameter with that name still shadows the alias.
pub(super) fn read_imported(module: &Module, body: &str, session: &Session) -> String {
    let original = crate::pretty::pretty_module(module);
    expand(&original, body, true, |_, index, reference, _| {
        session.is_value(&reference.path)
            && matches!(
                index.origin(reference),
                Some(crate::scope_walk::CandidateOrigin::QualifiedImport(_))
            )
    })
    .text
}

/// Insert calls only at references to the generated declarations. Lexical
/// binders, comments, strings and unrelated qualified names stay intact.
pub(super) fn read_bindings(
    original: &str,
    body: &str,
    bindings: &BTreeMap<String, super::Value>,
    expression: bool,
) -> Expansion {
    if bindings.is_empty() {
        return Expansion::unchanged(body);
    }
    expand(
        original,
        body,
        expression,
        |module, index, reference, start| {
            if !bindings.contains_key(&reference.path) {
                return false;
            }
            let Some((_, target)) = index.scratch_dependency(reference) else {
                return false;
            };
            let Item::FnDef(f) = &module.items[target] else {
                return false;
            };
            (f.meta.span.start as usize) < start && f.name == reference.path
        },
    )
}

fn expand(
    original: &str,
    body: &str,
    expression: bool,
    is_read: impl Fn(&Module, &SourceBindingIndex<'_>, &crate::tokens::SourceReference, usize) -> bool,
) -> Expansion {
    let (prefix, suffix) = if expression {
        ("fn probe() {\nlet _ = ", "\n;\n()\n}\n")
    } else {
        ("", "")
    };
    let joined = format!("{original}\n{prefix}{body}{suffix}\n");
    let start = original.len() + 1 + prefix.len();
    let Ok(module) = parse(&joined) else {
        return Expansion::unchanged(body);
    };
    let index = SourceBindingIndex::new(&module);
    let Ok(uses) = source_dependencies(&joined, &module) else {
        return Expansion::unchanged(body);
    };
    let sites: BTreeSet<_> = uses
        .iter()
        .filter_map(|reference| {
            let end = reference.span.end as usize;
            if (reference.span.start as usize) < start || end > start + body.len() {
                return None;
            }
            is_read(&module, &index, reference, start).then_some(end - start)
        })
        .collect();
    let mut expanded = body.to_owned();
    for &end in sites.iter().rev() {
        expanded.insert_str(end, "()");
    }
    Expansion {
        text: expanded,
        calls: sites.into_iter().collect(),
    }
}
