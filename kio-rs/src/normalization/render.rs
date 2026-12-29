//! Rendering of residual values for diagnostics and REPL expression queries.

use std::collections::BTreeMap;
#[cfg(any(feature = "repl-core", test))]
use std::collections::BTreeSet;

use super::{
    DataConstructorIdentity, EvalAstExpr, EvalFunction, EvalFunctionOrigin, NewtypeCtorIdentity,
    StructuralRecurDataIdentity, Value, collect_value_param_names,
};
use super::{EvalPhase, module_import_path, module_path_string};
use crate::ast::{CallArg, Expr};
use crate::ast::{ImportKind, Module};
use crate::comptime::ComptimeBuiltin;

// =========================================================================
// Pretty-printing for diagnostics
// =========================================================================

/// Render a [`Value`] as a human-readable string for diagnostic
/// output. Pure ground values (`Unit`, `Bool`, literal atoms, string
/// atoms) print as their source form; `Stuck` applications render as
/// `callee(arg, …)`; closures print as source-shaped Kio' expressions.
pub fn value_to_string(v: &Value) -> String {
    value_to_string_in_module(v, None)
}

pub(crate) fn value_to_string_in_module(v: &Value, module: Option<&Module<EvalPhase>>) -> String {
    ValueRenderer {
        diagnostic_module: module,
        reference_heads: None,
        closure_origin: None,
        remaining_capture_depth: None,
        parameters: None,
        detailed_closures: false,
    }
    .render(v)
}

#[cfg(all(feature = "surface", feature = "cli"))]
mod equiv {
    use super::*;
    use crate::normalization::{EvalExpr, core_product_value_parts};

    pub(crate) fn render_equiv_groups<'a>(
        module: &Module<EvalPhase>,
        env: &crate::normalization::Env,
        representatives: impl Iterator<Item = &'a Value> + Clone,
    ) -> Vec<String> {
        let parameters = env
            .flattened_bindings()
            .into_iter()
            .filter_map(|(name, value)| {
                if let Value::Atom(atom) = value {
                    Some((atom, name))
                } else {
                    None
                }
            })
            .collect();
        let render = |value: &Value, detailed_closures| {
            let renderer = ValueRenderer {
                detailed_closures,
                diagnostic_module: Some(module),
                reference_heads: None,
                closure_origin: None,
                remaining_capture_depth: None,
                parameters: Some(&parameters),
            };
            if let Some((expression, reason)) = renderer.boolean_test(value) {
                format!("{expression}  [{reason}]")
            } else {
                ValueRenderer {
                    parameters: None,
                    ..renderer
                }
                .render(value)
            }
        };
        // When distinct groups look identical, show the types in calls and
        // distinguish captured parameters from names in the closure body.
        let texts: Vec<_> = representatives.clone().map(|v| render(v, false)).collect();
        let mut seen = std::collections::BTreeSet::new();
        if texts.iter().any(|s| !seen.insert(s)) {
            return representatives.map(|v| render(v, true)).collect();
        }
        texts
    }

    impl ValueRenderer<'_> {
        // Describe the operation, without assuming any particular macro or
        // operator binding in the module where the claim was written.
        fn boolean_test(&self, value: &Value) -> Option<(String, String)> {
            let Value::Stuck(head, args) = value else {
                return None;
            };
            let Value::Atom(name) = head.as_ref() else {
                return None;
            };
            match (name.as_str(), args.as_slice()) {
                ("__if_then_else__", [condition, yes, no]) => {
                    let (test, reason) = self.boolean_test(condition).unwrap_or_else(|| {
                        let test = self.render(condition);
                        let reason = format!("unknown truth value of `{test}`");
                        (test, reason)
                    });
                    let yes = self.thunk_body(yes);
                    let no = self.thunk_body(no);
                    Some((format!("if {test} then {yes} else {no}"), reason))
                }
                ("__or__" | "__and__", [left, right]) => {
                    let op = if name == "__or__" { "OR" } else { "AND" };
                    let (left, reason) = self.boolean_test(left).unwrap_or_else(|| {
                        let left = self.render(left);
                        let reason =
                            format!("{op} tests `{left}` first, but its truth value is unknown");
                        (left, reason)
                    });
                    let right = self.thunk_body(right);
                    Some((format!("({left} {op} {right})"), reason))
                }
                _ => None,
            }
        }

        // A lowered block may forward to a thunk held in a captured tuple.
        // Follow only references to existing values. Running a thunk just
        // to print it could observe a fault in an unselected branch.
        fn thunk_body(&self, mut value: &Value) -> String {
            while let Value::EvalClosure { function, captured } = value {
                if function.slot_arity() != 0 || function.value_groups.len() != 1 {
                    break;
                }
                match function.body.as_ref() {
                    EvalExpr::Call { callee, args }
                        if args.is_empty()
                            || matches!(args.as_slice(), [v] if matches!(v.as_ref(), EvalExpr::Unit)) =>
                    {
                        if let Some(next) = captured_value(callee, captured) {
                            value = next;
                            continue;
                        }
                    }
                    body => {
                        if let Some(result) = captured_value(body, captured) {
                            return self.for_captures().render(result);
                        }
                    }
                }
                if function.param_count() == 0 && captured.is_empty() {
                    return render_eval_expr(&function.diagnostic_body, self.detailed_closures);
                }
                break;
            }
            if let Value::Atom(name) = value
                && let Some(parameter) = self.parameters.and_then(|p| p.get(name))
            {
                return format!("call parameter `{parameter}`");
            }
            format!("{}(())", self.for_captures().render(value))
        }
    }

    fn captured_value<'a>(mut expr: &EvalExpr, captures: &'a [Value]) -> Option<&'a Value> {
        let mut projections = Vec::new();
        while let EvalExpr::CoreProj { name, pair } = expr {
            projections.push(*name);
            expr = pair;
        }
        let EvalExpr::Local(slot) = expr else {
            return None;
        };
        let mut value = captures.get(*slot)?;
        for projection in projections.into_iter().rev() {
            let (left, right) = core_product_value_parts(value)?;
            value = match projection {
                "__fst__" => left,
                "__snd__" => right,
                _ => return None,
            };
        }
        Some(value)
    }
}

#[cfg(all(feature = "surface", feature = "cli"))]
pub(crate) use equiv::render_equiv_groups;

fn selective_name<'a, P: crate::ast::Phase>(
    module: &'a Module<P>,
    owner: &str,
    name: &str,
    allowed: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    module.imports.iter().find_map(|import| {
        let ImportKind::Selective { items, from } = &import.kind else {
            return None;
        };
        if module_import_path(from) != owner {
            return None;
        }
        items
            .iter()
            .filter(|item| item.as_name() == Some(name))
            .filter_map(crate::ast::ImportItem::as_local_name)
            .find(|name| allowed(name))
    })
}

/// Render a residual value in the scope of `module` for the REPL.
///
/// Evaluator values preserve the declaration identity of opaque host
/// functions, newtype constructors and projectors. A residual can originate in an inlined
/// function from another module, where its source-local import alias has no
/// meaning in the REPL's current module. Re-spell those exact identities
/// through the current scope and introduce ordinary qualified imports only
/// when the scope has no spelling for their owner module.
#[cfg(any(feature = "repl-core", test))]
pub(crate) fn value_to_repl_string_with_origins<P>(
    v: &Value,
    module: &Module<P>,
    origin: &ClosureOrigin<'_>,
) -> String
where
    P: crate::pass::resolve::ResolvePhase,
{
    let mut scan = ReplReferenceScan::default();
    scan_repl_value(v, &[], &mut scan);

    let current_module = module_path_string(module);
    let mut requalifier = crate::pass::typecheck_core::PrimeTypeRequalifier::new(module);
    let mut reference_heads = BTreeMap::new();
    for (owner, name) in &scan.references {
        let forbidden = scan.forbidden_for_owner(owner);
        let local = if owner == &current_module {
            (!forbidden.contains(name)).then_some(name.as_str())
        } else {
            selective_name(module, owner, name, |local| !forbidden.contains(local))
        };
        let head = if let Some(local) = local {
            local.to_owned()
        } else {
            format!(
                "{}.{}",
                requalifier.ensure_module_import_avoiding(owner, &forbidden),
                name
            )
        };
        reference_heads.insert((owner.clone(), name.clone()), head);
    }

    let expression = ValueRenderer {
        diagnostic_module: None,
        reference_heads: Some(&reference_heads),
        closure_origin: Some(origin),
        parameters: None,
        detailed_closures: false,
        remaining_capture_depth: None,
    }
    .render(v);
    let imports = requalifier.take_imports();
    if imports.is_empty() {
        expression
    } else {
        let prelude = imports
            .iter()
            .map(crate::pretty::pretty_import)
            .collect::<Vec<_>>()
            .join("\n");
        format!("{prelude}\n\n{expression}")
    }
}

#[cfg(any(feature = "repl-core", test))]
#[derive(Default)]
struct ReplReferenceScan {
    references: BTreeSet<(String, String)>,
    forbidden_by_owner: BTreeMap<String, BTreeSet<String>>,
    atom_heads: BTreeSet<String>,
}

#[cfg(any(feature = "repl-core", test))]
impl ReplReferenceScan {
    fn record(&mut self, owner: &str, name: &str, bound: &[String]) {
        self.references.insert((owner.to_owned(), name.to_owned()));
        self.forbidden_by_owner
            .entry(owner.to_owned())
            .or_default()
            .extend(bound.iter().cloned());
    }

    fn record_newtype(&mut self, identity: &NewtypeCtorIdentity, bound: &[String]) {
        self.record(&identity.module_path, &identity.type_name, bound);
    }

    fn record_atom(&mut self, name: &str, bound: &[String]) {
        // In checked terms a residual host path has its declaration's
        // module and leaf. A local atom occupies its own spelling.
        if let Some((owner, leaf)) = name.split_once('.') {
            self.record(owner, leaf, bound);
        } else {
            self.atom_heads.insert(name.to_owned());
        }
    }

    fn forbidden_for_owner(&self, owner: &str) -> BTreeSet<String> {
        let mut forbidden = self.atom_heads.clone();
        if let Some(scoped) = self.forbidden_by_owner.get(owner) {
            forbidden.extend(scoped.iter().cloned());
        }
        forbidden
    }
}

#[cfg(any(feature = "repl-core", test))]
fn scan_repl_value(v: &Value, enclosing_bound: &[String], scan: &mut ReplReferenceScan) {
    match v {
        Value::NewtypeMember(member) => {
            scan.record_newtype(&member.constructor, enclosing_bound);
        }
        Value::Data(data) => {
            if data.structural_recur_identity().is_some() {
                return;
            }
            if let Some(identity) = data.newtype_constructor() {
                scan.record_newtype(identity, enclosing_bound);
            }
            for arg in data.args() {
                scan_repl_value(arg, enclosing_bound, scan);
            }
        }
        Value::CaseSplit {
            scrutinee,
            left_payload,
            left,
            right_payload,
            right,
        } => {
            scan_repl_value(scrutinee, enclosing_bound, scan);
            let mut left_bound = enclosing_bound.to_vec();
            left_bound.push(left_payload.clone());
            scan_repl_value(left, &left_bound, scan);
            let mut right_bound = enclosing_bound.to_vec();
            right_bound.push(right_payload.clone());
            scan_repl_value(right, &right_bound, scan);
        }
        Value::Seq { value, body } => {
            scan_repl_value(value, enclosing_bound, scan);
            scan_repl_value(body, enclosing_bound, scan);
        }
        Value::StuckType(callee, _) => scan_repl_value(callee, enclosing_bound, scan),
        Value::Stuck(callee, args) => {
            scan_repl_value(callee, enclosing_bound, scan);
            for arg in args.iter() {
                scan_repl_value(arg, enclosing_bound, scan);
            }
        }
        Value::Atom(name) => scan.record_atom(name, enclosing_bound),
        #[cfg(feature = "surface")]
        Value::Projected(_) => {}
        Value::Unit
        | Value::Bool(_)
        | Value::IntAtom(_, _)
        | Value::FloatAtom(_, _)
        | Value::StrAtom(_)
        | Value::ReflType(_)
        | Value::CheckedTerm(_)
        | Value::ReflTypeArity(_)
        | Value::ReflTypeVar(_)
        | Value::ReflTypeName { .. }
        | Value::DiagnosticText(_)
        | Value::Primitive(_)
        | Value::EvalClosure { .. }
        | Value::StructuralRecur { .. } => {}
    }
}

#[cfg(test)]
pub(crate) fn value_to_repl_string<P: crate::pass::resolve::ResolvePhase>(
    v: &Value,
    module: &Module<P>,
) -> String {
    value_to_repl_string_with_origins(v, module, &|_, _, _| None)
}

// Map checked declaration identities to the source visible to the reader.
// No transformation ever touches a rendered string, literal or opaque atom.
type ClosureOrigin<'a> =
    dyn Fn(&str, Option<&str>, Option<crate::span::Span>) -> Option<String> + 'a;

#[derive(Clone, Copy)]
struct ValueRenderer<'a> {
    diagnostic_module: Option<&'a Module<EvalPhase>>,
    reference_heads: Option<&'a BTreeMap<(String, String), String>>,
    closure_origin: Option<&'a ClosureOrigin<'a>>,
    remaining_capture_depth: Option<usize>,
    parameters: Option<&'a BTreeMap<String, String>>,
    detailed_closures: bool,
}

impl ValueRenderer<'_> {
    fn render(&self, v: &Value) -> String {
        match self.remaining_capture_depth {
            None => self.render_inner(v),
            Some(0) => "<captured value omitted: depth limit>".to_owned(),
            Some(remaining) => Self {
                remaining_capture_depth: Some(remaining - 1),
                ..*self
            }
            .render_inner(v),
        }
    }

    fn for_captures(&self) -> Self {
        Self {
            remaining_capture_depth: self.remaining_capture_depth.or(Some(8)),
            ..*self
        }
    }

    fn atom_name(&self, name: &str) -> String {
        if let Some(parameter) = self.parameters.and_then(|p| p.get(name)) {
            if self.detailed_closures && self.remaining_capture_depth.is_some() {
                return format!("parameter `{parameter}`");
            }
            return parameter.clone();
        }
        let Some((owner, leaf)) = name.split_once('.') else {
            return name.to_owned();
        };
        self.reference_head(owner, leaf)
            .or_else(|| {
                let module = self.diagnostic_module?;
                let available = |local: &str| {
                    !self
                        .parameters
                        .is_some_and(|p| p.values().any(|s| s == local))
                };
                if owner == module_path_string(module) {
                    available(leaf).then_some(leaf)
                } else {
                    selective_name(module, owner, leaf, available)
                }
            })
            .unwrap_or(name)
            .to_owned()
    }

    fn render_inner(&self, v: &Value) -> String {
        match v {
            Value::Unit => "()".to_string(),
            Value::Bool(true) => ".t".to_string(),
            Value::Bool(false) => ".f".to_string(),
            Value::IntAtom(d, ann) | Value::FloatAtom(d, ann) => match ann {
                Some(t) => format!("{d}[{}]", t.rsplit('.').next().unwrap_or(t)),
                None => d.clone(),
            },
            Value::StrAtom(s) => format!("{s:?}"),
            Value::DiagnosticText(s) => format!("{s:?}"),
            Value::ReflType(t) => format!(
                "<type {}>",
                crate::pass::typecheck_core::display_type(t.as_type())
            ),
            Value::CheckedTerm(_) => "<checked_term>".to_string(),
            #[cfg(feature = "surface")]
            Value::Projected(projected) => if projected.is_type() {
                "<projected-type>"
            } else {
                "<projected-checked-term>"
            }
            .to_string(),
            Value::ReflTypeArity(n) => format!("<arity {n}>"),
            Value::ReflTypeVar(variable) => {
                format!("<type-var {}/{}>", variable.name, variable.arity)
            }
            Value::ReflTypeName {
                segments,
                param_arities,
            } => format!("<type-name {} {:?}>", segments.join("."), param_arities),
            Value::StructuralRecur { .. } => "<comptime-recur>".to_string(),
            Value::Primitive(builtin) => builtin.public_name().to_string(),
            Value::NewtypeMember(member) => self.newtype_head(&member.constructor).map_or_else(
                || member.display.clone(),
                |head| format!("{head}.{}", member.member_name),
            ),
            Value::Atom(name) => self.atom_name(name),
            Value::Data(data) => {
                if let Some(identity) = data.structural_recur_identity() {
                    return match identity {
                        StructuralRecurDataIdentity::Primitive { .. } => {
                            ComptimeBuiltin::StructuralRecur.public_name().to_owned()
                        }
                        StructuralRecurDataIdentity::InitialRejected => {
                            "<structural-recur-initial-rejected>".to_owned()
                        }
                    };
                }
                let ctor = match &data.identity {
                    DataConstructorIdentity::Newtype(_)
                    | DataConstructorIdentity::ExistentialNewtype { .. } => {
                        let identity = data.newtype_constructor().expect("newtype constructor");
                        self.newtype_head(identity).map_or_else(
                            || data.ctor().to_owned(),
                            |head| format!("{head}.{}", identity.constructor_name),
                        )
                    }
                    DataConstructorIdentity::Core(_) => data.ctor().to_owned(),
                    DataConstructorIdentity::LiteralConstructor(_) => {
                        "<compile-time-literal>".to_owned()
                    }
                    DataConstructorIdentity::StructuralRecur(_) => {
                        unreachable!("structural-recursion evaluator data renders opaquely")
                    }
                    #[cfg(feature = "surface")]
                    DataConstructorIdentity::MarkedComptimeProof(_) => {
                        "<marked-comptime-proof>".to_owned()
                    }
                    #[cfg(feature = "surface")]
                    DataConstructorIdentity::FillContext(_) => "<fill-context>".to_owned(),
                    DataConstructorIdentity::IncompleteObservation(builtin) => {
                        format!("<unresolved-type-observation:{}>", builtin.public_name())
                    }
                };
                let arg_strs: Vec<String> =
                    data.args().iter().map(|arg| self.render(arg)).collect();
                let constructor = format!("{ctor}({})", arg_strs.join(", "));
                let witnesses: Vec<_> = data
                    .existential_witnesses()
                    .iter()
                    .map(|ty| crate::pass::typecheck_core::display_reflected_type(ty.as_type()))
                    .collect();
                if witnesses.is_empty() {
                    constructor
                } else {
                    format!(
                        "{constructor} [existential witnesses: {}]",
                        witnesses.join(", ")
                    )
                }
            }
            Value::CaseSplit {
                scrutinee,
                left_payload,
                left,
                right_payload,
                right,
            } => format!(
                "case {} {{ left({left_payload}) -> {}, right({right_payload}) -> {} }}",
                self.render(scrutinee),
                self.render(left),
                self.render(right),
            ),
            Value::Seq { value, body } => {
                format!("{}; {}", self.render(value), self.render(body))
            }
            Value::StuckType(callee, argument) => format!(
                "{}[{}]",
                self.render(callee),
                crate::pass::typecheck_core::display_reflected_type(argument.as_type())
            ),
            Value::Stuck(c, args) => {
                let arg_strs: Vec<String> = args.iter().map(|arg| self.render(arg)).collect();
                format!("{}({})", self.render(c), arg_strs.join(", "))
            }
            Value::EvalClosure { function, captured } => {
                if let Some(origin) = self.closure_origin {
                    return render_closure_origin(function, origin);
                }
                let source = render_closure_source(function, self.detailed_closures);
                if captured.is_empty() {
                    return source;
                }
                // Captures are already evaluated values. Limit every Value
                // descent within their display without forcing a closure or
                // changing ordinary residual rendering outside captures.
                let captures = self.for_captures();
                let values = captured
                    .iter()
                    .map(|value| captures.render(value))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{source} [captured values: {values}]")
            }
        }
    }

    fn newtype_head(&self, identity: &NewtypeCtorIdentity) -> Option<&str> {
        self.reference_head(&identity.module_path, &identity.type_name)
    }

    fn reference_head(&self, owner: &str, name: &str) -> Option<&str> {
        self.reference_heads?
            .get(&(owner.to_owned(), name.to_owned()))
            .map(String::as_str)
    }
}

fn render_closure_stages(function: &EvalFunction) -> String {
    function
        .value_groups
        .iter()
        .map(|group| {
            let names = function.params[group.param_start..group.param_start + group.param_count]
                .iter()
                .map(|param| param.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            match group.type_arity {
                Some(arity) => format!("[{}{names}]", "*".repeat(arity)),
                None => format!("({names})"),
            }
        })
        .collect()
}

fn render_closure_source(function: &EvalFunction, show_types: bool) -> String {
    format!(
        ".{} {{ {} }}",
        render_closure_stages(function),
        render_eval_expr(&function.diagnostic_body, show_types)
    )
}

fn render_call(mut head: String, args: &[CallArg<EvalPhase>], show_types: bool) -> String {
    // Only elide a leading run of type arguments. A later type argument
    // separates calls and must never turn f(x)[T](y) into f(x, y).
    let start = if show_types {
        0
    } else {
        args.iter()
            .position(|a| matches!(a, CallArg::Value(_)))
            .unwrap_or(0)
    };
    let mut in_group = false;
    for arg in &args[start..] {
        match arg {
            CallArg::Type(ty) => {
                if in_group {
                    head.push(')');
                    in_group = false;
                }
                head.push('[');
                head.push_str(&crate::pass::typecheck_core::display_type(ty));
                head.push(']');
            }
            CallArg::Value(value) => {
                head.push_str(if in_group { ", " } else { "(" });
                head.push_str(&render_eval_expr(value, show_types));
                in_group = true;
            }
        }
    }
    if in_group {
        head.push(')');
    } else if args.is_empty() {
        head.push_str("()");
    }
    head
}

fn render_eval_expr(expr: &EvalAstExpr, show_types: bool) -> String {
    let render = |child| render_eval_expr(child, show_types);
    match expr {
        crate::ast::Expr::BlockCall { ext, .. } => match *ext {},
        Expr::Unit { .. } => "()".to_string(),
        Expr::BoolLit { value: true, .. } => ".t".to_string(),
        Expr::BoolLit { value: false, .. } => ".f".to_string(),
        Expr::IntLit { digits, .. } | Expr::FloatLit { digits, .. } => digits.clone(),
        Expr::StrLit { value, .. } => format!("{value:?}"),
        Expr::Path { segments, .. } => segments.join("."),
        Expr::Call { callee, args, .. } => render_call(render(callee), args, show_types),
        Expr::Let {
            name, value, body, ..
        } => format!("let {name} = {}; {}", render(value), render(body)),
        Expr::Seq { value, body, .. } => {
            format!("{}; {}", render(value), render(body))
        }
        Expr::FnExpr { sig, body, .. } => {
            let params = collect_value_param_names(&sig.params).join(", ");
            format!(".({params}) {{ {} }}", render(body))
        }
        Expr::RecOrder { ext, .. }
        | Expr::RecQuote { ext, .. }
        | Expr::UserMacro { ext, .. }
        | Expr::ComptimeLiteral { ext, .. }
        | Expr::Tuple { ext, .. }
        | Expr::FnPlaceholder { ext, .. }
        | Expr::OpChain { ext, .. }
        | Expr::RecCall { ext, .. }
        | Expr::Ufcs { ext, .. }
        | Expr::EnrichedTuple { ext, .. }
        | Expr::EnrichedProject { ext, .. }
        | Expr::EnrichedInject { ext, .. }
        | Expr::EnrichedMatch { ext, .. }
        | Expr::EnrichedConditional { ext, .. }
        | Expr::EnrichedFieldGet { ext, .. }
        | Expr::LowHostCall { ext, .. }
        | Expr::LowModuleCall { ext, .. }
        | Expr::LowQualifiedModuleCall { ext, .. }
        | Expr::LowQualifiedNewtypeMember { ext, .. }
        | Expr::LowNewtypeCtor { ext, .. }
        | Expr::LowNewtypeProj { ext, .. }
        | Expr::LowClosureCall { ext, .. }
        | Expr::LowIndirectCall { ext, .. }
        | Expr::LowTypeApplication { ext, .. }
        | Expr::LowAbsurdCall { ext, .. }
        | Expr::LowCpsProjectorApply { ext, .. }
        | Expr::LowBoundRef { ext, .. }
        | Expr::LowHostFnValueRef { ext, .. }
        | Expr::LowModuleFnValueRef { ext, .. } => match *ext {},
    }
}

fn render_closure_origin(function: &EvalFunction, project: &ClosureOrigin<'_>) -> String {
    let (item, span) = match &function.source_origin {
        EvalFunctionOrigin::Named { item } => (Some(item.as_ref()), None),
        EvalFunctionOrigin::Anonymous { enclosing, span } => (enclosing.as_deref(), Some(*span)),
    };
    let params = render_closure_stages(function);
    if let Some(identity) = project(&function.owner_module_path, item, span) {
        return format!("<closure {identity}{params}>");
    }
    let owner = if function.owner_module_path.is_empty() {
        String::new()
    } else {
        format!("{}.", function.owner_module_path)
    };
    let identity = match &function.source_origin {
        EvalFunctionOrigin::Named { item } => format!("{owner}{item}"),
        EvalFunctionOrigin::Anonymous { enclosing, span } => {
            let enclosing = enclosing
                .as_deref()
                .map_or_else(String::new, |name| format!("{name}::"));
            format!("{owner}{enclosing}<fn@{}-{}>", span.start, span.end)
        }
    };
    format!("<closure {identity}{params}>")
}
