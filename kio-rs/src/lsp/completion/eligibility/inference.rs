//! Match a selected public scheme once against the replacement-independent
//! parts of a value application. The ordinary typechecker owns unification.

use super::{CompletionTypes, TypeEvidence};
use crate::ast::{CallArg, Expr, Kind, Lowered, Meta, Type, UfcsFlavor, convert_type};
use crate::pass::typecheck_core::{
    AliasCtx, collect_free_type_vars, subst_type, unify_pattern_with_holes_state,
};
use crate::span::Span;
use std::collections::{HashMap, HashSet};

// Cannot collide with a source identifier. The checker ignores a target hole
// even when the corresponding pattern itself is a scheme variable.
const TARGET_HOLE: &str = "#completion-hole";

#[derive(Clone, Copy)]
enum Layer {
    Domain,
    Result,
}

struct PublicLayer {
    domain: Type,
    result: Type,
    binders: Option<HashSet<String>>,
}

impl CompletionTypes<'_, '_> {
    pub(in super::super) fn constrained_domain(
        &self,
        callee: &Expr,
        packet: &TypeEvidence,
        result: &TypeEvidence,
    ) -> TypeEvidence {
        self.domain_at(callee, packet, result, 0)
    }

    pub(in super::super) fn constrained_domain_after_insert(
        &self,
        callee: &Expr,
        packet: &TypeEvidence,
        result: &TypeEvidence,
    ) -> TypeEvidence {
        self.domain_at(callee, packet, result, 1)
    }

    fn domain_at(
        &self,
        callee: &Expr,
        packet: &TypeEvidence,
        result: &TypeEvidence,
        inserted_bytes: u32,
    ) -> TypeEvidence {
        self.application(
            callee,
            || packet.clone(),
            result,
            Layer::Domain,
            inserted_bytes,
        )
        .map_or(TypeEvidence::Unknown, |ty| self.project(&ty))
    }

    pub(super) fn call_result(
        &self,
        callee: &Expr,
        args: &[CallArg],
        receiver: Option<(&Expr, UfcsFlavor)>,
        inserted_bytes: u32,
    ) -> Option<Type> {
        self.application(
            callee,
            || {
                let mut values: Vec<_> = args
                    .iter()
                    .map(|arg| match arg {
                        CallArg::Value(value) => self.expression_at(value, inserted_bytes),
                        CallArg::Type(_) => TypeEvidence::Unknown,
                    })
                    .collect();
                if let Some((value, flavor)) = receiver {
                    flavor.insert_receiver(&mut values, self.expression_at(value, inserted_bytes));
                }
                TypeEvidence::packet(values.into_iter())
            },
            &TypeEvidence::Unknown,
            Layer::Result,
            inserted_bytes,
        )
    }

    fn application(
        &self,
        callee: &Expr,
        packet: impl FnOnce() -> TypeEvidence,
        expected: &TypeEvidence,
        layer: Layer,
        inserted_bytes: u32,
    ) -> Option<Type> {
        self.application_of_scheme(
            self.expression_type(callee, inserted_bytes)?,
            packet,
            expected,
            layer,
            callee.span(),
        )
    }

    pub(in super::super) fn operator_layer(
        &self,
        scheme: Option<&Type>,
        packet: TypeEvidence,
        goal: &TypeEvidence,
        span: Span,
        domain: bool,
    ) -> TypeEvidence {
        scheme
            .and_then(|s| {
                self.application_of_scheme(
                    s.clone(),
                    || packet,
                    goal,
                    if domain { Layer::Domain } else { Layer::Result },
                    span,
                )
            })
            .map_or(TypeEvidence::Unknown, |ty| self.project(&ty))
    }

    fn application_of_scheme(
        &self,
        scheme: Type,
        packet: impl FnOnce() -> TypeEvidence,
        expected: &TypeEvidence,
        layer: Layer,
        span: Span,
    ) -> Option<Type> {
        let layer_type = self.public_layer(scheme)?;
        let selected = match layer {
            Layer::Domain => &layer_type.domain,
            Layer::Result => &layer_type.result,
        };
        if let Some(binders) = &layer_type.binders
            && !binders.is_empty()
            && let Some(specialized) = self.specialize(
                binders,
                [
                    (&layer_type.domain, &packet()),
                    (&layer_type.result, expected),
                ],
                selected,
                span,
            )
        {
            return Some(specialized);
        }
        Some(match layer {
            Layer::Domain => layer_type.domain,
            Layer::Result => layer_type.result,
        })
    }

    fn public_layer(&self, mut scheme: Type) -> Option<PublicLayer> {
        let mut binders = HashSet::new();
        let mut solvable = true;
        for _ in 0..256 {
            match scheme {
                Type::Forall { param, body, .. } => {
                    solvable &= param.effective_kind() == Kind::Star && binders.insert(param.name);
                    scheme = *body;
                }
                Type::Function { param, ret, .. } => {
                    return Some(PublicLayer {
                        domain: *param,
                        result: *ret,
                        binders: solvable.then_some(binders),
                    });
                }
                _ => scheme = self.expand_alias(&scheme)?,
            }
        }
        None
    }

    /// A complete packet or result can refute a candidate's repeated type
    /// parameter. Unresolved context cannot authorize a negative answer.
    pub(in super::super) fn allows_generic_call(
        &self,
        candidate: Option<&Type>,
        explicit: &[&Type],
        packet: &TypeEvidence,
        expected_result: &TypeEvidence,
    ) -> bool {
        let Some(candidate) = candidate else {
            return true;
        };
        let Some(layer) = self
            .explicit_scheme(candidate, explicit)
            .and_then(|scheme| self.public_layer(scheme))
        else {
            return true;
        };
        let Some(binders) = &layer.binders else {
            return true;
        };
        if binders.is_empty() {
            return true;
        }
        self.substitutions(
            binders,
            [(&layer.domain, packet), (&layer.result, expected_result)],
        )
        .is_ok()
    }

    fn specialize(
        &self,
        binders: &HashSet<String>,
        constraints: [(&Type, &TypeEvidence); 2],
        selected: &Type,
        span: Span,
    ) -> Option<Type> {
        let subst = self.substitutions(binders, constraints).ok()?;
        if subst.is_empty() {
            return None;
        }
        let selected = self.project_inner(selected, binders, &mut 256);
        let pattern = self.matcher_input(&selected, span, false, &mut 256)?;
        Some(convert_type(&subst_type(&pattern, &subst)))
    }

    fn substitutions(
        &self,
        binders: &HashSet<String>,
        constraints: [(&Type, &TypeEvidence); 2],
    ) -> Result<HashMap<String, Type<Lowered>>, ()> {
        let mut subst = HashMap::new();
        let mut deferred = Vec::new();
        let empty = HashMap::new();
        let ctx = AliasCtx {
            local: &empty,
            cross_module: &empty,
            type_interner: None,
            source_module: None,
            package: None,
            binder_locals: None,
        };
        let holes = HashSet::from([TARGET_HOLE.to_owned()]);
        for (public, observed) in constraints {
            if matches!(observed, TypeEvidence::Unknown) {
                continue;
            }
            let span = public.span();
            let projection = self.project_inner(public, binders, &mut 256);
            let Some(pattern) = self.matcher_input(&projection, span, false, &mut 256) else {
                continue;
            };
            let Some(mut target) = self.matcher_input(observed, span, true, &mut 256) else {
                continue;
            };
            let revisit = mask_partial_binders(&pattern, &mut target, binders);
            unify_pattern_with_holes_state(
                &pattern, &target, binders, &holes, &mut subst, span, &ctx, true, true,
            )
            .map_err(|_| ())?;
            if revisit {
                deferred.push((pattern, observed));
            }
        }
        for (pattern, observed) in deferred {
            let specialized = convert_type(&subst_type(&pattern, &subst));
            if !self.project(&specialized).may_match(observed) {
                return Err(());
            }
        }
        Ok(subst)
    }

    // Surface programs can be incomplete or ill-kinded. Construct only the
    // first-order fragment accepted by the checked unifier. Higher-rank,
    // higher-kinded and unresolved source types provide no rigid constraint.
    fn matcher_input(
        &self,
        shape: &TypeEvidence,
        span: Span,
        target: bool,
        fuel: &mut usize,
    ) -> Option<Type<Lowered>> {
        use TypeEvidence as E;
        *fuel = fuel.checked_sub(1)?;
        let mut child = |part: &TypeEvidence| self.matcher_input(part, span, target, fuel);
        let meta = Meta::new(span);
        Some(match shape {
            E::Unknown if target => Type::synth_path(vec![TARGET_HOLE.to_owned()], vec![], span),
            E::SchemeVariable(name) if !target => {
                Type::synth_path(vec![name.clone()], vec![], span)
            }
            E::Unit => Type::Unit { meta },
            E::Bottom => Type::Bottom { meta },
            E::Function(a, b) => Type::synth_function(vec![child(a)?], child(b)?, span),
            E::Product(left, right) => Type::Product {
                left: Box::new(child(left)?),
                right: Box::new(child(right)?),
                meta,
            },
            E::Sum(left, right) => Type::Sum {
                left: Box::new(child(left)?),
                right: Box::new(child(right)?),
                meta,
            },
            E::Nominal(name, args) => {
                let (leaf, owner) = name.split_last()?;
                let modules = self.modules.borrow();
                let arity = modules
                    .get(&owner.join("/"))?
                    .as_ref()?
                    .nominals
                    .get(leaf)?;
                if *arity != Some(args.len()) {
                    return None;
                }
                Type::synth_path(
                    name.clone(),
                    args.iter().map(&mut child).collect::<Option<_>>()?,
                    span,
                )
            }
            _ => return None,
        })
    }
}

// A whole scheme variable can be solved only by a closed type. If the
// target has a known outer shape with an unknown part, defer that comparison
// until another occurrence has had the opportunity to solve the binder.
fn mask_partial_binders(
    pattern: &Type<Lowered>,
    target: &mut Type<Lowered>,
    binders: &HashSet<String>,
) -> bool {
    if let Type::Path { segments, args, .. } = pattern
        && let [head] = segments.as_slice()
        && args.is_empty()
        && binders.contains(head.as_str())
    {
        if matches!(target, Type::Path {segments, ..} if segments.len()==1 && segments[0].as_str()==TARGET_HOLE)
        {
            return false;
        }
        let mut free = HashSet::new();
        collect_free_type_vars(target, &mut free);
        if free.contains(TARGET_HOLE) {
            *target = Type::synth_path(vec![TARGET_HOLE.to_owned()], vec![], target.span());
            return true;
        }
        return false;
    }
    match (pattern, target) {
        (
            Type::Function {
                param: a, ret: b, ..
            },
            Type::Function {
                param: x, ret: y, ..
            },
        )
        | (
            Type::Product {
                left: a, right: b, ..
            },
            Type::Product {
                left: x, right: y, ..
            },
        )
        | (
            Type::Sum {
                left: a, right: b, ..
            },
            Type::Sum {
                left: x, right: y, ..
            },
        ) => {
            let left = mask_partial_binders(a, x, binders);
            let right = mask_partial_binders(b, y, binders);
            left || right
        }
        (Type::Path { args, .. }, Type::Path { args: actual, .. }) => {
            let mut deferred = false;
            for (pat, arg) in args.iter().zip(actual) {
                deferred |= mask_partial_binders(pat, arg, binders);
            }
            deferred
        }
        _ => false,
    }
}

impl TypeEvidence {
    pub(in super::super) fn packet(values: impl DoubleEndedIterator<Item = Self>) -> Self {
        values
            .rev()
            .reduce(|right, left| Self::Product(Box::new(left), Box::new(right)))
            .unwrap_or(Self::Unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_binders_share_closed_evidence_across_arguments_and_result() {
        use TypeEvidence::{Bottom, Function, Product, Unit, Unknown};
        let source = "mod m; fn same[T](a: T, b: T) -> T { a }";
        let probe = crate::pass::parser::probe_tooling(
            source,
            Some(crate::ast::KioFileKind::Module),
            Some(source.len() as u32),
            None,
        );
        let module = crate::scope_walk::tooling_module(&probe).unwrap();
        let types = CompletionTypes::new(&probe, &module, &[], &|_| None, Default::default(), None);
        let span = Span::new(0, 1);
        let variable = |name: &str| Type::synth_path(vec![name.to_owned()], vec![], span);
        let domain = Type::Product {
            left: Box::new(variable("T")),
            right: Box::new(variable("T")),
            meta: Meta::new(span),
        };
        let result = variable("T");
        let other = variable("U");
        let binders = HashSet::from(["T".to_owned(), "U".to_owned()]);
        let pair = |a, b| Product(Box::new(a), Box::new(b));
        let arrow = |a, b| Function(Box::new(a), Box::new(b));
        // A bit names one of the closed witnesses in this table. A partial
        // observation can restrict a solution but cannot supply it.
        let cases = [
            (Unknown, false, 0b111111),
            (Unit, true, 0b000001),
            (Bottom, true, 0b000010),
            (pair(Unit, Unit), true, 0b000100),
            (pair(Unit, Bottom), true, 0b001000),
            (pair(Bottom, Unit), true, 0b010000),
            (arrow(Unit, Unit), true, 0b100000),
            (pair(Unit, Unknown), false, 0b001100),
            (pair(Unknown, Unit), false, 0b010100),
            (pair(Bottom, Unknown), false, 0b010000),
            (arrow(Unit, Unknown), false, 0b100000),
        ];
        for (a, ac, am) in &cases {
            for (b, bc, bm) in &cases {
                let packet = pair(a.clone(), b.clone());
                for (z, zc, zm) in &cases {
                    for (ret, linked) in [(&result, true), (&other, false)] {
                        let answer = types.substitutions(&binders, [(&domain, &packet), (ret, z)]);
                        let fixed = *ac || *bc || (linked && *zc);
                        let possible = am & bm & if linked { *zm } else { 0b111111 };
                        assert_eq!(
                            answer.is_ok(),
                            !fixed || possible != 0,
                            "observations {am} {bm} {zm}, linked={linked}"
                        );
                        if let Ok(solved) = answer {
                            assert_eq!(solved.contains_key("T"), fixed);
                            assert_eq!(solved.contains_key("U"), !linked && *zc);
                        }
                    }
                }
            }
        }
    }
}
