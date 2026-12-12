//! Infer the type of an editable sequence initializer from its projected call.
//! The marker replaces the whole initializer before projection. It has no
//! source spelling and never reaches the compiler or its persistent caches.

use super::{CompletionTypes, TypeEvidence};
use crate::ast::{
    CallArg, Expr, Kind, Lowered, Meta, ParamPattern, ParamPatternElem, PathSegment, Type,
    build_product_right_fold, convert_type,
};
use crate::pass::typecheck_core::{
    GoalDelta, GoalOrigin, GoalSolutionPolicy, GoalStore, InternedType,
    IsolatedSpecializationContext, ScopedType, contains_goal_beneath_forall, subst_type,
};
use crate::span::Span;
use std::collections::HashMap;
use std::sync::Arc;

const SOURCE: &str = "#sequence-source";
type SolverType = Type<Lowered>;

pub(in super::super) fn source_hole(span: Span) -> Expr {
    Expr::Path {
        occurrence: Default::default(),
        segments: vec![PathSegment {
            name: SOURCE.to_owned(),
            span,
        }],
        meta: Meta::new(span),
        ext: (),
    }
}

impl CompletionTypes<'_, '_> {
    pub(in super::super) fn sequence_source(
        &self,
        application: &Expr,
        result: &TypeEvidence,
        unshifted: u32,
    ) -> TypeEvidence {
        let solve = || {
            let span = application.span();
            let mut query = Sequence::new(self, span, unshifted)?;
            let hole = query.fresh(Kind::Star)?;
            query.locals.push((SOURCE, hole.clone()));
            let expected = query.contextual_type(result)?;
            query.check(application, &expected)?;
            Some(shape(&query.resolve(&hole)?))
        };
        solve().unwrap_or(TypeEvidence::Unknown)
    }
}

struct Sequence<'a, 'b, 's> {
    types: &'a CompletionTypes<'b, 's>,
    store: GoalStore,
    delta: GoalDelta,
    context: Arc<IsolatedSpecializationContext>,
    locals: Vec<(&'a str, SolverType)>,
    span: Span,
    unshifted: u32,
    budget: usize,
}

impl<'a, 'b, 's> Sequence<'a, 'b, 's> {
    fn new(types: &'a CompletionTypes<'b, 's>, span: Span, unshifted: u32) -> Option<Self> {
        let (store, delta) = GoalStore::isolated_application(span).ok()?;
        let mut heads = HashMap::new();
        for (owner, module) in types.modules.borrow().iter() {
            let Some(module) = module else { continue };
            for (name, arity) in &module.nominals {
                if let Some(arity) = arity {
                    let mut path: Vec<_> = owner.split('/').map(str::to_owned).collect();
                    path.push(name.clone());
                    heads.insert(path, Kind::arrow_chain(*arity));
                }
            }
        }
        Some(Self {
            types,
            store,
            delta,
            context: IsolatedSpecializationContext::from_canonical_nominal_head_kinds(heads),
            locals: Vec::new(),
            span,
            unshifted,
            budget: 512,
        })
    }

    fn fresh(&mut self, kind: Kind) -> Option<SolverType> {
        self.budget = self.budget.checked_sub(1)?;
        let goal = self
            .store
            .reserve_goal_in_live_delta(
                &mut self.delta,
                kind,
                GoalSolutionPolicy::PolytypeAllowed,
                GoalOrigin::annotation(self.span),
            )
            .ok()?;
        Some(
            self.store
                .scoped_goal_at(goal, vec![], self.delta.owner(), self.span)
                .ok()?
                .ty()
                .clone_type(),
        )
    }

    fn scoped(&self, ty: &SolverType) -> Option<ScopedType> {
        if contains_goal_beneath_forall(ty, false) {
            return None;
        }
        self.store
            .scoped_type(
                self.delta.owner(),
                InternedType::fresh_canonical(ty.clone()),
                self.span,
            )
            .ok()
    }

    fn resolve(&self, ty: &SolverType) -> Option<SolverType> {
        Some(
            self.store
                .zonk_for_progress(&self.delta, self.scoped(ty)?, &*self.context)
                .ok()?
                .ty()
                .clone_type(),
        )
    }

    fn equal(&mut self, a: &SolverType, b: &SolverType) -> Option<()> {
        let a = self.scoped(a)?;
        let b = self.scoped(b)?;
        self.store
            .constrain(&mut self.delta, a, b, self.span, &*self.context)
            .ok()
    }

    fn contextual_type(&mut self, value: &TypeEvidence) -> Option<SolverType> {
        use TypeEvidence as E;
        let meta = Meta::new(self.span);
        Some(match value {
            E::Unknown | E::Forall(_) | E::SchemeVariable(_) => self.fresh(Kind::Star)?,
            E::Unit => Type::Unit { meta },
            E::Bottom => Type::Bottom { meta },
            E::Product(a, b) => Type::Product {
                left: Box::new(self.contextual_type(a)?),
                right: Box::new(self.contextual_type(b)?),
                meta,
            },
            E::Sum(a, b) => Type::Sum {
                left: Box::new(self.contextual_type(a)?),
                right: Box::new(self.contextual_type(b)?),
                meta,
            },
            E::Function(a, b) => Type::synth_function(
                vec![self.contextual_type(a)?],
                self.contextual_type(b)?,
                self.span,
            ),
            E::Nominal(name, args) => Type::synth_path(
                name.clone(),
                args.iter()
                    .map(|a| self.contextual_type(a))
                    .collect::<Option<_>>()?,
                self.span,
            ),
        })
    }

    // Declaration types come from editable overlays. Only import fully
    // identified constructors and scoped binders into the compiler's solver.
    fn import(&mut self, raw: &Type, bound: &mut Vec<(String, Kind)>) -> Option<SolverType> {
        self.budget = self.budget.checked_sub(1)?;
        let meta = Meta::new(raw.span());
        Some(match raw {
            Type::Path { segments, args, .. } => {
                let (leaf, owner) = segments.split_last()?;
                let binder = (owner.is_empty())
                    .then(|| bound.iter().rev().find(|(n, _)| n == leaf.as_str()))
                    .flatten();
                let arity = if let Some((_, kind)) = binder {
                    kind.arity()
                } else {
                    if let Some(expanded) = self.types.expand_alias(raw) {
                        return self.import(&expanded, bound);
                    }
                    self.types
                        .modules
                        .borrow()
                        .get(&owner.join("/"))?
                        .as_ref()?
                        .nominals
                        .get(leaf.as_str())
                        .copied()
                        .flatten()?
                };
                if arity != args.len() {
                    return None;
                }
                Type::synth_path(
                    segments.iter().map(|s| s.name.clone()).collect(),
                    args.iter()
                        .map(|a| self.import(a, bound))
                        .collect::<Option<_>>()?,
                    raw.span(),
                )
            }
            Type::Forall { param, body, .. } => {
                bound.push((param.name.clone(), param.effective_kind()));
                let body = Box::new(self.import(body, bound)?);
                bound.pop();
                Type::Forall {
                    param: param.clone(),
                    body,
                    meta,
                }
            }
            Type::Function { param, ret, .. } => Type::synth_function(
                vec![self.import(param, bound)?],
                self.import(ret, bound)?,
                raw.span(),
            ),
            Type::Product { left, right, .. } => Type::Product {
                left: Box::new(self.import(left, bound)?),
                right: Box::new(self.import(right, bound)?),
                meta,
            },
            Type::Sum { left, right, .. } => Type::Sum {
                left: Box::new(self.import(left, bound)?),
                right: Box::new(self.import(right, bound)?),
                meta,
            },
            Type::Unit { .. } | Type::Bottom { .. } => convert_type(raw),
            Type::Infer { .. } => return None,
            Type::Goal { ext, .. } => match *ext {},
        })
    }

    fn annotation(&mut self, raw: &Type) -> Option<SolverType> {
        self.import(&self.types.source_type(raw), &mut Vec::new())
    }

    fn synth(&mut self, expr: &'a Expr) -> Option<SolverType> {
        let ty = self.fresh(Kind::Star)?;
        self.check(expr, &ty)?;
        self.resolve(&ty)
    }

    fn packet(&mut self, values: &[&'a Expr], expected: &SolverType) -> Option<()> {
        let slots = (0..values.len())
            .map(|_| self.fresh(Kind::Star))
            .collect::<Option<Vec<_>>>()?;
        self.equal(
            &build_product_right_fold(slots.clone(), self.span),
            expected,
        )?;
        for (value, slot) in values.iter().zip(slots) {
            self.check(value, &slot)?;
        }
        Some(())
    }

    fn bind_pattern(&mut self, pattern: &'a ParamPattern, ty: &SolverType) -> Option<()> {
        let mut slots = Vec::new();
        for item in &pattern.elems {
            let slot = self.fresh(Kind::Star)?;
            match item {
                ParamPatternElem::Bind { name, ty, .. } => {
                    if !matches!(ty, Type::Infer { .. }) {
                        let annotation = self.annotation(ty)?;
                        self.equal(&slot, &annotation)?;
                    }
                    self.locals.push((name, slot.clone()));
                }
                ParamPatternElem::BindTuple { name, inner, .. } => {
                    self.locals.push((name, slot.clone()));
                    self.bind_pattern(inner, &slot)?;
                }
                ParamPatternElem::Tuple(inner) => self.bind_pattern(inner, &slot)?,
            }
            slots.push(slot);
        }
        self.equal(&build_product_right_fold(slots, pattern.span), ty)
    }

    fn check(&mut self, expr: &'a Expr, expected: &SolverType) -> Option<()> {
        self.budget = self.budget.checked_sub(1)?;
        match expr {
            Expr::Path { segments, .. } => {
                if let [name] = segments.as_slice()
                    && let Some((_, ty)) =
                        self.locals.iter().rev().find(|(n, _)| *n == name.as_str())
                {
                    return self.equal(&ty.clone(), expected);
                }
                let shift = u32::from(segments.first()?.span.start > self.unshifted);
                if let Some(ty) = self.types.path_type(segments, shift) {
                    let known = self.import(&ty, &mut Vec::new())?;
                    self.equal(&known, expected)?;
                }
            }
            Expr::Call { callee, args, .. } => self.call(callee, args, None, expected)?,
            Expr::Ufcs {
                callee,
                args,
                receiver,
                flavor,
                ..
            } => self.call(callee, args, Some((receiver, *flavor)), expected)?,
            Expr::Tuple { items, .. } => {
                self.packet(&items.iter().collect::<Vec<_>>(), expected)?
            }
            Expr::Unit { .. } => self.equal(
                &Type::Unit {
                    meta: Meta::new(expr.span()),
                },
                expected,
            )?,
            Expr::Let {
                name,
                ty,
                pattern,
                value,
                body,
                ..
            } => {
                let slot = match ty {
                    Some(t) if !matches!(t, Type::Infer { .. }) => self.annotation(t)?,
                    _ => self.fresh(Kind::Star)?,
                };
                self.check(value, &slot)?;
                let old = self.locals.len();
                self.locals.push((name, slot.clone()));
                if let Some(p) = pattern {
                    self.bind_pattern(p, &slot)?
                }
                self.check(body, expected)?;
                self.locals.truncate(old);
            }
            Expr::Seq { value, body, .. } => {
                self.check(
                    value,
                    &Type::Unit {
                        meta: Meta::new(value.span()),
                    },
                )?;
                self.check(body, expected)?;
            }
            Expr::FnExpr {
                sig, body, ret_ty, ..
            } if !sig.has_type_params() && sig.value_group_count() == 1 => {
                let old = self.locals.len();
                let mut inputs = Vec::new();
                for param in sig.value_params() {
                    let slot = match &param.ty {
                        Some(t) if !matches!(t, Type::Infer { .. }) => self.annotation(t)?,
                        _ => self.fresh(Kind::Star)?,
                    };
                    self.locals.push((&param.name, slot.clone()));
                    if let Some(p) = &param.pattern {
                        self.bind_pattern(p, &slot)?
                    }
                    inputs.push(slot);
                }
                let ret = match ret_ty {
                    Some(t) if !matches!(t, Type::Infer { .. }) => self.annotation(t)?,
                    _ => self.fresh(Kind::Star)?,
                };
                self.equal(
                    &Type::synth_function(inputs, ret.clone(), expr.span()),
                    expected,
                )?;
                self.check(body, &ret)?;
                self.locals.truncate(old);
            }
            _ => {}
        }
        Some(())
    }

    fn call(
        &mut self,
        callee: &'a Expr,
        args: &'a [CallArg],
        receiver: Option<(&'a Expr, crate::ast::UfcsFlavor)>,
        expected: &SolverType,
    ) -> Option<()> {
        let scheme = self.synth(callee)?;
        let mut body = &scheme;
        let mut replacements = HashMap::new();
        let mut values = Vec::new();
        for arg in args {
            match arg {
                CallArg::Type(written) => {
                    let Type::Forall {
                        param, body: next, ..
                    } = body
                    else {
                        return None;
                    };
                    let kind = param.effective_kind();
                    let ty = if matches!(written, Type::Infer { .. }) {
                        self.fresh(kind)?
                    } else if kind == Kind::Star {
                        self.annotation(written)?
                    } else {
                        // A written higher-kinded argument needs a constructor
                        // kind check before it can be substituted into a head.
                        return None;
                    };
                    replacements.insert(param.name.clone(), ty);
                    body = next;
                }
                CallArg::Value(value) => values.push(value),
            }
        }
        if let Some((receiver, flavor)) = receiver {
            flavor.insert_receiver(&mut values, receiver)
        }
        if values.is_empty() && !args.is_empty() {
            return self.equal(&subst_type(body, &replacements), expected);
        }
        while let Type::Forall {
            param, body: next, ..
        } = body
        {
            replacements.insert(param.name.clone(), self.fresh(param.effective_kind())?);
            body = next;
        }
        let Type::Function { param, ret, .. } = body else {
            return Some(());
        };
        self.equal(&subst_type(ret, &replacements), expected)?;
        self.packet(&values, &subst_type(param, &replacements))
    }
}

fn shape(ty: &SolverType) -> TypeEvidence {
    use TypeEvidence as E;
    match ty {
        Type::Unit { .. } => E::Unit,
        Type::Bottom { .. } => E::Bottom,
        Type::Function { param, ret, .. } => {
            E::Function(Box::new(shape(param)), Box::new(shape(ret)))
        }
        Type::Product { left, right, .. } => {
            E::Product(Box::new(shape(left)), Box::new(shape(right)))
        }
        Type::Sum { left, right, .. } => E::Sum(Box::new(shape(left)), Box::new(shape(right))),
        Type::Forall { body, .. } => E::Forall(Box::new(shape(body))),
        Type::Path { segments, args, .. } if segments.len() > 1 => E::Nominal(
            segments.iter().map(|s| s.name.clone()).collect(),
            args.iter().map(shape).collect(),
        ),
        _ => E::Unknown,
    }
}
