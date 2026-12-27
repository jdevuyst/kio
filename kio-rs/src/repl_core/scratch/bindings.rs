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
pub(in crate::repl_core) struct Binding {
    pub names: Vec<(String, usize)>,
    pub statement: String,
    pub terminator: &'static str,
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
        let alias = text[..dot]
            .rsplit(|ch| separator(ch) && ch != '.' && ch != '/')
            .next()?;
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
        self.0.insert(key, super::prompt_label(key));
        self
    }

    pub(super) fn project_type_names(&self, text: &mut String) {
        if self.0.is_empty() {
            return;
        }
        let replacements: Vec<_> = type_heads(text)
            .filter_map(|(start, alias)| {
                Some((
                    start..start + alias.len(),
                    *self.0.get(alias).or_else(|| {
                        alias
                            .contains('.')
                            .then(|| self.0.get(alias.replace('.', "/").as_str()))
                            .flatten()
                    })?,
                ))
            })
            .collect();
        for (range, owner) in replacements.into_iter().rev() {
            text.replace_range(range, owner);
        }
    }
}

pub(super) struct BindingTypes {
    pub modifier: &'static str,
    pub ty: Type<Lowered>,
    shown: Type<Lowered>,
}

impl BindingTypes {
    /// The probe returns a right-associated tuple in binding order. Stop at
    /// its last name even when that value is itself a product.
    pub fn components(&self, count: usize) -> Vec<(String, String)> {
        let mut ty = &self.ty;
        let mut shown = &self.shown;
        let mut components = Vec::with_capacity(count);
        for _ in 1..count {
            let (
                Type::Product { left, right, .. },
                Type::Product {
                    left: label,
                    right: tail,
                    ..
                },
            ) = (ty, shown)
            else {
                unreachable!(
                    "the checked binding probe returned a shorter tuple than it constructed"
                )
            };
            components.push((display_type(left), display_type(label)));
            ty = right;
            shown = tail;
        }
        components.push((display_type(ty), display_type(shown)));
        components
    }
}

struct StatementProbe {
    terminator: &'static str,
    syntax: Option<crate::pass::parser::ToolingSyntax>,
    error: Option<crate::error::Error>,
}

impl Binding {
    pub(super) fn result(&self) -> String {
        if self.names.len() == 1 {
            self.names[0].0.clone()
        } else {
            let names = self
                .names
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>();
            format!("({})", names.join(", "))
        }
    }

    pub(super) fn projection(&self, initializer: &str, index: usize) -> String {
        let id = &self.names[index].0;
        let mut pattern = vec!["_"; self.names.len()];
        pattern[index] = id;
        format!("let .({}) = {initializer}(); {id}", pattern.join(", "))
    }

    const PREFIX: &'static str = ".() {\n";

    fn probe(input: &str, current: Option<&Module>) -> Option<StatementProbe> {
        use crate::pass::lexer::{TokenKind, lex};
        use crate::pass::parser::{expression_parse_context, probe_tooling};

        // Only the synthetic block needs a terminator. Put it on a separate
        // line so a trailing comment cannot swallow it. Keep the prompt text
        // and every source offset unchanged for queries and diagnostics.
        let tokens = lex(input).ok()?;
        let terminator = match tokens.last()?.kind {
            TokenKind::Semicolon => "",
            _ => "\n;",
        };
        let prefix = Self::PREFIX;
        let wrapped = format!("{prefix}{input}{terminator}\n()\n}}\n");
        let context = current.map(expression_parse_context).transpose().ok()?;
        let probe = probe_tooling(&wrapped, None, None, context.as_ref());
        if probe.lexical_error.is_some() {
            return None;
        }
        // Only a statement recognized at the first token can supply a
        // binding diagnostic. The block itself may have consumed a stray
        // brace or diagnosed the closing delimiter we added.
        let error = probe.parse_error.and_then(|e| {
            let first = tokens.first()?;
            if !matches!(&first.kind, TokenKind::Ident(name) if name == "let")
                || !probe.facts.keywords.iter().any(|fact| {
                    fact.span.start as usize == prefix.len() + first.span.start as usize
                        && fact.role == crate::pass::parser::KeywordRole::Declaration
                })
            {
                return None;
            }
            let mut depth = 0usize;
            for token in &tokens {
                match token.kind {
                    TokenKind::LBrace => depth += 1,
                    TokenKind::RBrace => depth = depth.checked_sub(1)?,
                    _ => {}
                }
            }
            let end = (prefix.len() + input.len()) as u32;
            Some(if e.diag().0.start >= end {
                crate::error::Error::parse(
                    crate::span::Span::new(end, end),
                    "the let binding is incomplete",
                )
            } else {
                e
            })
        });
        Some(StatementProbe {
            terminator,
            syntax: probe.syntax,
            error,
        })
    }

    pub(super) fn diagnostic(
        input: &str,
        current: Option<&Module>,
        expression: &expr_query::PromptSyntaxError,
    ) -> Option<crate::repl_core::expr_query::PromptSyntaxError> {
        let probe = Self::probe(input, current)?;
        expression.later_diagnostic(Self::PREFIX.len(), &probe.error?)
    }

    /// A complete statement must occupy exactly one let node. A call such
    /// as let(()) is still an expression, as it is in a source file.
    pub(in crate::repl_core) fn parse(input: &str, current: Option<&Module>) -> Option<Self> {
        let probe = Self::probe(input, current)?;
        let crate::pass::parser::ToolingSyntax::Expression(Expr::FnExpr { body, .. }) =
            probe.syntax?
        else {
            return None;
        };
        let prefix = Self::PREFIX;
        let terminator = probe.terminator;
        let Expr::Let {
            name,
            name_span,
            body,
            pattern,
            ..
        } = body.as_ref()
        else {
            return None;
        };
        let names = crate::scope_walk::let_names(name, *name_span, pattern.as_ref());
        if names.is_empty()
            || !matches!(body.as_ref(), Expr::Unit { .. })
            || (body.span().start as usize) < prefix.len() + input.len()
        {
            return None;
        }
        Some(Self {
            names: names
                .into_iter()
                .map(|(name, span)| (name, span.start as usize - prefix.len()))
                .collect(),
            statement: input.to_owned(),
            terminator,
        })
    }

    fn wrapper(&self) -> String {
        format!("fn {}() {{\n", self.names[0].0)
    }

    pub(super) fn statement_start(&self) -> usize {
        self.wrapper().len()
    }

    /// Ordering needs one declaration per name and just one copy of the
    /// initializer. All these declarations map to the same dependency node.
    pub(super) fn declaration(&self) -> String {
        let mut text = format!(
            "{}{}{}\n()\n}}",
            self.wrapper(),
            self.statement,
            self.terminator
        );
        for (id, _) in &self.names[1..] {
            text.push_str(&format!("\nfn {id}() {{ () }}"));
        }
        text
    }

    pub(super) fn check(
        &self,
        scope: &mut Session,
        probe: &str,
        annotations: &mut AnnotationImports,
        inputs: &super::Inputs,
    ) -> Result<BindingTypes, String> {
        let render = |mut error: expr_query::ReplExprQueryError| {
            if let expr_query::ReplExprQueryError::Checked { message, .. }
            | expr_query::ReplExprQueryError::Query(expr_query::ExprQueryError::TypeError(
                message,
            )) = &mut error
            {
                annotations
                    .diagnostic_owners(message)
                    .project_type_names(message);
            }
            commands::render_expr_error(&error, crate::repl_core::highlight::Palette::plain())
        };
        let result = expr_query::query_with_inputs(scope, probe, Some(inputs)).map_err(render)?;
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
        Ok(BindingTypes {
            modifier,
            ty,
            shown,
        })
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

pub(in crate::repl_core) fn project_message(
    key: Option<&str>,
    diagnostic: &crate::error::Diagnostic,
    message: &mut String,
) {
    if let Some(key) = key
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

impl Session {
    pub(in crate::repl_core) fn show_scratch_owner(
        &self,
        diagnostic: &crate::error::Diagnostic,
        message: &mut String,
    ) {
        project_message(self.scratch_key(), diagnostic, message);
    }

    /// Preserve the usual canonical paths for saved modules. Only the
    /// scratch key is private to this snapshot and has to be projected.
    pub(in crate::repl_core) fn displayed_type(&self, ty: &Type<Lowered>) -> String {
        let mut shown = ty.clone();
        for scope in std::iter::once(self).chain(self.helpers()) {
            let Some(key) = scope.scratch_key() else {
                continue;
            };
            let current = scope.current().expect("a checked prompt");
            let entry = scope.module(current).expect("checked input");
            project_type(&mut shown, current, &entry.module.imports, key);
        }
        display_type(&shown)
    }
}

pub(in crate::repl_core) fn project_type(
    shown: &mut Type<Lowered>,
    current: &str,
    imports: &[Import],
    key: &str,
) {
    protect_type_binders(shown, |path| {
        respell_type(path, current, imports, Some(key), &mut |_| None)
    });
    respell_type(shown, current, imports, Some(key), &mut |_| None);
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

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(in crate::repl_core) struct BindingReads {
    pub(super) source: String,
    pub(in crate::repl_core) names: BTreeMap<String, ()>,
}

impl BindingReads {
    pub(in crate::repl_core) fn expand(&self, input: &str) -> Expansion {
        read_bindings(&self.source, input, &self.names, true)
    }
}

/// Insert calls only at references to the generated declarations. Lexical
/// binders, comments, strings and unrelated qualified names stay intact.
pub(super) fn read_bindings(
    original: &str,
    body: &str,
    bindings: &BTreeMap<String, impl Sized>,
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
            if reference.path.contains('.') {
                return matches!(
                    index.origin(reference),
                    Some(crate::scope_walk::CandidateOrigin::QualifiedImport(_))
                );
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
    let Ok(uses) = source_dependencies(&joined, &module) else {
        return Expansion::unchanged(body);
    };
    let index = SourceBindingIndex::new(&module, &uses.members);
    let sites: BTreeSet<_> = uses
        .references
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
