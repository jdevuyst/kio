//! Structural recovery: `Module<Prime>` → `Module<Enriched>`.
//!
//! On the backend-facing build route this is a post-validation, pre-emit pass:
//! its owner-issued input has passed standalone Kio' checking and
//! statement-spine canonicalization. A raw `Module<Prime>` carries only AST
//! shape and cannot enter the production recovery boundary.
//! Products, sums, matches and conditionals are expressed through
//! right-leaning chains of the
//! intrinsics (`__pair__` / `__fst__` / `__snd__` /
//! `__left__` / `__right__` / `__either__` /
//! `__if_then_else__` / `__and__` / `__or__`). That shape is faithful but verbose: every
//! conditional is an IIFE-wrapped thunk pair, every n-arm match a
//! nest of `__either__` dispatch wrappers.
//!
//! This pass collapses those chains into the **enriched IR** — the
//! `Expr::Enriched*` variants — for backend-neutral optimization and
//! later routing. Host emitters consume the resulting `Module<Routed>`;
//! `backends::kio_prime` bypasses recovery and consumes `Module<Prime>` because
//! its job is to re-emit Kio' source.
//!
//! ## Recovered patterns
//!
//! - **Product construction** — a right-leaning `__pair__` chain
//!   becomes a flat n-ary [`Expr::EnrichedTuple`]. Chains flatten
//!   maximally: every `__pair__` level contributes one slot to
//!   the resulting `items: Vec<…>`. A chain that breaks at a
//!   non-`__pair__` interior recovers up to the break (the
//!   broken-off subtree becomes the final slot and recovers on its
//!   own).
//! - **Product access** — a `__fst__` / `__snd__` call becomes an
//!   [`Expr::EnrichedProject`] over the n-ary spine of its target
//!   product. `__snd__[A][R]` uses a two-slot view whose final
//!   slot retains all of `R`, including an explicit product tail.
//!   The target is recovered and evaluated once without rebuilding
//!   the suffix product.
//! - **Sum injection** — a `__left__` / `__right__` chain that
//!   names a single positional variant in a statically-known sum
//!   becomes an [`Expr::EnrichedInject`] with n-ary
//!   `variant` / `variants`. A `__right__` whose payload is a
//!   *dynamic* sub-sum value (`R` is a sum, but the payload is not
//!   itself an injection) recovers as an [`Expr::EnrichedMatch`]
//!   that re-injects each variant of the inner sum into the outer
//!   n-ary at the appropriate offset — `Sum(A, R)` mints one
//!   `Sum_<1+spine(R)>` shape, so the dynamic-right needs a
//!   per-variant re-tag rather than a single inject.
//! - **Sum elimination** — a right-leaning `__either__` chain
//!   becomes an n-arm [`Expr::EnrichedMatch`]. The chain follows the
//!   right handler `fr = .(r) { __either__(r, …) }` while its
//!   scrutinee is the bound `r` and the inner handlers are immediate
//!   values that do not capture `r`. Computed
//!   handlers with unknown effects are staged before dispatch in source-call
//!   order; proved-pure factories may move into their selected arms.
//! - **Conditional** — `__if_then_else__(B, A, c, then, else)` becomes an
//!   [`Expr::EnrichedConditional`]. A literal `.() { body }` thunk
//!   has its wrapper stripped; a thunk expression with unknown
//!   evaluation effects is staged before branch selection
//!   and applied via `Call(thunk, [])` only on the selected branch.
//!   Staging keeps the intrinsic call's eager left-to-right argument
//!   evaluation separate from its lazy thunk invocation.
//! - **Short-circuit Boolean** — `__and__(B, left, right_thunk)` and
//!   `__or__(B, left, right_thunk)` use the same conditional node. A computed
//!   left is bound once and is also the unchanged result of the skipped
//!   branch. The right thunk follows the same construction/invocation rules.
//!
//! The pass is **total over saturated, directly recoverable structural
//! roots**: every matching `__pair__`, `__fst__` / `__snd__`, `__left__` /
//! `__right__`, `__either__`, `__if_then_else__`, `__and__`, or `__or__` root collapses to one of
//! the `Enriched*` nodes. Residual applications — including partially
//! applied and type-only application stages — and indirect uses do not match
//! that root shape. They retain their generic core shape as children recover
//! recursively. `__absurd__` has no structural form and likewise remains for
//! routing as a call. Recovery is observationally a no-op; it only gives codegen
//! a higher-level shape to lower.
//!
//! Type-arg awareness: on the backend-facing route, standalone validation's
//! completion bake has made every intrinsic type-argument slot an explicit
//! `CallArg::Type` (with no `Type::Infer` placeholder), whether the artifact
//! came through full-Kio substitution or direct Kio' checking. The `__fst__` / `__snd__` /
//! `__left__` / `__right__` chains therefore carry the `R` type argument from
//! which recovery reads `arity` / `variants` through [`type_arg_type`].

// `maybe_par_iter!` / `maybe_into_par_iter!` (`src/par.rs`) leave the
// trailing `.map(â¦)` to resolve `ParallelIterator` at the call site,
// so the prelude is imported here under `parallel`; with the feature
// off the sequential arm needs no import and rayon is absent.
#[cfg(feature = "parallel")]
use rayon::prelude::*;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use crate::ast::{
    CallArg, Enriched, EnrichedArm, Expr, FnDef, Item, Meta, Module, PackageFile, PathSegment,
    Prime, Type, convert_host_fn, convert_host_type, convert_meta, convert_newtype,
    convert_signature, convert_type, convert_type_alias,
};
use crate::pass::resolve::{ModuleEntry, Package, PackageFileEntry};
use crate::prime::typer::{ValidatedPrimePackage, ValidatedPrimePackageFile};
use crate::span::Span;

/// Recover a whole typed package into the enriched-IR phase. Each
/// module body, every exported fn body in the package file, and the
/// per-module name-resolution scope are carried across; only the
/// expression bodies actually change shape.
///
/// **Parallelism.** Each worker builds the small exact newtype view for its
/// module, then runs independently. Each module gets its own [`Recoverer`]
/// and [`RecoveryCtx`], so the per-walk `fresh` counter is local — the
/// synthetic `__rec<N>` names it mints are bound inside a single
/// match-arm scope, so per-module counters don't collide. The
/// `BTreeMap` collect preserves input order, so the resulting
/// package's module iteration is byte-identical to the serial walk.
pub fn recover_package(package: &ValidatedPrimePackage) -> Package<Enriched> {
    recover_package_impl(package.package())
}

fn recover_package_impl(package: &Package<Prime>) -> Package<Enriched> {
    // Per-module recovery via rayon. Each module resolves its own exact
    // local/selective/qualified newtype surface and mutates only its per-walk
    // `Recoverer` (just a `fresh` counter for synthetic param names). The
    // input order from `package.modules()` (a `BTreeMap`) is
    // preserved by the collect, so the output `BTreeMap` matches
    // the serial walk's iteration order.
    let entries: Vec<(String, ModuleEntry<Enriched>)> =
        crate::maybe_into_par_iter!(package.modules().collect::<Vec<_>>())
            .map(|(path, entry)| {
                let ctx = RecoveryCtx::for_module(package, &entry.module);
                let mut r = Recoverer::new(&ctx);
                (
                    (*path).to_owned(),
                    ModuleEntry::<Enriched> {
                        file_path: entry.file_path.clone(),
                        module: r.recover_module(&entry.module),
                        scope: entry.scope.clone(),
                    },
                )
            })
            .collect();
    let modules: BTreeMap<String, ModuleEntry<Enriched>> = entries.into_iter().collect();
    let package_file = package
        .package_file()
        .map(|entry| PackageFileEntry::<Enriched> {
            file_path: entry.file_path.clone(),
            package_name: entry.package_name.clone(),
            package_file: Recoverer::new(&RecoveryCtx::default())
                .recover_package_file(&entry.package_file),
        });
    Package::<Enriched>::from_parts(modules, package_file)
}

#[cfg(all(test, feature = "surface"))]
pub(crate) fn recover_package_for_test(package: &Package<Prime>) -> Package<Enriched> {
    recover_package_impl(package)
}

/// Recover a single typed module using a pre-computed package catalogue.
/// Only entries whose consumer identity is this module enter the local
/// recovery context. Used by the
/// [`crate::cache::enriched`] miss path so the per-module work is
/// equivalent whether the cache is enabled or not.
///
/// `cli`-gated: it takes the cache layer's `PackageKeyInputs` and is
/// only ever called from `cache::enriched`, so it compiles only when the
/// `cache` module is in the build.
#[cfg(feature = "cli")]
pub(crate) fn recover_module_with_package_inputs(
    prepared: crate::cache::enriched::RecoveryModule<'_>,
) -> Module<Enriched> {
    let module = prepared.module();
    let inputs = prepared.inputs();
    let mut ctx = RecoveryCtx::default();
    let module_path = module.path.segments.join("/");
    ctx.pure_functions = inputs
        .pure_functions()
        .get(&module_path)
        .cloned()
        .unwrap_or_default();
    for (scoped_name, input) in inputs.newtype_fields() {
        if scoped_name.module_path() != module_path {
            continue;
        }
        let Some(member) = inputs.newtype_members().get(scoped_name) else {
            continue;
        };
        assert_eq!(
            input.identity(),
            member.identity(),
            "enriched package inputs select one exact nominal per lexical head"
        );
        let info = NewtypeFieldInfo {
            field_name: input.ffi_key().as_str().to_owned(),
            projector_name: member.projector().as_str().to_owned(),
        };
        ctx.newtype_fields.insert(scoped_name.visible_head(), info);
    }
    Recoverer::new(&ctx).recover_module(module)
}

/// Recover a single package file. Companion to
/// [`recover_module_with_package_inputs`].
pub fn recover_package_file(export: ValidatedPrimePackageFile<'_>) -> PackageFile<Enriched> {
    let ctx = RecoveryCtx::default();
    Recoverer::new(&ctx).recover_package_file(export.package_file())
}

/// One non-immediate value argument lifted out of a recovered
/// structural dispatch. The enclosing `let` spine preserves the
/// original intrinsic call's eager, left-to-right argument evaluation;
/// the bound path can then appear inside a lazy match arm or branch
/// without moving the argument expression there.
struct StagedValue {
    name: String,
    span: Span,
    value: Expr<Enriched>,
}

/// Per-newtype lookup info used by record recovery. The exact nominal
/// scope selects this entry; its FFI key names the recovered field and
/// its projector member name recognizes the wrapper crossing.
#[derive(Debug, Clone)]
struct NewtypeFieldInfo {
    /// The newtype's FFI key (see
    /// [`crate::ast::Newtype::ffi_key`]) — the field name on the
    /// recovered `EnrichedFieldGet`.
    field_name: String,
    /// The projector's member name.
    projector_name: String,
}

/// Per-module read-only side table consulted during recovery. A visible
/// one- or two-segment newtype head maps to the exact local, selectively
/// imported, or qualified-imported declaration selected by that module's
/// ordinary nominal scope.
#[derive(Default)]
struct RecoveryCtx {
    newtype_fields: crate::pass::resolve::ResolvedNewtypeHeadMap<NewtypeFieldInfo>,
    pure_functions: crate::pass::purity::PureFunctions,
}

impl RecoveryCtx {
    fn for_module(package: &Package<Prime>, module: &Module<Prime>) -> Self {
        let mut ctx = RecoveryCtx {
            pure_functions: crate::pass::purity::PureFunctions::for_module(package, module),
            ..Default::default()
        };
        crate::pass::resolve::for_each_resolved_newtype_member_head(
            package,
            module,
            |visible_head, _owner, declaration| {
                let info = NewtypeFieldInfo {
                    field_name: declaration.ffi_key().to_owned(),
                    projector_name: declaration.projector.name.clone(),
                };
                ctx.newtype_fields.insert(visible_head, info);
            },
        );
        ctx
    }
}

/// Per-walk state. The `fresh` counter supplies the synthetic
/// binding and parameter names the `__either__`,
/// `__if_then_else__`, and sub-product recoveries mint. The `ctx` borrow points at the
/// module-scoped read-only [`RecoveryCtx`].
///
/// A fresh `Recoverer` is minted per module in [`recover_package`]'s
/// per-module fan-out. Synthetic names (`__rec<N>`) are lexical locals;
/// each named function owns its counter, including nested closures.
struct Recoverer<'a> {
    fresh: u32,
    ctx: &'a RecoveryCtx,
    locals: Vec<String>,
    // The Prime tree stays borrowed and stationary during this function walk.
    // Addresses distinguish exact continuations even when their spans coincide.
    either_tail_captures: HashMap<*const Expr<Prime>, bool>,
    #[cfg(test)]
    either_tail_scan_visits: usize,
}

impl<'a> Recoverer<'a> {
    /// Mint a per-walk recoverer that shares a module-scoped
    /// [`RecoveryCtx`]. The `fresh` counter starts at zero;
    /// synthetic names produced inside this walker do not interfere
    /// with any other walker's counter.
    fn new(ctx: &'a RecoveryCtx) -> Self {
        Recoverer {
            fresh: 0,
            ctx,
            locals: Vec::new(),
            either_tail_captures: HashMap::new(),
            #[cfg(test)]
            either_tail_scan_visits: 0,
        }
    }

    /// A fresh compiler-reserved identifier. The `__` prefix is
    /// reserved (user identifiers cannot begin with it), so these
    /// never collide with a source name; the counter keeps them
    /// distinct from each other.
    fn fresh_name(&mut self) -> String {
        let n = self.fresh;
        self.fresh += 1;
        format!("__rec{n}")
    }

    // ---- container walks (phase rebrand + body recovery) ------------

    fn recover_module(&mut self, m: &Module<Prime>) -> Module<Enriched> {
        Module {
            path: m.path.clone(),
            imports: m.imports.clone(),
            items: m.items.iter().map(|it| self.recover_item(it)).collect(),
            meta: convert_meta(&m.meta),
            doc: m.doc.clone(),
        }
    }

    fn recover_item(&mut self, item: &Item<Prime>) -> Item<Enriched> {
        match item {
            Item::FnDef(d) => Item::FnDef(self.recover_fn_def(d)),
            // `TypeAlias` (type-side only at Prime) and `Newtype` carry
            // no expression bodies — a plain phase rebrand suffices.
            Item::TypeAlias(a) => Item::TypeAlias(convert_type_alias::<Prime, Enriched>(a)),
            Item::Newtype(d) => Item::Newtype(convert_newtype::<Prime, Enriched>(d)),
            Item::TypeRecGroup(group) => {
                let mut group = crate::ast::convert_type_rec_group::<Prime, Enriched>(group);
                // Declaration validation consumed the written delimiter and
                // layout evidence for recursive-group diagnostics.
                group.source_layout = None;
                group.rec_span = None;
                group.open_brace_span = None;
                group.close_brace_span = None;
                Item::TypeRecGroup(group)
            }
            // Host items are signature-only and opaque in Kio' — a plain
            // phase rebrand suffices, no body to recover.
            Item::HostType(h) => Item::HostType(convert_host_type::<Prime, Enriched>(h)),
            Item::HostFn(h) => Item::HostFn(convert_host_fn::<Prime, Enriched>(h)),
            // Statically uninhabited at Prime.
            Item::LiteralAlias(_, ext) => match *ext {},
            Item::Labels(_, ext) => match *ext {},

            Item::Equiv(_, ext) => match *ext {},
            Item::Macro(_, ext) => match *ext {},
            Item::Op(_, ext) => match *ext {},
            Item::VariadicOperator(_, ext) => match *ext {},
            Item::RecGroup(_, ext) => match *ext {},
        }
    }

    fn recover_fn_def(&mut self, d: &FnDef<Prime>) -> FnDef<Enriched> {
        let saved = self.locals.len();
        let saved_fresh = std::mem::replace(&mut self.fresh, 0);
        self.locals
            .extend(d.sig.value_param_names().map(str::to_owned));
        let body = self.recover_expr(&d.body);
        self.locals.truncate(saved);
        self.either_tail_captures.clear();
        self.fresh = saved_fresh;
        FnDef {
            vis: d.vis.clone(),
            purity: d.purity,
            name: d.name.clone(),
            sig: convert_signature::<Prime, Enriched>(&d.sig),
            ret: convert_type::<Prime, Enriched>(&d.ret),
            // Post-Prime passes consume Kio' shape alone. Both Prime
            // and Enriched narrow `ret_elided` to `()`, so there is no
            // surface-provenance to carry.
            ret_elided: (),
            body,
            meta: convert_meta(&d.meta),
            doc: d.doc.clone(),
        }
    }

    fn recover_package_file(&mut self, e: &PackageFile<Prime>) -> PackageFile<Enriched> {
        PackageFile {
            name: e.name.clone(),
            build: e.build.clone(),
            // `bridge` is phase-independent — carried verbatim.
            bridge: e.bridge.clone(),
            meta: convert_meta(&e.meta),
        }
    }

    // ---- expression recovery ----------------------------------------

    fn recover_call_arg(&mut self, a: &CallArg<Prime>) -> CallArg<Enriched> {
        match a {
            CallArg::Type(t) => CallArg::Type(convert_type::<Prime, Enriched>(t)),
            CallArg::Value(v) => CallArg::Value(self.recover_expr(v)),
        }
    }

    /// Recover one expression. Non-`Call` nodes are a structural
    /// phase rebrand (mirroring `convert_expr`); a `Call` whose
    /// callee is a recoverable intrinsic chain root becomes the
    /// matching enriched node, and every other `Call` recurses.
    fn recover_expr(&mut self, e: &Expr<Prime>) -> Expr<Enriched> {
        match e {
            crate::ast::Expr::BlockCall { ext, .. } => match *ext {},
            Expr::Path {
                occurrence: _,
                segments,
                meta,
                ext: _,
            } => Expr::Path {
                occurrence: Default::default(),
                segments: segments.clone(),
                meta: convert_meta(meta),
                ext: (),
            },
            Expr::Call {
                source_trivia: _,
                occurrence: _,
                diagnostic: _,
                callee,
                args,
                meta,
                ext: _,
            } => {
                if let Some(name) = single_segment_callee(callee) {
                    if let Some(recovered) =
                        self.recover_opaque_intrinsic_packet(name, args, e.span())
                    {
                        return recovered;
                    }
                    let recovered = match name {
                        "__pair__" => self.recover_mk_pair(e),
                        "__fst__" | "__snd__" => self.recover_projection(e),
                        "__left__" | "__right__" => self.recover_injection(e),
                        "__either__" => self.recover_either(e),
                        "__if_then_else__" => self.recover_conditional(e),
                        "__and__" | "__or__" => self.recover_short_circuit(name, e),
                        _ => None,
                    };
                    if let Some(node) = recovered {
                        return node;
                    }
                }
                // A projector call on an ordinary newtype whose
                // argument is itself a positional access folds to an
                // `EnrichedFieldGet`. Opportunistic: only fires when
                // the recovered payload is an `EnrichedProject`;
                // otherwise the call recovers structurally below.
                if let Some(node) = self.recover_field_get(e) {
                    return node;
                }
                // Not a recoverable chain root — recurse structurally.
                Expr::Call {
                    source_trivia: Default::default(),
                    occurrence: Default::default(),
                    diagnostic: Default::default(),
                    callee: Box::new(self.recover_expr(callee)),
                    args: args.iter().map(|a| self.recover_call_arg(a)).collect(),
                    meta: convert_meta(meta),
                    ext: (),
                }
            }
            Expr::FnExpr {
                occurrence: _,
                sig,
                ret_ty,
                body,
                meta,
                caps: _,
            } => {
                let saved = self.locals.len();
                self.locals
                    .extend(sig.value_param_names().map(str::to_owned));
                let body = self.recover_expr(body);
                self.locals.truncate(saved);
                Expr::FnExpr {
                    occurrence: Default::default(),
                    sig: convert_signature::<Prime, Enriched>(sig),
                    ret_ty: ret_ty.as_ref().map(convert_type::<Prime, Enriched>),
                    body: Box::new(body),
                    meta: convert_meta(meta),
                    caps: (),
                }
            }
            Expr::Let {
                occurrence: _,
                name,
                name_span,
                ty,
                pattern: (),
                value,
                body,
                meta,
            } => {
                let value = Box::new(self.recover_expr(value));
                self.locals.push(name.clone());
                let body = Box::new(self.recover_expr(body));
                self.locals.pop();
                match flatten_bound_tuple_tail(name, value, body) {
                    Ok(flattened) => flattened,
                    Err((value, body)) => Expr::Let {
                        occurrence: Default::default(),
                        name: name.clone(),
                        name_span: *name_span,
                        ty: ty.as_ref().map(convert_type::<Prime, Enriched>),
                        pattern: (),
                        value,
                        body,
                        meta: convert_meta(meta),
                    },
                }
            }
            Expr::Seq {
                occurrence: _,
                value,
                body,
                meta,
            } => Expr::Seq {
                occurrence: Default::default(),
                value: Box::new(self.recover_expr(value)),
                body: Box::new(self.recover_expr(body)),
                meta: convert_meta(meta),
            },
            Expr::Unit {
                source_trivia: _,
                occurrence: _,
                meta,
            } => Expr::Unit {
                source_trivia: Default::default(),
                occurrence: Default::default(),
                meta: convert_meta(meta),
            },
            Expr::StrLit {
                occurrence: _,
                value,
                annotation,
                meta,
            } => Expr::StrLit {
                occurrence: Default::default(),
                value: value.clone(),
                annotation: convert_type::<Prime, Enriched>(annotation),
                meta: convert_meta(meta),
            },
            Expr::IntLit {
                occurrence: _,
                diagnostic: _,
                digits,
                annotation,
                meta,
            } => Expr::IntLit {
                occurrence: Default::default(),
                diagnostic: Default::default(),
                digits: digits.clone(),
                annotation: convert_type::<Prime, Enriched>(annotation),
                meta: convert_meta(meta),
            },
            Expr::FloatLit {
                occurrence: _,
                digits,
                annotation,
                meta,
            } => Expr::FloatLit {
                occurrence: Default::default(),
                digits: crate::pretty::canonical_float_digits(digits),
                annotation: convert_type::<Prime, Enriched>(annotation),
                meta: convert_meta(meta),
            },
            Expr::BoolLit {
                occurrence: _,
                value,
                annotation,
                meta,
            } => Expr::BoolLit {
                occurrence: Default::default(),
                value: *value,
                annotation: convert_type::<Prime, Enriched>(annotation),
                meta: convert_meta(meta),
            },
            // Surface-only / elaboration-bearing variants are
            // statically uninhabited at `Prime`.
            Expr::Tuple { ext, .. } => match *ext {},
            Expr::FnPlaceholder { ext, .. } => match *ext {},
            Expr::RecOrder { ext, .. } | Expr::RecQuote { ext, .. } => match *ext {},
            Expr::UserMacro { ext, .. } | Expr::ComptimeLiteral { ext, .. } => match *ext {},
            Expr::Ufcs { ext, .. } => match *ext {},
            Expr::OpChain { ext, .. } => match *ext {},
            Expr::RecCall { ext, .. } => match *ext {},
            // The enriched variants are this pass's *output*; they
            // cannot appear in its `Prime` input.
            Expr::EnrichedTuple { ext, .. }
            | Expr::EnrichedProject { ext, .. }
            | Expr::EnrichedInject { ext, .. }
            | Expr::EnrichedMatch { ext, .. }
            | Expr::EnrichedConditional { ext, .. }
            | Expr::EnrichedFieldGet { ext, .. } => match *ext {},
            Expr::LowHostCall { ext, .. }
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

    /// An opaque packet is evaluated before dispatch. Its projections read
    /// one binding, so neither a packet factory nor a handler factory moves
    /// into the selected branch or runs more than once.
    fn recover_opaque_intrinsic_packet(
        &mut self,
        intrinsic: &str,
        args: &[CallArg<Prime>],
        span: Span,
    ) -> Option<Expr<Enriched>> {
        let (type_arity, value_arity) = intrinsic_arity(intrinsic)?;
        if value_arity == 1
            || args.len() != type_arity + 1
            || !args[..type_arity]
                .iter()
                .all(|arg| matches!(arg, CallArg::Type(_)))
            || classify_intrinsic(intrinsic, args).is_some()
        {
            return None;
        }
        let CallArg::Value(packet) = &args[type_arity] else {
            return None;
        };
        if intrinsic == "__pair__" {
            return Some(self.recover_expr(packet));
        }
        if matches!(intrinsic, "__and__" | "__or__") {
            return Some(self.recover_boolean_packet(intrinsic, &args[0], packet, span));
        }
        let ty = |index| convert_type::<Prime, Enriched>(type_arg_type(&args[index]).as_ref());
        let (first_ty, left_ty, right_ty, result_ty) = match intrinsic {
            "__either__" => {
                let left = ty(0);
                let right = ty(1);
                let result = ty(2);
                (
                    Type::Sum {
                        left: Box::new(left.clone()),
                        right: Box::new(right.clone()),
                        meta: Meta::new(span),
                    },
                    Type::synth_function(vec![left], result.clone(), span),
                    Type::synth_function(vec![right], result.clone(), span),
                    result,
                )
            }
            "__if_then_else__" => {
                let result = ty(1);
                let thunk = Type::synth_function(
                    vec![Type::Unit {
                        meta: Meta::new(span),
                    }],
                    result.clone(),
                    span,
                );
                (ty(0), thunk.clone(), thunk, result)
            }
            _ => return None,
        };
        let packet_ty =
            crate::ast::build_product_right_fold(vec![first_ty.clone(), left_ty, right_ty], span);
        let name = self.fresh_name();
        let value = self.recover_expr(packet);
        let project = |index| Expr::EnrichedProject {
            occurrence: Default::default(),
            target: Box::new(enriched_local_path(&name, span)),
            index,
            arity: 3,
            target_ty: packet_ty.clone(),
            meta: Meta::new(span),
            ext: (),
        };
        let call = |callee, args| Expr::Call {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            diagnostic: Default::default(),
            callee: Box::new(callee),
            args,
            meta: Meta::new(span),
            ext: (),
        };
        let body = if intrinsic == "__if_then_else__" {
            Expr::EnrichedConditional {
                occurrence: Default::default(),
                cond: Box::new(project(0)),
                then_branch: Box::new(call(project(1), Vec::new())),
                else_branch: Box::new(call(project(2), Vec::new())),
                result_ty,
                meta: Meta::new(span),
                ext: (),
            }
        } else {
            let arms = (1..=2)
                .map(|index| {
                    let param = self.fresh_name();
                    EnrichedArm {
                        body: call(
                            project(index),
                            vec![CallArg::Value(enriched_local_path(&param, span))],
                        ),
                        param,
                        meta: Meta::new(span),
                    }
                })
                .collect();
            Expr::EnrichedMatch {
                occurrence: Default::default(),
                scrutinee: Box::new(project(0)),
                arms,
                scrutinee_ty: first_ty,
                result_ty,
                meta: Meta::new(span),
                ext: (),
            }
        };
        Some(wrap_staged_values(
            vec![StagedValue { name, span, value }],
            body,
        ))
    }

    // ---- pattern: product construction ------------------------------

    /// Recover the complete right-leaning `__pair__` chain into one
    /// n-ary product, preserving each nominal constructor boundary.
    fn recover_mk_pair(&mut self, e: &Expr<Prime>) -> Option<Expr<Enriched>> {
        let span = e.span();
        // The outermost `__pair__(A, R, …)` pins the whole product
        // type: `Product(A, R)` where `R` is the right spine of the
        // rest of the chain.
        let call = classify_intrinsic("__pair__", call_args(e)?)?;
        let synth_ty = synth_ty_from_pair(&call, SpineKind::Product, span)?;
        // A computed pair under an identity application supplies one opaque
        // suffix. Only visible pair boundaries can add individual slots.
        let mut slots = vec![self.recover_expr(value_arg(call.value_part, 0)?)];
        let mut tail = value_arg(call.value_part, 1)?;
        while let Some((head, rest)) = intrinsic_pair_components(tail) {
            slots.push(self.recover_expr(head));
            tail = rest;
        }
        slots.push(self.recover_expr(tail));
        Some(Expr::EnrichedTuple {
            occurrence: Default::default(),
            items: slots,
            synth_ty,
            meta: Meta::new(span),
            ext: (),
        })
    }

    /// If `e` is a projector application on an ordinary newtype
    /// using `Foo.get(payload)` or `alias.Foo.get(payload)`, return the
    /// FFI field key and payload value. Type-args preceding the value-arg
    /// are accepted and skipped.
    fn try_lift_newtype_projector<'e>(
        &self,
        e: &'e Expr<Prime>,
    ) -> Option<(String, &'e Expr<Prime>)> {
        let Expr::Call { callee, args, .. } = e else {
            return None;
        };
        let Expr::Path { segments, .. } = &**callee else {
            return None;
        };
        let (member, visible_head) = segments.split_last()?;
        let info = self.ctx.newtype_fields.get(visible_head)?;
        if member.as_str() != info.projector_name {
            return None;
        }
        let mut value_args = args.iter().filter_map(|a| match a {
            CallArg::Value(v) => Some(v),
            CallArg::Type(_) => None,
        });
        let payload = value_args.next()?;
        if value_args.next().is_some() {
            return None;
        }
        Some((info.field_name.clone(), payload))
    }

    // ---- pattern: product access ------------------------------------

    /// Recover the validated intrinsic's product view. `__fst__` selects
    /// the first slot of the explicit right spine; `__snd__` selects the
    /// final slot of a two-slot view, retaining the complete right type.
    /// Both forms preserve the original product type and one target evaluation.
    fn recover_projection(&mut self, e: &Expr<Prime>) -> Option<Expr<Enriched>> {
        let name = single_segment_callee(call_callee(e)?)?;
        let call = classify_intrinsic(name, call_args(e)?)?;
        let span = e.span();
        let inner = value_arg(call.value_part, 0)?;
        let target_ty = synth_ty_from_pair(&call, SpineKind::Product, span)?;
        match name {
            "__fst__" => Some(Expr::EnrichedProject {
                occurrence: Default::default(),
                target: Box::new(self.recover_expr(inner)),
                index: 0,
                arity: 1 + product_spine_count(type_arg_type(call.type_part.get(1)?).as_ref()),
                target_ty,
                meta: Meta::new(span),
                ext: (),
            }),
            "__snd__" => Some(Expr::EnrichedProject {
                occurrence: Default::default(),
                target: Box::new(self.recover_expr(inner)),
                index: 1,
                arity: 2,
                target_ty,
                meta: Meta::new(span),
                ext: (),
            }),
            _ => None,
        }
    }

    // ---- pattern: named-field access --------------------------------

    /// A projector call `Foo.foo(<positional access>)` /
    /// `alias.Foo.foo(<positional access>)` on an ordinary newtype whose
    /// argument, after recovery, is an [`Expr::EnrichedProject`] →
    /// [`Expr::EnrichedFieldGet`]. The synthetic field-get reads the
    /// named field directly from the projection's own `target` (the
    /// outer record value), carrying both the field name and the
    /// projection's positional layout (`index` / `arity` /
    /// `target_ty`) so a positional target lowers it as the same
    /// positional access while a native-record backend lowers it as
    /// `<target>.<field_name>`.
    ///
    /// Opportunistic: returns `None` when `e` is not a projector call
    /// on a resolved newtype member, or when the recovered payload is not
    /// a positional access. The caller then recovers the call
    /// structurally, leaving a plain projector call.
    fn recover_field_get(&mut self, e: &Expr<Prime>) -> Option<Expr<Enriched>> {
        let (field_name, payload) = self.try_lift_newtype_projector(e)?;
        let recovered_payload = self.recover_expr(payload);
        match recovered_payload {
            Expr::EnrichedProject {
                occurrence: _,
                target,
                index,
                arity,
                target_ty,
                meta,
                ext: (),
            } => Some(Expr::EnrichedFieldGet {
                occurrence: Default::default(),
                target,
                field_name,
                index,
                arity,
                target_ty,
                meta,
                ext: (),
            }),
            _ => None,
        }
    }

    // ---- pattern: sum injection -------------------------------------

    /// Recover a `__left__` / `__right__` root into structural sum IR.
    /// A static chain that names a single positional variant in a
    /// statically-known sum collapses to one flattened
    /// [`Expr::EnrichedInject`] with `{variant, variants}`. When a
    /// `__right__` carries a dynamic sub-sum value, recovery instead
    /// produces an [`Expr::EnrichedMatch`] whose arms re-tag each inner
    /// variant into the outer sum.
    fn recover_injection(&mut self, e: &Expr<Prime>) -> Option<Expr<Enriched>> {
        let span = e.span();
        // The outermost `__left__(A, R, …)` / `__right__(A, R, …)`
        // pins the whole sum type — `Sum(A, R)` — regardless of
        // whether the chain bottoms out statically or hands off to
        // `recover_dynamic_right` for a sub-sum payload.
        let name = single_segment_callee(call_callee(e)?)?;
        let outer_call = classify_intrinsic(name, call_args(e)?)?;
        let synth_ty = synth_ty_from_pair(&outer_call, SpineKind::Sum, span)?;
        if let Some((payload, variant, variants)) = self.static_injection_parts(e) {
            return Some(Expr::EnrichedInject {
                occurrence: Default::default(),
                payload: Box::new(payload),
                variant,
                variants,
                synth_ty,
                meta: Meta::new(span),
                ext: (),
            });
        }
        // Static-chain recovery failed: this must be a `__right__` whose
        // payload is a dynamic sub-sum value (`R` is structurally a sum,
        // while the payload is not itself an injection). Recover it as an
        // `EnrichedMatch` that re-tags every inner variant. `__left__` always
        // succeeds on the static path, and a non-injection call returns
        // `None` at both stages, preserving the `recover_expr` fallthrough.
        self.recover_dynamic_right(e, synth_ty)
    }

    /// `(recovered payload, flattened variant index, flattened variant
    /// count)` for a *static* injection chain rooted at `e`. The chain
    /// bottoms out at either a `__left__` (variant 0 of its
    /// immediate sum) or a `__right__` whose `R` is non-sum (the
    /// last variant of its immediate sum). Returns `None` when `e` is
    /// not an injection call, or when the chain breaks at a
    /// `__right__` whose `R` is a sum but whose payload is not
    /// itself an injection — the dynamic-sub-sum case
    /// [`Self::recover_dynamic_right`] handles instead.
    fn static_injection_parts(
        &mut self,
        e: &Expr<Prime>,
    ) -> Option<(Expr<Enriched>, usize, usize)> {
        let name = single_segment_callee(call_callee(e)?)?;
        let call = classify_intrinsic(name, call_args(e)?)?;
        let r_ty = type_arg_type(call.type_part.get(1)?);
        let inner = value_arg(call.value_part, 0)?;
        let variants = 1 + sum_spine_count(r_ty.as_ref());
        match name {
            "__left__" => Some((self.recover_expr(inner), 0, variants)),
            "__right__" => {
                if matches!(r_ty.as_ref(), Type::Sum { .. }) {
                    // `inner : R`, and `R` is structurally a sum. The
                    // static path only fires when `inner` is itself an
                    // injection into `R` — then its variant index,
                    // shifted up by one, is ours. A dynamic payload
                    // bails here and falls to `recover_dynamic_right`.
                    // An alias may hide a different number of right links in
                    // the outer type argument. Preserve the inner injection's
                    // own stopping point, including an intact sum payload.
                    let (payload, inner_variant, inner_variants) =
                        self.static_injection_parts(inner)?;
                    Some((payload, inner_variant + 1, inner_variants + 1))
                } else {
                    // `R` is atomic / nominal / aliased: `inner` is
                    // the raw payload of the last variant.
                    Some((self.recover_expr(inner), 1, variants))
                }
            }
            _ => None,
        }
    }

    /// A `__right__` whose payload is a *dynamic* sub-sum (`R` is
    /// structurally a sum, but the payload is not itself an injection
    /// call) → an [`Expr::EnrichedMatch`] over the recovered payload
    /// that re-injects each variant of `R` into the outer n-ary sum
    /// at the appropriate offset.
    ///
    /// Under n-ary minting, `Sum(A, R)` mints one `Sum_<N>` with
    /// `N = 1 + sum_spine_count(R)` positional variants, not a
    /// binary outer wrapping a separately-minted `R`. A dynamic
    /// payload `x : R` therefore cannot be expressed as a single
    /// `EnrichedInject` — its variants must be re-tagged into the
    /// outer's `_1`, `_2`, … positions. The recovered dispatch does
    /// that in terms of nodes the n-ary emit already supports.
    /// Returns `None` when `e` is not a `__right__` with sum-typed
    /// `R` — keeping the function a targeted fallback, not a
    /// catch-all.
    fn recover_dynamic_right(
        &mut self,
        e: &Expr<Prime>,
        synth_ty: Type<Enriched>,
    ) -> Option<Expr<Enriched>> {
        let name = single_segment_callee(call_callee(e)?)?;
        if name != "__right__" {
            return None;
        }
        let call = classify_intrinsic(name, call_args(e)?)?;
        let r_ty = type_arg_type(call.type_part.get(1)?);
        if !matches!(r_ty.as_ref(), Type::Sum { .. }) {
            return None;
        }
        let inner = value_arg(call.value_part, 0)?;
        let span = e.span();
        let inner_recovered = self.recover_expr(inner);
        let inner_variants = sum_spine_count(r_ty.as_ref());
        let outer_variants = 1 + inner_variants;
        let scrutinee_ty = convert_type::<Prime, Enriched>(r_ty.as_ref());
        // Re-inject every variant of `R` into the outer at offset 1.
        // The arm-parameter name doesn't collide with anything in
        // scope: it's bound only inside its arm body, and the body
        // immediately re-injects it. Using a fresh leading-underscore
        // name keeps the recovered tree readable and consistent
        // across arms.
        let arms: Vec<EnrichedArm<Enriched>> = (0..inner_variants)
            .map(|i| {
                let param = format!("__r{i}");
                let payload = Expr::Path {
                    occurrence: Default::default(),
                    segments: vec![PathSegment::new(param.clone(), span)],
                    meta: Meta::new(span),
                    ext: (),
                };
                let body = Expr::EnrichedInject {
                    occurrence: Default::default(),
                    payload: Box::new(payload),
                    variant: i + 1,
                    variants: outer_variants,
                    synth_ty: synth_ty.clone(),
                    meta: Meta::new(span),
                    ext: (),
                };
                EnrichedArm {
                    param,
                    body,
                    meta: Meta::new(span),
                }
            })
            .collect();
        Some(Expr::EnrichedMatch {
            occurrence: Default::default(),
            scrutinee: Box::new(inner_recovered),
            arms,
            scrutinee_ty,
            result_ty: synth_ty,
            meta: Meta::new(span),
            ext: (),
        })
    }

    // ---- pattern: sum elimination -----------------------------------

    /// A right-leaning `__either__` chain → an n-arm
    /// [`Expr::EnrichedMatch`].
    fn recover_either(&mut self, e: &Expr<Prime>) -> Option<Expr<Enriched>> {
        let span = e.span();
        // `__either__(A, R, Res, …)` pins both the scrutinee's sum
        // type (`Sum(A, R)` — same right-spine shape as the
        // injection chain that produces it) and the result type
        // (`Res`).
        let call = classify_intrinsic("__either__", call_args(e)?)?;
        let left_ty = type_arg_type(call.type_part.first()?);
        let right_ty = type_arg_type(call.type_part.get(1)?);
        let scrutinee_ty = synth_ty_from_pair(&call, SpineKind::Sum, span)?;
        let result_ty =
            convert_type::<Prime, Enriched>(type_arg_type(call.type_part.get(2)?).as_ref());
        let values = call.value_part;
        let scrutinee = value_arg(values, 0)?;
        let fl = value_arg(values, 1)?;
        let fr = value_arg(values, 2)?;

        // `__either__` is an ordinary strict call: both handler *values*
        // are evaluated before dispatch, even though only the selected
        // handler is invoked. `EnrichedMatch` makes invocation lazy, so
        // a handler with unknown effects must be lifted out first. Once lifting is
        // needed, a computed scrutinee is lifted ahead of the handlers to
        // retain the call's exact left-to-right order. Literal functions
        // and paths are immediate; proved-pure factories may run in the arm.
        let left_is_pure = self.evaluation_is_pure(fl);
        let right_is_pure = self.evaluation_is_pure(fr);
        let stages_handlers = !left_is_pure || !right_is_pure;
        let mut staged = Vec::new();
        let recovered_scrutinee = if stages_handlers {
            self.recover_or_stage_call_value(scrutinee, &mut staged)
        } else {
            self.recover_expr(scrutinee)
        };
        let fl_binding = if !left_is_pure {
            Some(self.stage_call_value(fl, &mut staged))
        } else {
            None
        };
        let fr_binding = if !right_is_pure {
            Some(self.stage_call_value(fr, &mut staged))
        } else {
            None
        };
        let mut arms = Vec::new();
        self.collect_either_arms(
            (fl, fl_binding.as_deref()),
            (fr, fr_binding.as_deref()),
            left_ty.as_ref(),
            right_ty.as_ref(),
            &mut arms,
        );
        let recovered = Expr::EnrichedMatch {
            occurrence: Default::default(),
            scrutinee: Box::new(recovered_scrutinee),
            arms,
            scrutinee_ty,
            result_ty,
            meta: Meta::new(span),
            ext: (),
        };
        Some(wrap_staged_values(staged, recovered))
    }

    /// Append the arms of one `__either__` level to `arms`. `fl`
    /// always contributes one arm; `fr` either continues the chain
    /// (when it is `.(r) { __either__(r, …) }` dispatching on its
    /// own bound `r` with handlers independent of that binder) or
    /// contributes a final arm.
    fn collect_either_arms(
        &mut self,
        (fl, fl_binding): (&Expr<Prime>, Option<&str>),
        (fr, fr_binding): (&Expr<Prime>, Option<&str>),
        left_ty: &Type<Prime>,
        right_ty: &Type<Prime>,
        arms: &mut Vec<EnrichedArm<Enriched>>,
    ) {
        let left = self.arm_from_handler(fl, fl_binding, left_ty);
        arms.push(left);
        if let Some((_, inner_fl, inner_fr)) = immediate_either_continuation(fr)
            && let Type::Sum {
                left: inner_left,
                right: inner_right,
                ..
            } = right_ty
            && !self.either_tail_is_captured(fr)
        {
            // Flattening replaces the tail with its selected payload.
            // A nested match retains the tail binder for capturing handlers
            // and keeps computed handlers inside the outer right arm.
            self.collect_either_arms(
                (inner_fl, None),
                (inner_fr, None),
                inner_left,
                inner_right,
                arms,
            );
        } else {
            let right = self.arm_from_handler(fr, fr_binding, right_ty);
            arms.push(right);
        }
    }

    fn either_tail_is_captured(&mut self, continuation: &Expr<Prime>) -> bool {
        let key = std::ptr::from_ref(continuation);
        if let Some(&captured) = self.either_tail_captures.get(&key) {
            return captured;
        }
        EitherTailCaptureScan {
            active: HashMap::new(),
            captures: &mut self.either_tail_captures,
            #[cfg(test)]
            visits: &mut self.either_tail_scan_visits,
        }
        .visit(continuation);
        self.either_tail_captures[&key]
    }

    /// One match arm from a handler expression. A literal `.(p) { … }`
    /// contributes its bound name and body directly; any other
    /// function-typed expression gets a fresh parameter and a body
    /// that applies the handler to it.
    fn arm_from_handler(
        &mut self,
        handler: &Expr<Prime>,
        binding: Option<&str>,
        payload_ty: &Type<Prime>,
    ) -> EnrichedArm<Enriched> {
        let span = handler.span();
        if let Some(binding) = binding {
            let param = self.fresh_name();
            EnrichedArm {
                body: Expr::Call {
                    source_trivia: Default::default(),
                    occurrence: Default::default(),
                    diagnostic: Default::default(),
                    callee: Box::new(enriched_local_path(binding, span)),
                    args: vec![CallArg::Value(enriched_local_path(&param, span))],
                    meta: Meta::new(span),
                    ext: (),
                },
                param,
                meta: Meta::new(span),
            }
        } else if let Some((param, body)) = as_unary_fn(handler) {
            self.locals.push(param.to_owned());
            let body = self.recover_expr(body);
            self.locals.pop();
            EnrichedArm {
                param: param.to_owned(),
                body,
                meta: Meta::new(span),
            }
        } else if matches!(payload_ty, Type::Unit { .. })
            && let Some(body) = as_nullary_fn(handler)
        {
            EnrichedArm {
                param: self.fresh_name(),
                body: self.recover_expr(body),
                meta: Meta::new(span),
            }
        } else {
            let param = self.fresh_name();
            let callee = self.recover_expr(handler);
            EnrichedArm {
                body: Expr::Call {
                    source_trivia: Default::default(),
                    occurrence: Default::default(),
                    diagnostic: Default::default(),
                    callee: Box::new(callee),
                    args: vec![CallArg::Value(enriched_local_path(&param, span))],
                    meta: Meta::new(span),
                    ext: (),
                },
                param,
                meta: Meta::new(span),
            }
        }
    }

    // ---- pattern: conditional ---------------------------------------

    /// The strict packet owns both operand evaluations. Reusing its first
    /// projection preserves the exact selected carrier without rebuilding it.
    fn recover_boolean_packet(
        &mut self,
        intrinsic: &str,
        bool_arg: &CallArg<Prime>,
        packet: &Expr<Prime>,
        span: Span,
    ) -> Expr<Enriched> {
        let result_ty = convert_type::<Prime, Enriched>(type_arg_type(bool_arg).as_ref());
        let thunk_ty = Type::synth_function(
            vec![Type::Unit {
                meta: Meta::new(span),
            }],
            result_ty.clone(),
            span,
        );
        let packet_ty =
            crate::ast::build_product_right_fold(vec![result_ty.clone(), thunk_ty], span);
        let name = self.fresh_name();
        let value = self.recover_expr(packet);
        let project = |index| Expr::EnrichedProject {
            occurrence: Default::default(),
            target: Box::new(enriched_local_path(&name, span)),
            index,
            arity: 2,
            target_ty: packet_ty.clone(),
            meta: Meta::new(span),
            ext: (),
        };
        let right = Expr::Call {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            diagnostic: Default::default(),
            callee: Box::new(project(1)),
            args: Vec::new(),
            meta: Meta::new(span),
            ext: (),
        };
        let body = short_circuit_conditional(intrinsic, project(0), right, result_ty, span);
        wrap_staged_values(vec![StagedValue { name, span, value }], body)
    }

    fn recover_short_circuit(
        &mut self,
        intrinsic: &str,
        e: &Expr<Prime>,
    ) -> Option<Expr<Enriched>> {
        let call = classify_intrinsic(intrinsic, call_args(e)?)?;
        let result_ty =
            convert_type::<Prime, Enriched>(type_arg_type(call.type_part.first()?).as_ref());
        let left = value_arg(call.value_part, 0)?;
        let right = value_arg(call.value_part, 1)?;
        let mut staged = Vec::new();
        // Even a literal's host construction belongs to this one evaluation:
        // only a bound value can be reused as both condition and exact result.
        let left = if matches!(left, Expr::Path { .. }) {
            self.recover_expr(left)
        } else {
            let name = self.stage_call_value(left, &mut staged);
            enriched_local_path(&name, left.span())
        };
        let right_binding = if self.evaluation_is_pure(right) {
            None
        } else {
            Some(self.stage_call_value(right, &mut staged))
        };
        let right = self.recover_branch_thunk(right, right_binding.as_deref());
        Some(wrap_staged_values(
            staged,
            short_circuit_conditional(intrinsic, left, right, result_ty, e.span()),
        ))
    }

    /// `__if_then_else__(B, A, c, then_thunk, else_thunk)` →
    /// [`Expr::EnrichedConditional`]. A literal `.() { body }` thunk
    /// has its wrapper stripped (`body` becomes the branch
    /// expression); a thunk whose evaluation has unknown effects is
    /// staged eagerly and then applied via
    /// `Call(bound_thunk, [])` only on the selected branch.
    fn recover_conditional(&mut self, e: &Expr<Prime>) -> Option<Expr<Enriched>> {
        let span = e.span();
        // `__if_then_else__(Bool, Res, …)` pins the branches' shared result
        // type `Res`.
        let call = classify_intrinsic("__if_then_else__", call_args(e)?)?;
        let result_ty =
            convert_type::<Prime, Enriched>(type_arg_type(call.type_part.get(1)?).as_ref());
        let values = call.value_part;
        let cond = value_arg(values, 0)?;
        let then_thunk = value_arg(values, 1)?;
        let else_thunk = value_arg(values, 2)?;
        let then_is_pure = self.evaluation_is_pure(then_thunk);
        let else_is_pure = self.evaluation_is_pure(else_thunk);
        let stages_thunks = !then_is_pure || !else_is_pure;
        let mut staged = Vec::new();
        let recovered_cond = if stages_thunks {
            self.recover_or_stage_call_value(cond, &mut staged)
        } else {
            self.recover_expr(cond)
        };
        let then_binding = if !then_is_pure {
            Some(self.stage_call_value(then_thunk, &mut staged))
        } else {
            None
        };
        let else_binding = if !else_is_pure {
            Some(self.stage_call_value(else_thunk, &mut staged))
        } else {
            None
        };
        let recovered = Expr::EnrichedConditional {
            occurrence: Default::default(),
            cond: Box::new(recovered_cond),
            then_branch: Box::new(self.recover_branch_thunk(then_thunk, then_binding.as_deref())),
            else_branch: Box::new(self.recover_branch_thunk(else_thunk, else_binding.as_deref())),
            result_ty,
            meta: Meta::new(span),
            ext: (),
        };
        Some(wrap_staged_values(staged, recovered))
    }

    /// One branch of an `__if_then_else__`. A literal `.() { body }`
    /// contributes `recover(body)` directly; any other expression `f`
    /// of type `. -> A` contributes `f()` — i.e., `Call(recover(f),
    /// [])`. Both fit the `EnrichedConditional`'s "evaluate exactly
    /// the taken side" contract under the ternary lowering.
    fn recover_branch_thunk(
        &mut self,
        thunk: &Expr<Prime>,
        binding: Option<&str>,
    ) -> Expr<Enriched> {
        if let Some(binding) = binding {
            let span = thunk.span();
            return Expr::Call {
                source_trivia: Default::default(),
                occurrence: Default::default(),
                diagnostic: Default::default(),
                callee: Box::new(enriched_local_path(binding, span)),
                args: Vec::new(),
                meta: Meta::new(span),
                ext: (),
            };
        }
        if let Some(body) = as_nullary_fn(thunk) {
            return self.recover_expr(body);
        }
        let span = thunk.span();
        Expr::Call {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            diagnostic: Default::default(),
            callee: Box::new(self.recover_expr(thunk)),
            args: Vec::new(),
            meta: Meta::new(span),
            ext: (),
        }
    }

    /// Recover one original value argument, lifting it to a fresh
    /// binding unless it is already an obviously immediate value.
    /// Used only when a later computed handler/thunk must itself be
    /// lifted before dispatch; the accumulated vector is therefore
    /// also the original call's evaluation order.
    fn recover_or_stage_call_value(
        &mut self,
        value: &Expr<Prime>,
        staged: &mut Vec<StagedValue>,
    ) -> Expr<Enriched> {
        if expr_is_immediate_value(value) {
            self.recover_expr(value)
        } else {
            let name = self.stage_call_value(value, staged);
            enriched_local_path(&name, value.span())
        }
    }

    /// Lift a computed call argument and return its fresh binding name.
    fn stage_call_value(&mut self, value: &Expr<Prime>, staged: &mut Vec<StagedValue>) -> String {
        let name = self.fresh_name();
        staged.push(StagedValue {
            name: name.clone(),
            span: value.span(),
            value: self.recover_expr(value),
        });
        name
    }

    fn evaluation_is_pure(&self, expression: &Expr<Prime>) -> bool {
        crate::pass::purity::evaluation_is_pure(expression, |path| {
            !path
                .first()
                .is_some_and(|head| self.locals.iter().any(|name| name == head.as_str()))
                && self.ctx.pure_functions.contains(path)
        })
    }
}

fn short_circuit_conditional(
    intrinsic: &str,
    left: Expr<Enriched>,
    right: Expr<Enriched>,
    result_ty: Type<Enriched>,
    span: Span,
) -> Expr<Enriched> {
    let (then_branch, else_branch) = match intrinsic {
        "__and__" => (right, left.clone()),
        "__or__" => (left.clone(), right),
        _ => unreachable!("short-circuit recovery accepts only Boolean intrinsics"),
    };
    Expr::EnrichedConditional {
        occurrence: Default::default(),
        cond: Box::new(left),
        then_branch: Box::new(then_branch),
        else_branch: Box::new(else_branch),
        result_ty,
        meta: Meta::new(span),
        ext: (),
    }
}

/// Function literals and paths are already callable values: evaluating them
/// cannot run a handler factory. Keeping them direct avoids manufacturing a
/// binding for the common surface-lowered `match` / `if` shape.
fn handler_is_immediate_value(value: &Expr<Prime>) -> bool {
    matches!(value, Expr::FnExpr { .. } | Expr::Path { .. })
}

/// Values whose evaluation is observably inert. When a later call operand is
/// staged, these may remain in the recovered dispatch without changing the
/// relative order of any effectful computation.
fn expr_is_immediate_value(value: &Expr<Prime>) -> bool {
    matches!(
        value,
        Expr::Path { .. }
            | Expr::FnExpr { .. }
            | Expr::Unit { .. }
            | Expr::StrLit { .. }
            | Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
    )
}

fn enriched_local_path(name: &str, span: Span) -> Expr<Enriched> {
    Expr::Path {
        occurrence: Default::default(),
        segments: vec![PathSegment::new(name.to_owned(), span)],
        meta: Meta::new(span),
        ext: (),
    }
}

/// Wrap a recovered dispatch in the staged operands' source-call order. The
/// reverse fold makes the first argument the outermost (and therefore first
/// evaluated) binding.
fn wrap_staged_values(staged: Vec<StagedValue>, body: Expr<Enriched>) -> Expr<Enriched> {
    staged
        .into_iter()
        .rev()
        .fold(body, |body, staged| Expr::Let {
            occurrence: Default::default(),
            name: staged.name,
            name_span: staged.span,
            ty: None,
            pattern: (),
            value: Box::new(staged.value),
            body: Box::new(body),
            meta: Meta::new(staged.span),
        })
}

// ---- expression-shape helpers ---------------------------------------

type TupleTailFlattenResult = Result<Expr<Enriched>, (Box<Expr<Enriched>>, Box<Expr<Enriched>>)>;

/// Flatten a single-use tuple tail that statement-spine
/// canonicalization lifted into a surrounding `let`.
///
/// `let tail = Tuple([b, c]); Tuple([a, tail])` becomes
/// `Tuple([a, b, c])` when every item before `tail` is an immediate
/// pure value and contains no other free use of the binding. The
/// bound tuple type must equal the outer explicit-product suffix, and
/// both item counts must match their right-spine widths; opaque alias
/// suffixes therefore remain bound. The tuple RHS originally evaluates
/// before the outer tuple, but moving it after pure atoms cannot
/// reorder an observable effect. The bound path is the only use
/// removed, so the rewrite neither duplicates work nor changes
/// capture. When the consumer is the next let-bound tuple rather than
/// the terminal tuple, the same proof merges into that RHS and repeats
/// down the statement spine.
fn flatten_bound_tuple_tail(
    name: &str,
    value: Box<Expr<Enriched>>,
    body: Box<Expr<Enriched>>,
) -> TupleTailFlattenResult {
    if can_merge_bound_tuple_tail(name, value.as_ref(), body.as_ref()) {
        return Ok(merge_bound_tuple_tail(value, body));
    }

    let can_merge_into_next_binding = match (value.as_ref(), body.as_ref()) {
        (
            Expr::EnrichedTuple { .. },
            Expr::Let {
                name: next_name,
                value: next_value,
                body: next_body,
                ..
            },
        ) => {
            can_merge_bound_tuple_tail(name, value.as_ref(), next_value)
                && !has_free_value_ref(next_body, name, next_name == name)
        }
        _ => false,
    };
    if !can_merge_into_next_binding {
        return Err((value, body));
    }

    let Expr::Let {
        occurrence: _,
        name: next_name,
        name_span,
        ty,
        pattern,
        value: next_value,
        body: next_body,
        meta,
    } = *body
    else {
        unreachable!("next tuple binding shape checked above")
    };
    let next_value = merge_bound_tuple_tail(value, next_value);
    Ok(flatten_tuple_let_spine(Expr::Let {
        occurrence: Default::default(),
        name: next_name,
        name_span,
        ty,
        pattern,
        value: Box::new(next_value),
        body: next_body,
        meta,
    }))
}

fn flatten_tuple_let_spine(e: Expr<Enriched>) -> Expr<Enriched> {
    let Expr::Let {
        occurrence: _,
        name,
        name_span,
        ty,
        pattern,
        value,
        body,
        meta,
    } = e
    else {
        return e;
    };
    match flatten_bound_tuple_tail(&name, value, body) {
        Ok(flattened) => flattened,
        Err((value, body)) => Expr::Let {
            occurrence: Default::default(),
            name,
            name_span,
            ty,
            pattern,
            value,
            body,
            meta,
        },
    }
}

fn can_merge_bound_tuple_tail(name: &str, value: &Expr<Enriched>, body: &Expr<Enriched>) -> bool {
    match (value, body) {
        (
            Expr::EnrichedTuple {
                items: tail_items,
                synth_ty: tail_ty,
                ..
            },
            Expr::EnrichedTuple {
                items,
                synth_ty: outer_ty,
                ..
            },
        ) if matches!(tail_ty, Type::Product { .. })
            && matches!(outer_ty, Type::Product { .. }) =>
        {
            items.split_last().is_some_and(|(tail, prefix)| {
                let tail_arity = Type::right_spine_product(tail_ty).len();
                let outer_arity = Type::right_spine_product(outer_ty).len();
                is_local_path(tail, name)
                    && tail_items.len() == tail_arity
                    && prefix.len() + tail_items.len() == outer_arity
                    && explicit_product_suffix(outer_ty, prefix.len())
                        .is_some_and(|suffix| structural_type_equal(suffix, tail_ty))
                    && prefix.iter().all(is_immediate_pure_value)
                    && prefix
                        .iter()
                        .all(|item| !has_free_value_ref(item, name, false))
            })
        }
        _ => false,
    }
}

fn merge_bound_tuple_tail(value: Box<Expr<Enriched>>, body: Box<Expr<Enriched>>) -> Expr<Enriched> {
    let Expr::EnrichedTuple {
        items: tail_items, ..
    } = *value
    else {
        unreachable!("tuple-tail flattening shape checked above")
    };
    let Expr::EnrichedTuple {
        occurrence: _,
        mut items,
        synth_ty,
        meta,
        ext,
    } = *body
    else {
        unreachable!("tuple-tail flattening body checked above")
    };
    items.pop();
    items.extend(tail_items);
    Expr::EnrichedTuple {
        occurrence: Default::default(),
        items,
        synth_ty,
        meta,
        ext,
    }
}

fn is_local_path(e: &Expr<Enriched>, name: &str) -> bool {
    matches!(e, Expr::Path { segments, .. } if segments.len() == 1 && segments[0].name == name)
}

fn is_immediate_pure_value(e: &Expr<Enriched>) -> bool {
    matches!(
        e,
        Expr::Path { .. }
            | Expr::Unit { .. }
            | Expr::StrLit { .. }
            | Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::FnExpr { .. }
    )
}

fn explicit_product_suffix(
    mut ty: &Type<Enriched>,
    prefix_arity: usize,
) -> Option<&Type<Enriched>> {
    for _ in 0..prefix_arity {
        let Type::Product { right, .. } = ty else {
            return None;
        };
        ty = right;
    }
    Some(ty)
}

fn structural_type_equal(a: &Type<Enriched>, b: &Type<Enriched>) -> bool {
    match (a, b) {
        (
            Type::Path {
                segments: a_segments,
                args: a_args,
                ..
            },
            Type::Path {
                segments: b_segments,
                args: b_args,
                ..
            },
        ) => {
            a_segments.len() == b_segments.len()
                && a_segments
                    .iter()
                    .zip(b_segments)
                    .all(|(a, b)| a.name == b.name)
                && a_args.len() == b_args.len()
                && a_args
                    .iter()
                    .zip(b_args)
                    .all(|(a, b)| structural_type_equal(a, b))
        }
        (Type::Unit { .. }, Type::Unit { .. }) | (Type::Bottom { .. }, Type::Bottom { .. }) => true,
        (
            Type::Function {
                param: a_param,
                ret: a_ret,
                ..
            },
            Type::Function {
                param: b_param,
                ret: b_ret,
                ..
            },
        ) => structural_type_equal(a_param, b_param) && structural_type_equal(a_ret, b_ret),
        (
            Type::Product {
                left: a_left,
                right: a_right,
                ..
            },
            Type::Product {
                left: b_left,
                right: b_right,
                ..
            },
        )
        | (
            Type::Sum {
                left: a_left,
                right: a_right,
                ..
            },
            Type::Sum {
                left: b_left,
                right: b_right,
                ..
            },
        ) => structural_type_equal(a_left, b_left) && structural_type_equal(a_right, b_right),
        (
            Type::Forall {
                param: a_param,
                body: a_body,
                ..
            },
            Type::Forall {
                param: b_param,
                body: b_body,
                ..
            },
        ) => a_param.name == b_param.name && structural_type_equal(a_body, b_body),
        _ => false,
    }
}

fn has_free_value_ref(e: &Expr<Enriched>, name: &str, shadowed: bool) -> bool {
    match e {
        crate::ast::Expr::BlockCall { ext, .. } => match *ext {},
        Expr::Path { segments, .. } => !shadowed && segments.len() == 1 && segments[0].name == name,
        Expr::Call { callee, args, .. } => {
            has_free_value_ref(callee, name, shadowed)
                || args.iter().any(|arg| match arg {
                    CallArg::Value(value) => has_free_value_ref(value, name, shadowed),
                    CallArg::Type(_) => false,
                })
        }
        Expr::FnExpr { sig, body, .. } => {
            let shadows = sig.params.iter().any(|param| {
                matches!(param, crate::ast::SignatureParam::Value(param) if param.name == name)
            });
            has_free_value_ref(body, name, shadowed || shadows)
        }
        Expr::Let {
            name: binder,
            value,
            body,
            ..
        } => {
            has_free_value_ref(value, name, shadowed)
                || has_free_value_ref(body, name, shadowed || binder == name)
        }
        Expr::Seq { value, body, .. } => {
            has_free_value_ref(value, name, shadowed) || has_free_value_ref(body, name, shadowed)
        }
        Expr::EnrichedTuple { items, .. } => items
            .iter()
            .any(|item| has_free_value_ref(item, name, shadowed)),
        Expr::EnrichedProject { target, .. } | Expr::EnrichedFieldGet { target, .. } => {
            has_free_value_ref(target, name, shadowed)
        }
        Expr::EnrichedInject { payload, .. } => has_free_value_ref(payload, name, shadowed),
        Expr::EnrichedMatch {
            scrutinee, arms, ..
        } => {
            has_free_value_ref(scrutinee, name, shadowed)
                || arms
                    .iter()
                    .any(|arm| has_free_value_ref(&arm.body, name, shadowed || arm.param == name))
        }
        Expr::EnrichedConditional {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            has_free_value_ref(cond, name, shadowed)
                || has_free_value_ref(then_branch, name, shadowed)
                || has_free_value_ref(else_branch, name, shadowed)
        }
        Expr::Unit { .. }
        | Expr::StrLit { .. }
        | Expr::IntLit { .. }
        | Expr::FloatLit { .. }
        | Expr::BoolLit { .. } => false,
        Expr::Tuple { ext, .. }
        | Expr::FnPlaceholder { ext, .. }
        | Expr::RecOrder { ext, .. }
        | Expr::RecQuote { ext, .. }
        | Expr::UserMacro { ext, .. }
        | Expr::ComptimeLiteral { ext, .. }
        | Expr::Ufcs { ext, .. }
        | Expr::OpChain { ext, .. }
        | Expr::RecCall { ext, .. }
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

/// The callee of an `Expr::Call`, or `None` for any other shape.
fn call_callee(e: &Expr<Prime>) -> Option<&Expr<Prime>> {
    match e {
        Expr::Call { callee, .. } => Some(callee),
        _ => None,
    }
}

/// The argument list of an `Expr::Call`, or `None` for any other shape.
fn call_args(e: &Expr<Prime>) -> Option<&[CallArg<Prime>]> {
    match e {
        Expr::Call { args, .. } => Some(args),
        _ => None,
    }
}

/// The single path segment of a `callee` that is a one-segment
/// `Expr::Path` — the shape every intrinsic callee has.
fn single_segment_callee(callee: &Expr<Prime>) -> Option<&str> {
    match callee {
        Expr::Path { segments, .. } if segments.len() == 1 => Some(segments[0].as_str()),
        _ => None,
    }
}

/// `(type_arity, value_arity)` of a recoverable intrinsic — the
/// scheme shapes mirror `backends::js::emit::Intrinsic`. `__absurd__` is
/// deliberately absent: it has no enriched structural form, so it is
/// not a recovery target.
fn intrinsic_arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "__pair__" => (2, 2),
        "__fst__" | "__snd__" => (2, 1),
        "__left__" | "__right__" => (2, 1),
        "__either__" => (3, 3),
        "__if_then_else__" => (2, 3),
        "__and__" | "__or__" => (1, 2),
        _ => return None,
    })
}

/// Validated intrinsic type arguments and its public product components.
struct IntrinsicCall<'a> {
    type_part: &'a [CallArg<Prime>],
    value_part: [Option<&'a Expr<Prime>>; 3],
}

fn classify_intrinsic<'a>(name: &str, args: &'a [CallArg<Prime>]) -> Option<IntrinsicCall<'a>> {
    let (type_arity, value_arity) = intrinsic_arity(name)?;
    let type_count = args
        .iter()
        .take_while(|arg| matches!(arg, CallArg::Type(_)))
        .count();
    if type_count != 0 && type_count != type_arity {
        return None;
    }
    let (type_part, value_args) = args.split_at(type_count);
    let value_part = if let [CallArg::Value(packet)] = value_args {
        let mut values = [None; 3];
        let mut tail = packet;
        for slot in values.iter_mut().take(value_arity - 1) {
            let (first, rest) = intrinsic_pair_components(tail)?;
            *slot = Some(first);
            tail = rest;
        }
        values[value_arity - 1] = Some(tail);
        values
    } else {
        if value_args.len() != value_arity {
            return None;
        }
        let mut values = [None; 3];
        for (slot, arg) in values.iter_mut().zip(value_args) {
            let CallArg::Value(value) = arg else {
                return None;
            };
            *slot = Some(value);
        }
        values
    };
    Some(IntrinsicCall {
        type_part,
        value_part,
    })
}

/// Read only the pair boundary being consumed. A product inside either
/// component remains a whole component, even when its type is generic.
fn intrinsic_pair_components(mut packet: &Expr<Prime>) -> Option<(&Expr<Prime>, &Expr<Prime>)> {
    loop {
        if single_segment_callee(call_callee(packet)?)? != "__pair__" {
            return None;
        }
        match call_args(packet)? {
            [
                CallArg::Type(_),
                CallArg::Type(_),
                CallArg::Value(first),
                CallArg::Value(rest),
            ] => {
                return Some((first, rest));
            }
            [CallArg::Type(_), CallArg::Type(_), CallArg::Value(inner)] => packet = inner,
            _ => return None,
        }
    }
}

fn type_arg_type(arg: &CallArg<Prime>) -> Cow<'_, Type<Prime>> {
    match arg {
        CallArg::Type(t) => Cow::Borrowed(t),
        CallArg::Value(_) => unreachable!("a checked intrinsic type slot contains a value operand"),
    }
}

fn value_arg(value_part: [Option<&Expr<Prime>>; 3], i: usize) -> Option<&Expr<Prime>> {
    value_part.get(i).copied().flatten()
}

/// A literal `.(p) { body }` — exactly one value parameter, no type
/// parameters — as `(param_name, body)`.
fn as_unary_fn(e: &Expr<Prime>) -> Option<(&str, &Expr<Prime>)> {
    if let Expr::FnExpr { sig, body, .. } = e
        && sig.groups.len() == 1
        && sig.params.len() == 1
        && let crate::ast::SignatureParam::Value(p) = &sig.params[0]
    {
        return Some((p.name.as_str(), body));
    }
    None
}

/// An empty group consumes a Unit argument even though it adds no
/// parameter. Entering the body requires exactly one such group.
fn as_nullary_fn(e: &Expr<Prime>) -> Option<&Expr<Prime>> {
    match e {
        Expr::FnExpr { sig, body, .. } if sig.groups.len() == 1 && sig.params.is_empty() => {
            Some(body)
        }
        _ => None,
    }
}

fn immediate_either_continuation(
    handler: &Expr<Prime>,
) -> Option<(&str, &Expr<Prime>, &Expr<Prime>)> {
    let (param, body) = as_unary_fn(handler)?;
    let (left, right) = either_chain_args(body, param)?;
    (handler_is_immediate_value(left) && handler_is_immediate_value(right))
        .then_some((param, left, right))
}

/// One lexical walk marks uses of every candidate tail in this subtree.
/// The candidate's own dispatch scrutinee is the use flattening consumes.
/// All other occurrences count when that tail is the nearest value binder.
struct EitherTailCaptureScan<'expr, 'cache> {
    active: HashMap<&'expr str, *const Expr<Prime>>,
    captures: &'cache mut HashMap<*const Expr<Prime>, bool>,
    #[cfg(test)]
    visits: &'cache mut usize,
}

impl<'expr> EitherTailCaptureScan<'expr, '_> {
    fn visit(&mut self, expr: &'expr Expr<Prime>) {
        #[cfg(test)]
        {
            *self.visits += 1;
        }
        match expr {
            Expr::Path { segments, .. } => {
                if let [segment] = segments.as_slice()
                    && let Some(key) = self.active.get(segment.as_str())
                {
                    self.captures.insert(*key, true);
                }
            }
            Expr::Call { callee, args, .. } => {
                self.visit(callee);
                for arg in args {
                    if let CallArg::Value(value) = arg {
                        self.visit(value);
                    }
                }
            }
            Expr::FnExpr { sig, body, .. } => {
                if let Some((param, left, right)) = immediate_either_continuation(expr) {
                    let key = std::ptr::from_ref(expr);
                    self.captures.insert(key, false);
                    let previous = self.active.insert(param, key);
                    self.visit(left);
                    self.visit(right);
                    self.active.remove(param);
                    self.active.extend(previous.map(|key| (param, key)));
                } else {
                    let shadowed: Vec<_> = sig
                        .value_param_names()
                        .filter_map(|name| self.active.remove_entry(name))
                        .collect();
                    self.visit(body);
                    self.active.extend(shadowed);
                }
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.visit(value);
                let shadowed = self.active.remove_entry(name.as_str());
                self.visit(body);
                self.active.extend(shadowed);
            }
            Expr::Seq { value, body, .. } => {
                self.visit(value);
                self.visit(body);
            }
            Expr::Unit { .. }
            | Expr::StrLit { .. }
            | Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. } => {}
            Expr::BlockCall { ext, .. }
            | Expr::Tuple { ext, .. }
            | Expr::FnPlaceholder { ext, .. }
            | Expr::RecOrder { ext, .. }
            | Expr::RecQuote { ext, .. }
            | Expr::UserMacro { ext, .. }
            | Expr::ComptimeLiteral { ext, .. }
            | Expr::Ufcs { ext, .. }
            | Expr::OpChain { ext, .. }
            | Expr::RecCall { ext, .. }
            | Expr::EnrichedTuple { ext, .. }
            | Expr::EnrichedProject { ext, .. }
            | Expr::EnrichedFieldGet { ext, .. }
            | Expr::EnrichedInject { ext, .. }
            | Expr::EnrichedMatch { ext, .. }
            | Expr::EnrichedConditional { ext, .. }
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
}

/// If `body` is `__either__(scrutinee, fl, fr)` whose scrutinee is
/// exactly the path `param`, return `(fl, fr)` — the inner level's
/// handlers. This is the test for "the `__either__` chain continues".
fn either_chain_args<'a>(
    body: &'a Expr<Prime>,
    param: &str,
) -> Option<(&'a Expr<Prime>, &'a Expr<Prime>)> {
    if single_segment_callee(call_callee(body)?)? != "__either__" {
        return None;
    }
    let values = classify_intrinsic("__either__", call_args(body)?)?.value_part;
    let scrutinee = value_arg(values, 0)?;
    let scrutinee_is_param = matches!(
        scrutinee,
        Expr::Path { segments, .. } if segments.len() == 1 && segments[0] == param
    );
    if !scrutinee_is_param {
        return None;
    }
    Some((value_arg(values, 1)?, value_arg(values, 2)?))
}

/// The number of slots in a product type, walking the `&`
/// right-spine. Nominal types and aliases are opaque (count 1)
/// because the structural canonicalization the Rust backend does
/// likewise treats them as one positional slot — never unfolding a
/// nominal mid-spine. Atomic / function / Unit / Bottom likewise
/// count 1.
fn product_spine_count(t: &Type<Prime>) -> usize {
    match t {
        Type::Product { right, .. } => 1 + product_spine_count(right),
        _ => 1,
    }
}

/// The number of variants in a sum type, walking the `|`
/// right-spine. As with [`product_spine_count`], nominal types and
/// aliases are opaque.
fn sum_spine_count(t: &Type<Prime>) -> usize {
    match t {
        Type::Sum { right, .. } => 1 + sum_spine_count(right),
        _ => 1,
    }
}

/// Build the structural Type the enriched node inhabits, from the
/// recovered intrinsic call's `A, R` type args:
///
/// - `__pair__` / `__fst__` / `__snd__` → `Product(A, R)`
/// - `__left__` / `__right__` → `Sum(A, R)`
fn synth_ty_from_pair(
    call: &IntrinsicCall<'_>,
    kind: SpineKind,
    span: Span,
) -> Option<Type<Enriched>> {
    let a = type_arg_type(call.type_part.first()?);
    let r = type_arg_type(call.type_part.get(1)?);
    let meta = Meta::new(span);
    let left = Box::new(convert_type::<Prime, Enriched>(a.as_ref()));
    let right = Box::new(convert_type::<Prime, Enriched>(r.as_ref()));
    Some(match kind {
        SpineKind::Product => Type::Product { left, right, meta },
        SpineKind::Sum => Type::Sum { left, right, meta },
    })
}

#[derive(Clone, Copy)]
enum SpineKind {
    Product,
    Sum,
}

// ---- container rebrand helpers (no expression bodies) ---------------

// The tests drive the full pipeline (parse → desugar → label_elab →
// resolve → typecheck → substitute) to obtain the actual
// `Package<Prime>` `kio build` would feed to recovery, then recover
// it and inspect the enriched AST. That route is only available
// under the `full` feature.
#[cfg(all(test, feature = "surface"))]
mod tests {
    use super::*;
    use crate::ast::{CallArg, Item};
    use crate::pass::full::FullPipeline;
    use crate::pass::parser::{parse, parse_module_file, parse_package_file};
    use crate::pass::resolve::PackageFileEntry;
    use crate::pass::typecheck_full::check_package;
    use crate::pipeline::Pipeline;
    use std::path::{Path, PathBuf};

    /// Derive the on-disk file path for a module from its declared
    /// `mod a/b;` path: `a/b.kio`. Per `specs/package.md`
    /// § Module-name rules, the declared segments equal the file's
    /// path relative to the package root, with `.kio` stripped — the
    /// package name is not prepended.
    fn module_file_path(module_path: &str) -> PathBuf {
        let segs: Vec<&str> = module_path.split('/').collect();
        let mut path = PathBuf::new();
        for seg in &segs[..segs.len().saturating_sub(1)] {
            path.push(seg);
        }
        let stem = segs.last().copied().unwrap_or("module");
        path.push(format!("{stem}.kio"));
        path
    }

    fn macro_support_entries() -> Vec<(PathBuf, crate::ast::Module<crate::ast::Surface>)> {
        [
            (
                "testapi.kio",
                include_str!("../../../test-data/poc/macros/workdir/src/testapi.kio"),
            ),
            (
                "macro_util.kio",
                include_str!("../../../test-data/poc/macros/workdir/src/macro_util.kio"),
            ),
            (
                "spine_macros.kio",
                include_str!("../../../test-data/poc/macros/workdir/src/spine_macros.kio"),
            ),
            (
                "match.kio",
                include_str!("../../../test-data/poc/macros/workdir/src/match.kio"),
            ),
            (
                "control.kio",
                include_str!("../../../test-data/poc/macros/workdir/src/control.kio"),
            ),
            (
                "types.kio",
                include_str!("../../../test-data/poc/macros/workdir/src/types.kio"),
            ),
        ]
        .into_iter()
        .map(|(path, source)| {
            let module = parse_module_file(source).expect("parse support").module;
            (PathBuf::from(path), module)
        })
        .collect()
    }

    /// Drive the full pipeline on `src` (plus an optional package
    /// file body) and recover the named module to `Enriched`.
    fn recover_one(
        module_path: &str,
        src: &str,
        package_file_src: Option<&str>,
    ) -> Module<Enriched> {
        let parsed = parse(src).expect("parse");
        let package_file = package_file_src.map(|s| {
            parse_package_file(&format!("pkg pkg;\n{s}"), None).expect("parse package file")
        });
        let mut parsed_modules = vec![(module_file_path(module_path), parsed)];
        parsed_modules.extend(macro_support_entries());
        let (lowered_modules, lowered_package_file) =
            FullPipeline::lower_package(parsed_modules, package_file).expect("lower_package");
        let package_file_entry = lowered_package_file.map(|e| PackageFileEntry {
            file_path: PathBuf::from("x.pkg.kio"),
            package_name: "x".to_owned(),
            package_file: e,
        });
        let package = Package::build(Path::new(""), lowered_modules, package_file_entry)
            .expect("Package::build");
        package.resolve_imports().expect("resolve_imports");
        package
            .check_in_body_resolution()
            .expect("check_in_body_resolution");
        let prime = check_package(&package).expect("check_package");
        let recovered = recover_package(&prime);
        recovered
            .module(module_path)
            .expect("module present")
            .module
            .clone()
    }

    /// The body of the first `fn` named `name` in a recovered module.
    fn fn_body<'m>(module: &'m Module<Enriched>, name: &str) -> &'m Expr<Enriched> {
        module
            .items
            .iter()
            .find_map(|it| match it {
                Item::FnDef(d) if d.name == name => Some(&d.body),
                _ => None,
            })
            .unwrap_or_else(|| panic!("fn `{name}` not found"))
    }

    /// Strip any leading `Let` wrappers off `e` and return the inner
    /// expression. The match elaboration `let`-binds each clause
    /// expression at the outer scope before the decision tree, so
    /// tests targeting the dispatch shape walk through the binding
    /// chain.
    fn strip_lets(mut e: &Expr<Enriched>) -> &Expr<Enriched> {
        while let Expr::Let { body, .. } = e {
            e = body;
        }
        e
    }

    type LeadingBinding<'a> = (&'a str, &'a Expr<Enriched>);

    fn local_path(name: &str) -> Expr<Enriched> {
        let span = Span::new(0, 0);
        Expr::Path {
            occurrence: Default::default(),
            segments: vec![PathSegment::new(name.to_owned(), span)],
            meta: Meta::new(span),
            ext: (),
        }
    }

    fn effect_call(name: &str) -> Expr<Enriched> {
        let span = Span::new(0, 0);
        Expr::Call {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            diagnostic: Default::default(),
            callee: Box::new(local_path(name)),
            args: Vec::new(),
            meta: Meta::new(span),
            ext: (),
        }
    }

    fn direct_call_name(e: &Expr<Enriched>) -> Option<&str> {
        let Expr::Call { callee, .. } = e else {
            return None;
        };
        let Expr::Path { segments, .. } = callee.as_ref() else {
            return None;
        };
        let [segment] = segments.as_slice() else {
            return None;
        };
        Some(segment.as_str())
    }

    fn named_type(name: &str) -> Type<Enriched> {
        Type::Path {
            segments: vec![PathSegment::new(name.to_owned(), Span::new(0, 0))],
            args: Vec::new(),
            meta: Meta::new(Span::new(0, 0)),
        }
    }

    fn product_type(names: &[&str]) -> Type<Enriched> {
        let (last, prefix) = names
            .split_last()
            .expect("test product type has at least one slot");
        prefix
            .iter()
            .rev()
            .fold(named_type(last), |right, left| Type::Product {
                left: Box::new(named_type(left)),
                right: Box::new(right),
                meta: Meta::new(Span::new(0, 0)),
            })
    }

    fn enriched_tuple(items: Vec<Expr<Enriched>>, synth_ty: Type<Enriched>) -> Expr<Enriched> {
        let span = Span::new(0, 0);
        Expr::EnrichedTuple {
            occurrence: Default::default(),
            items,
            synth_ty,
            meta: Meta::new(span),
            ext: (),
        }
    }

    fn leading_let_spine<'a>(
        mut e: &'a Expr<Enriched>,
    ) -> (Vec<LeadingBinding<'a>>, &'a Expr<Enriched>) {
        let mut bindings = Vec::new();
        while let Expr::Let {
            name, value, body, ..
        } = e
        {
            bindings.push((name.as_str(), value.as_ref()));
            e = body.as_ref();
        }
        (bindings, e)
    }

    fn resolve_bound_value<'a>(
        mut e: &'a Expr<Enriched>,
        bindings: &[LeadingBinding<'a>],
        mut before: usize,
    ) -> (Option<usize>, &'a Expr<Enriched>) {
        let mut resolved = None;
        while let Expr::Path { segments, .. } = e {
            let [segment] = segments.as_slice() else {
                break;
            };
            let Some(index) = bindings[..before]
                .iter()
                .rposition(|(name, _)| *name == segment.name)
            else {
                break;
            };
            resolved = Some(index);
            e = bindings[index].1;
            before = index;
        }
        (resolved, e)
    }

    #[test]
    fn constructor_oracle_follows_only_earlier_lexical_aliases() {
        let first = effect_call("first");
        let later = effect_call("later");
        let value = local_path("value");
        let alias = local_path("alias");
        let bindings = [("value", &first), ("alias", &value), ("value", &later)];
        let (index, resolved) = resolve_bound_value(&alias, &bindings, bindings.len());
        assert_eq!(index, Some(0));
        assert_eq!(direct_call_name(resolved), Some("first"));
        let (index, resolved) = resolve_bound_value(&value, &bindings, bindings.len());
        assert_eq!(index, Some(2));
        assert_eq!(direct_call_name(resolved), Some("later"));

        let a = local_path("a");
        let b = local_path("b");
        let forward = [("a", &b), ("b", &a)];
        let (index, resolved) = resolve_bound_value(&a, &forward, forward.len());
        assert_eq!(index, Some(0));
        assert_eq!(resolved, &b, "a forward spelling cannot become a cycle");
        let free = local_path("free");
        assert_eq!(
            resolve_bound_value(&free, &bindings, bindings.len()),
            (None, &free)
        );
        let mut qualified = local_path("value");
        let Expr::Path { segments, .. } = &mut qualified else {
            unreachable!()
        };
        segments.insert(0, PathSegment::new("module".to_owned(), Span::new(0, 0)));
        assert_eq!(
            resolve_bound_value(&qualified, &bindings, bindings.len()),
            (None, &qualified)
        );
    }

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    enum EvaluationPosition {
        Binding(usize),
        TupleSlot(usize),
    }

    fn constructor_slot<'a>(
        slot: &'a Expr<Enriched>,
        bindings: &[LeadingBinding<'a>],
        expected_newtype: &str,
        slot_index: usize,
    ) -> (
        EvaluationPosition,
        Option<EvaluationPosition>,
        &'a Expr<Enriched>,
    ) {
        let (constructor_index, constructor) = resolve_bound_value(slot, bindings, bindings.len());
        // Leading lets run before the terminal tuple; inline slots run left to right.
        let constructor_position = constructor_index
            .map(EvaluationPosition::Binding)
            .unwrap_or(EvaluationPosition::TupleSlot(slot_index));
        let Expr::Call { callee, args, .. } = constructor else {
            panic!("{expected_newtype}: expected constructor Call, got {constructor:?}");
        };
        assert!(
            matches!(callee.as_ref(), Expr::Path { segments, .. }
                if segments.len() == 2
                    && segments[0].name == expected_newtype
                    && segments[1].name == "mk"),
            "{expected_newtype}: constructor callee: {callee:?}"
        );
        let mut value_args = args.iter().filter_map(|arg| match arg {
            CallArg::Value(value) => Some(value),
            CallArg::Type(_) => None,
        });
        let payload = value_args
            .next()
            .unwrap_or_else(|| panic!("{expected_newtype}: constructor has no value payload"));
        assert!(
            value_args.next().is_none(),
            "{expected_newtype}: constructor has more than one value payload: {args:?}"
        );
        let (payload_index, payload) = resolve_bound_value(
            payload,
            bindings,
            constructor_index.unwrap_or(bindings.len()),
        );
        (
            constructor_position,
            payload_index.map(EvaluationPosition::Binding),
            payload,
        )
    }

    /// Count every node in `e` for which `pred` holds, walking the
    /// whole enriched subtree.
    fn count(e: &Expr<Enriched>, pred: &dyn Fn(&Expr<Enriched>) -> bool) -> usize {
        let here = usize::from(pred(e));
        let children: usize = match e {
            Expr::Call { callee, args, .. } => {
                count(callee, pred)
                    + args
                        .iter()
                        .map(|a| match a {
                            CallArg::Value(v) => count(v, pred),
                            CallArg::Type(_) => 0,
                        })
                        .sum::<usize>()
            }
            Expr::FnExpr { body, .. } => count(body, pred),
            Expr::Let { value, body, .. } | Expr::Seq { value, body, .. } => {
                count(value, pred) + count(body, pred)
            }
            Expr::EnrichedTuple { items, .. } => items.iter().map(|i| count(i, pred)).sum(),
            Expr::EnrichedProject { target, .. } | Expr::EnrichedFieldGet { target, .. } => {
                count(target, pred)
            }
            Expr::EnrichedInject { payload, .. } => count(payload, pred),
            Expr::EnrichedMatch {
                scrutinee, arms, ..
            } => count(scrutinee, pred) + arms.iter().map(|a| count(&a.body, pred)).sum::<usize>(),
            Expr::EnrichedConditional {
                cond,
                then_branch,
                else_branch,
                ..
            } => count(cond, pred) + count(then_branch, pred) + count(else_branch, pred),
            _ => 0,
        };
        here + children
    }

    #[test]
    fn bound_tuple_tail_flattens_without_reordering_tail_effects() {
        let value = enriched_tuple(
            vec![effect_call("second"), effect_call("third")],
            product_type(&["B", "C"]),
        );
        let body = enriched_tuple(
            vec![
                Expr::Unit {
                    source_trivia: Default::default(),
                    occurrence: Default::default(),
                    meta: Meta::new(Span::new(0, 0)),
                },
                local_path("tail"),
            ],
            product_type(&["A", "B", "C"]),
        );
        let flattened = flatten_bound_tuple_tail("tail", Box::new(value), Box::new(body))
            .expect("pure prefix permits tuple-tail flattening");
        let Expr::EnrichedTuple { items, .. } = flattened else {
            panic!("expected flattened tuple");
        };
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[0], Expr::Unit { .. }));
        for (item, expected) in items[1..].iter().zip(["second", "third"]) {
            assert!(
                matches!(item, Expr::Call { callee, .. }
                    if matches!(callee.as_ref(), Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0].name == expected)),
                "tail effects remain in order: {item:?}"
            );
        }
    }

    #[test]
    fn bound_tuple_tail_stays_bound_across_effect_or_another_use() {
        let tail = || {
            enriched_tuple(
                vec![effect_call("second"), effect_call("third")],
                product_type(&["B", "C"]),
            )
        };
        let effectful_prefix = enriched_tuple(
            vec![effect_call("first"), local_path("tail")],
            product_type(&["A", "B", "C"]),
        );
        assert!(
            flatten_bound_tuple_tail("tail", Box::new(tail()), Box::new(effectful_prefix)).is_err()
        );

        let repeated_use = enriched_tuple(
            vec![local_path("tail"), local_path("tail")],
            product_type(&["A", "B", "C"]),
        );
        assert!(
            flatten_bound_tuple_tail("tail", Box::new(tail()), Box::new(repeated_use)).is_err()
        );
    }

    #[test]
    fn bound_tuple_tail_does_not_flatten_across_opaque_or_mismatched_suffix() {
        let tail = || {
            enriched_tuple(
                vec![effect_call("second"), effect_call("third")],
                product_type(&["B", "C"]),
            )
        };
        let opaque_tail = enriched_tuple(
            vec![local_path("first"), local_path("tail")],
            Type::Product {
                left: Box::new(named_type("A")),
                right: Box::new(named_type("Tail")),
                meta: Meta::new(Span::new(0, 0)),
            },
        );
        assert!(flatten_bound_tuple_tail("tail", Box::new(tail()), Box::new(opaque_tail)).is_err());

        let mismatched_tail = enriched_tuple(
            vec![local_path("first"), local_path("tail")],
            product_type(&["A", "B", "D"]),
        );
        assert!(
            flatten_bound_tuple_tail("tail", Box::new(tail()), Box::new(mismatched_tail)).is_err()
        );
    }

    #[test]
    fn effectful_outer_prefix_retains_the_tuple_tail_let() {
        let m = recover_one(
            "main",
            "mod main; host type Int role(i32); host fn mark(value: Int) -> Int; fn keep(x: Int, y: Int, z: Int) -> (Int & Int & Int) { let tail = (mark(y), mark(z)); (mark(x), tail) }",
            None,
        );
        let body = fn_body(&m, "keep");
        let Expr::Let {
            name, value, body, ..
        } = body
        else {
            panic!("effectful prefix must retain the tuple-tail binding: {body:?}");
        };
        assert!(
            matches!(value.as_ref(), Expr::EnrichedTuple { items, .. } if items.len() == 2),
            "bound tail remains a two-slot tuple: {value:?}"
        );
        let Expr::EnrichedTuple { items, .. } = body.as_ref() else {
            panic!("expected outer tuple body, got {body:?}");
        };
        assert_eq!(items.len(), 2, "opaque tail stays one outer slot");
        assert!(matches!(&items[0], Expr::Call { .. }));
        assert!(is_local_path(&items[1], name));
    }

    #[test]
    fn computed_pair_identity_keeps_the_outer_tuple() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__;
             host fn pair() -> . & .;
             fn t() -> . & . & . {
               __pair__[.][. & .]((), __pair__[.][.](pair()))
             }",
            None,
        );
        let body = fn_body(&m, "t");
        let Expr::EnrichedTuple { items, .. } = body else {
            panic!("expected the outer tuple, got {body:?}");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(direct_call_name(&items[1]), Some("pair"));
        assert_eq!(count(body, &|e| direct_call_name(e) == Some("pair")), 1);
    }

    /// A right-leaning `__pair__` chain (a tuple literal) recovers
    /// to one flat n-ary `EnrichedTuple`.
    #[test]
    fn tuple_literal_recovers_to_nary_enriched_tuple() {
        let m = recover_one(
            "x/main",
            "mod x/main; fn t() -> (. & (. & .)) { ((), (), ()) }",
            None,
        );
        let body = fn_body(&m, "t");
        // N-ary recovery: `((), (), ())` becomes a flat `[(), (), ()]`
        // — one `EnrichedTuple` node carrying all three slots,
        // matching the n-ary `Prod_<3>` shape minted by
        // `right_spine_walk_product`.
        match body {
            Expr::EnrichedTuple { items, .. } => {
                assert_eq!(items.len(), 3, "n-ary 3-tuple flat");
                for (i, it) in items.iter().enumerate() {
                    assert!(matches!(it, Expr::Unit { .. }), "slot {i} is `()`");
                }
            }
            other => panic!("expected EnrichedTuple, got {other:?}"),
        }
        // No bare `__pair__` call survives anywhere in the body.
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__pair__")
            )),
            0,
            "no `__pair__` call should survive recovery"
        );
    }

    /// A `match` over an n-variant sum recovers to a single n-arm
    /// `EnrichedMatch` — the nested `__either__` chain is collapsed,
    /// not left as nested dispatch nodes.
    #[test]
    fn match_recovers_to_single_n_arm_enriched_match() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; fn pick[A][B][C](s: (A | (B | C))) -> . { __either__[A][ B | C][ .]( s, .(_x: A) { () }, .(rest: B | C) { __either__[B][ C][ .]( rest, .(_y: B) { () }, .(_z: C) { () }) }) }",
            None,
        );
        let body = fn_body(&m, "pick");
        // Exactly one `EnrichedMatch` node, and it carries all three
        // arms — the `__either__` chain collapsed rather than nesting.
        let matches = count(body, &|e| matches!(e, Expr::EnrichedMatch { .. }));
        assert_eq!(matches, 1, "one EnrichedMatch node, not nested");
        // The dispatch tree sits under a `let`-chain that binds each
        // clause expression once before the dispatch — strip those
        // outer lets before asserting on the dispatch node.
        let inner = strip_lets(body);
        match inner {
            Expr::EnrichedMatch { arms, .. } => assert_eq!(arms.len(), 3, "three arms"),
            other => panic!("expected EnrichedMatch, got {other:?}"),
        }
        // No `__either__` call survives.
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__either__")
            )),
            0,
            "no `__either__` call should survive recovery"
        );
    }

    #[test]
    fn dispatch_invokes_only_one_group_of_a_literal_handler() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__;
             host type Flag role(bool);
             fn pick[A](s: A | .) -> . -> . {
               __either__[A][.][. -> .](s, .(_x: A)() { () }, .()() { () })
             }
             fn choose(flag: Flag) -> . -> . {
               __if_then_else__[Flag][. -> .](flag, .()() { () }, .()() { () })
             }",
            None,
        );
        for name in ["pick", "choose"] {
            let calls = count(fn_body(&m, name), &|e| {
                matches!(e, Expr::Call { callee, .. }
                    if matches!(callee.as_ref(), Expr::FnExpr { sig, .. } if sig.groups.len() == 2))
            });
            assert_eq!(calls, 2, "{name} must return a closure from either arm");
        }
    }

    #[test]
    fn match_flattens_when_inner_handlers_shadow_the_tail_binder() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; fn pick(s: . | (. | .)) -> . { __either__[.][. | .][.](s, .(_x: .) { () }, .(tail: . | .) { __either__[.][.][.](tail, .(tail: .) { tail }, .(_z: .) { let tail = (); tail }) }) }",
            None,
        );
        assert!(matches!(
            fn_body(&m, "pick"),
            Expr::EnrichedMatch { arms, .. } if arms.len() == 3
        ));
    }

    #[test]
    fn closed_either_spine_scans_each_handler_once() {
        // Construct the compacted Prime spine directly to measure the scan.
        let span = Span::new(0, 0);
        let unit_type = || Type::Unit {
            meta: Meta::new(span),
        };
        let path = |name| Expr::Path {
            occurrence: Default::default(),
            segments: vec![PathSegment::new(name, span)],
            meta: Meta::new(span),
            ext: (),
        };
        let handler = |name, ty, body| Expr::FnExpr {
            occurrence: Default::default(),
            sig: crate::ast::Signature::new(vec![crate::ast::SignatureParam::Value(
                crate::ast::Param {
                    name,
                    ty: Some(ty),
                    pattern: (),
                    meta: Meta::new(span),
                },
            )]),
            ret_ty: Some(unit_type()),
            body: Box::new(body),
            meta: Meta::new(span),
            caps: (),
        };
        let unit_handler = || {
            handler(
                "_unit".to_owned(),
                unit_type(),
                Expr::Unit {
                    occurrence: Default::default(),
                    source_trivia: (),
                    meta: Meta::new(span),
                },
            )
        };
        for depth in [8, 16, 32] {
            let mut right = unit_handler();
            let mut right_ty = unit_type();
            for index in 0..depth {
                let param = format!("tail{index}");
                let tail_ty = Type::Sum {
                    left: Box::new(unit_type()),
                    right: Box::new(right_ty.clone()),
                    meta: Meta::new(span),
                };
                let dispatch = Expr::synth_call(
                    path("__either__".to_owned()),
                    vec![
                        CallArg::Type(unit_type()),
                        CallArg::Type(right_ty),
                        CallArg::Type(unit_type()),
                        CallArg::Value(path(param.clone())),
                        CallArg::Value(unit_handler()),
                        CallArg::Value(right),
                    ],
                    span,
                );
                right = handler(param, tail_ty.clone(), dispatch);
                right_ty = tail_ty;
            }
            let ctx = RecoveryCtx::default();
            let mut recoverer = Recoverer::new(&ctx);
            let mut continuation = &right;
            let mut candidates = 0;
            while let Some((_, _, inner_right)) = immediate_either_continuation(continuation) {
                assert!(!recoverer.either_tail_is_captured(continuation));
                continuation = inner_right;
                candidates += 1;
            }
            assert_eq!(candidates, depth);
            assert_eq!(recoverer.either_tail_scan_visits, 3 * depth + 2);
        }
    }

    #[test]
    fn recovery_preserves_ordinary_comptime_spelled_type_parameters() {
        for name in ["A", "Comptime_bool", "Comptime_str"] {
            let module = recover_one(
                "x/main",
                &format!(
                    "mod x/main; import __intrinsics__; pub fn pick[{name}](value: {name} | {name}) -> {name} {{ __either__[{name}][{name}][{name}](value, .(left: {name}) {{ left }}, .(right: {name}) {{ right }}) }}"
                ),
                None,
            );
            let Expr::EnrichedMatch { result_ty, .. } = fn_body(&module, "pick") else {
                panic!("the intrinsic must recover as a match");
            };
            let definition = module
                .items
                .iter()
                .find_map(|item| match item {
                    Item::FnDef(definition) if definition.name == "pick" => Some(definition),
                    _ => None,
                })
                .expect("pick function");
            let crate::ast::SignatureParam::Type(binder) = &definition.sig.params[0] else {
                panic!("pick retains its type binder");
            };
            assert!(
                matches!(result_ty, Type::Path { segments, args, .. }
                if args.is_empty() && segments.len() == 1 && segments[0].as_str() == binder.name),
                "ordinary type parameters retain their binder identity regardless of spelling: {result_ty:?}"
            );
        }
    }

    #[test]
    fn recovery_preserves_checked_float_values() {
        let spellings = [
            ("2.0E+3", "2000.0"),
            ("2.0e+3", "2000.0"),
            ("2.0E-3", "0.002"),
            ("-1.5E+2", "-150.0"),
            ("1.5e-2", "0.015"),
            ("1.5", "1.5"),
        ];
        let recovered = spellings.map(|(source, canonical)| {
            let parsed = parse(&format!(
                "mod x; host type Number role(f64); fn f() -> Number {{ {source}[Number] }}"
            ))
            .expect("parse Prime source");
            let module = crate::prime::lower::lower_module(parsed).expect("Prime syntax");
            let package =
                Package::build(Path::new(""), vec![(PathBuf::from("x.kio"), module)], None)
                    .expect("package");
            package.resolve_imports().expect("imports");
            package.check_in_body_resolution().expect("resolution");
            let prime = crate::prime::typer::check_package(&package).expect("Prime checking");
            let Item::FnDef(input) = &package.module("x").unwrap().module.items[1] else {
                panic!("function follows host type");
            };
            assert!(matches!(&input.body, Expr::FloatLit { digits, .. } if digits == source));
            let Item::FnDef(def) = &prime.module("x").unwrap().module().items[1] else {
                panic!("function follows host type");
            };
            assert!(matches!(&def.body, Expr::FloatLit { digits, .. } if digits == canonical));
            let enriched = recover_package(&prime);
            let Expr::FloatLit { digits, .. } = fn_body(&enriched.module("x").unwrap().module, "f")
            else {
                panic!("recovered float literal");
            };
            assert!(matches!(&def.body, Expr::FloatLit { digits, .. } if digits == canonical));
            digits.clone()
        });
        assert_eq!(
            recovered,
            spellings.map(|(_, canonical)| canonical.to_owned())
        );
    }

    #[test]
    fn recovery_temporary_names_belong_to_the_named_function() {
        let subject = "fn target(p: . | .) -> . { __either__[.][.][.](p, factory(), factory()) }";
        let shapes = [
            "",
            "fn unrelated(p: . | .) -> . { __either__[.][.][.](p, factory(), factory()) }",
        ]
        .map(|prefix| {
            let module = recover_one(
                "x/main",
                &format!("mod x/main; import __intrinsics__; host fn factory() -> . -> .; {prefix} {subject}"),
                None,
            );
            let (bindings, terminal) = leading_let_spine(fn_body(&module, "target"));
            assert_eq!(bindings.len(), 2, "both computed handlers are staged");
            let Expr::EnrichedMatch { arms, .. } = terminal else {
                panic!("staged handlers feed the recovered match");
            };
            bindings.iter().zip(arms).map(|((name, value), arm)| {
                assert!(name.starts_with("__rec"), "recovery must synthesize this binder: {name}");
                assert_eq!(direct_call_name(value), Some("factory"));
                assert_eq!(direct_call_name(&arm.body), Some(*name));
                (*name).to_owned()
            }).collect::<Vec<_>>()
        });
        assert_eq!(
            shapes[0], shapes[1],
            "unrelated functions cannot renumber local binders"
        );
    }

    #[test]
    fn pure_handler_factories_delay_into_both_dispatch_kinds() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type Bool role(bool); pure fn factory() -> . -> . { .() { () } } fn conditional(c: Bool) -> . { __if_then_else__[Bool][ .]( c, factory(), factory()) } fn either(s: . | .) -> . { __either__[.][ .][ .]( s, factory(), factory()) }",
            None,
        );
        for name in ["conditional", "either"] {
            let body = fn_body(&m, name);
            assert!(
                !matches!(body, Expr::Let { .. }),
                "pure factories were staged: {body:?}"
            );
            assert_eq!(count(body, &|e| direct_call_name(e) == Some("factory")), 2);
        }
        let Item::FnDef(factory) = &m.items[1] else {
            panic!("factory declaration")
        };
        assert!(factory.purity.is_pure());
    }

    #[test]
    fn pure_declaration_cannot_hide_an_unknown_callback_effect() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type Bool role(bool); host fn callback() -> .; pure fn factory(f: . -> .) -> . -> . { f(); .() { () } } fn conditional(c: Bool) -> . { __if_then_else__[Bool][ .]( c, factory(callback), factory(callback)) } fn either(s: . | .) -> . { __either__[.][ .][ .]( s, factory(callback), factory(callback)) }",
            None,
        );
        for name in ["conditional", "either"] {
            let (bindings, _) = leading_let_spine(fn_body(&m, name));
            assert_eq!(
                bindings.len(),
                2,
                "unknown callback factories must remain eager"
            );
        }
    }

    #[test]
    fn local_factory_shadow_keeps_both_dispatch_kinds_eager() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type Bool role(bool); pure fn factory() -> . -> . { .() { () } } fn conditional(c: Bool, factory: . -> (. -> .)) -> . { __if_then_else__[Bool][ .]( c, factory(), factory()) } fn either(s: . | ., factory: . -> (. -> .)) -> . { __either__[.][ .][ .]( s, factory(), factory()) }",
            None,
        );
        for name in ["conditional", "either"] {
            let (bindings, _) = leading_let_spine(fn_body(&m, name));
            assert_eq!(
                bindings.len(),
                2,
                "the local callable shadows the pure declaration"
            );
        }
    }

    #[test]
    fn either_computed_handlers_stage_before_dispatch_in_call_order() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type A; host type B; host fn scrutinee() -> A | B; host fn left_factory() -> A -> .; host fn right_factory() -> B -> .; fn pick() -> . { __either__[A][ B][ .]( scrutinee(), left_factory(), right_factory()) }",
            None,
        );
        let body = fn_body(&m, "pick");
        let (bindings, terminal) = leading_let_spine(body);
        assert_eq!(bindings.len(), 3, "scrutinee and both factories are staged");
        assert_eq!(direct_call_name(bindings[0].1), Some("scrutinee"));
        assert_eq!(direct_call_name(bindings[1].1), Some("left_factory"));
        assert_eq!(direct_call_name(bindings[2].1), Some("right_factory"));

        let Expr::EnrichedMatch {
            scrutinee, arms, ..
        } = terminal
        else {
            panic!("expected staged EnrichedMatch, got {terminal:?}");
        };
        assert!(is_local_path(scrutinee, bindings[0].0));
        assert_eq!(arms.len(), 2);
        for (arm, binding) in arms.iter().zip(&bindings[1..]) {
            let Expr::Call { callee, args, .. } = &arm.body else {
                panic!("expected bound handler call, got {:?}", arm.body);
            };
            assert!(is_local_path(callee, binding.0));
            assert!(
                matches!(args.as_slice(), [CallArg::Value(value)] if is_local_path(value, &arm.param))
            );
        }
    }

    #[test]
    fn either_path_handlers_remain_direct_without_staging() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type A; host type B; fn pick(s: A | B, left: A -> ., right: B -> .) -> . { __either__[A][ B][ .]( s, left, right) }",
            None,
        );
        let body = fn_body(&m, "pick");
        let (bindings, terminal) = leading_let_spine(body);
        assert!(bindings.is_empty(), "path values need no staging");
        let Expr::EnrichedMatch {
            scrutinee, arms, ..
        } = terminal
        else {
            panic!("expected direct EnrichedMatch, got {terminal:?}");
        };
        assert!(is_local_path(scrutinee, "s"));
        assert_eq!(arms.len(), 2);
        assert_eq!(direct_call_name(&arms[0].body), Some("left"));
        assert_eq!(direct_call_name(&arms[1].body), Some("right"));
    }

    #[test]
    fn either_stages_one_computed_handler_beside_one_path_handler() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type A; host type B; host fn scrutinee() -> A | B; host fn left_factory() -> A -> .; fn pick(right: B -> .) -> . { __either__[A][ B][ .]( scrutinee(), left_factory(), right) }",
            None,
        );
        let body = fn_body(&m, "pick");
        let (bindings, terminal) = leading_let_spine(body);
        assert_eq!(
            bindings.len(),
            2,
            "computed scrutinee and left factory stage"
        );
        assert_eq!(direct_call_name(bindings[0].1), Some("scrutinee"));
        assert_eq!(direct_call_name(bindings[1].1), Some("left_factory"));
        let Expr::EnrichedMatch { arms, .. } = terminal else {
            panic!("expected staged EnrichedMatch, got {terminal:?}");
        };
        assert_eq!(direct_call_name(&arms[0].body), Some(bindings[1].0));
        assert_eq!(direct_call_name(&arms[1].body), Some("right"));
    }

    #[test]
    fn computed_inner_either_handlers_stay_inside_outer_right_arm() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type A; host type B; host type C; host fn b_factory() -> B -> .; host fn c_factory() -> C -> .; fn pick(s: A | (B | C)) -> . { __either__[A][ B | C][ .]( s, .(_a: A) { () }, .(rest: B | C) { __either__[B][ C][ .]( rest, b_factory(), c_factory()) }) }",
            None,
        );
        let body = fn_body(&m, "pick");
        let (outer_bindings, outer_terminal) = leading_let_spine(body);
        assert!(
            outer_bindings.is_empty(),
            "inner factories must not be hoisted above outer selection"
        );
        let Expr::EnrichedMatch {
            scrutinee,
            arms: outer_arms,
            ..
        } = outer_terminal
        else {
            panic!("expected outer EnrichedMatch, got {outer_terminal:?}");
        };
        assert!(is_local_path(scrutinee, "s"));
        assert_eq!(
            outer_arms.len(),
            2,
            "computed inner handlers stop flattening"
        );
        assert_eq!(
            count(&outer_arms[0].body, &|e| {
                matches!(direct_call_name(e), Some("b_factory" | "c_factory"))
            }),
            0,
            "outer left arm never constructs inner handlers"
        );

        let (inner_bindings, inner_terminal) = leading_let_spine(&outer_arms[1].body);
        assert_eq!(
            inner_bindings.len(),
            2,
            "only the two factories need staging"
        );
        assert_eq!(direct_call_name(inner_bindings[0].1), Some("b_factory"));
        assert_eq!(direct_call_name(inner_bindings[1].1), Some("c_factory"));
        let Expr::EnrichedMatch {
            scrutinee,
            arms: inner_arms,
            ..
        } = inner_terminal
        else {
            panic!("expected nested EnrichedMatch, got {inner_terminal:?}");
        };
        assert!(is_local_path(scrutinee, "rest"));
        assert_eq!(inner_arms.len(), 2);
        assert_eq!(
            count(body, &|e| matches!(e, Expr::EnrichedMatch { .. })),
            2,
            "outer and inner dispatch remain distinct"
        );
    }

    /// A sum injection recovers to a positional `EnrichedInject`.
    #[test]
    fn intrinsic_left_recovers_to_enriched_inject() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; fn w[A][B](x: A) -> (A | B) { __left__[A][ B]( x) }",
            None,
        );
        let body = fn_body(&m, "w");
        match body {
            Expr::EnrichedInject {
                variant, variants, ..
            } => {
                assert_eq!(*variant, 0, "left injection is variant 0");
                assert_eq!(*variants, 2, "two-variant sum");
            }
            other => panic!("expected EnrichedInject, got {other:?}"),
        }
    }

    /// `if` / `else` recovers to a first-class `EnrichedConditional`
    /// — the `__if_then_else__` thunk pair is gone.
    #[test]
    fn if_else_recovers_to_enriched_conditional() {
        let m = recover_one(
            "main",
            "mod main; import types {type Bool} import control {macro if} fn choose(c: Bool) -> . { if (c) { () } else { () } }",
            None,
        );
        let body = fn_body(&m, "choose");
        let conds = count(body, &|e| matches!(e, Expr::EnrichedConditional { .. }));
        assert_eq!(conds, 1, "one EnrichedConditional");
        // No `__if_then_else__` call survives.
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__if_then_else__")
            )),
            0,
            "no `__if_then_else__` call should survive recovery"
        );
    }

    #[test]
    fn conditional_computed_thunks_stage_before_dispatch_in_call_order() {
        let m = recover_one(
            "main",
            "mod main; import __intrinsics__; host type Bool role(bool); host fn condition() -> Bool; host fn then_factory() -> . -> .; host fn else_factory() -> . -> .; fn choose() -> . { __if_then_else__[Bool][ .]( condition(), then_factory(), else_factory()) }",
            None,
        );
        let body = fn_body(&m, "choose");
        let (bindings, terminal) = leading_let_spine(body);
        assert_eq!(bindings.len(), 3, "condition and both factories are staged");
        assert_eq!(direct_call_name(bindings[0].1), Some("condition"));
        assert_eq!(direct_call_name(bindings[1].1), Some("then_factory"));
        assert_eq!(direct_call_name(bindings[2].1), Some("else_factory"));

        let Expr::EnrichedConditional {
            cond,
            then_branch,
            else_branch,
            ..
        } = terminal
        else {
            panic!("expected staged EnrichedConditional, got {terminal:?}");
        };
        assert!(is_local_path(cond, bindings[0].0));
        for (branch, binding) in [then_branch.as_ref(), else_branch.as_ref()]
            .into_iter()
            .zip(&bindings[1..])
        {
            let Expr::Call { callee, args, .. } = branch else {
                panic!("expected bound thunk call, got {branch:?}");
            };
            assert!(is_local_path(callee, binding.0));
            assert!(args.is_empty());
        }
    }

    #[test]
    fn boolean_recovery_stages_left_then_factory_and_retains_left() {
        for intrinsic in ["__and__", "__or__"] {
            let module = recover_one(
                "main",
                &format!(
                    "mod main; import __intrinsics__; host type Bool role(bool); host fn left() -> Bool; host fn right_factory() -> . -> Bool; fn choose() -> Bool {{ {intrinsic}[Bool](left(), right_factory()) }}"
                ),
                None,
            );
            let (bindings, terminal) = leading_let_spine(fn_body(&module, "choose"));
            assert_eq!(bindings.len(), 2, "{intrinsic}: strict operand staging");
            assert_eq!(direct_call_name(bindings[0].1), Some("left"));
            assert_eq!(direct_call_name(bindings[1].1), Some("right_factory"));
            let Expr::EnrichedConditional {
                cond,
                then_branch,
                else_branch,
                ..
            } = terminal
            else {
                panic!("expected a recovered conditional: {terminal:?}");
            };
            assert!(is_local_path(cond, bindings[0].0));
            let (taken, skipped) = if intrinsic == "__and__" {
                (then_branch, else_branch)
            } else {
                (else_branch, then_branch)
            };
            assert!(
                is_local_path(skipped, bindings[0].0),
                "return the original left carrier"
            );
            assert_eq!(direct_call_name(taken), Some(bindings[1].0));
        }
    }

    #[test]
    fn boolean_recovery_removes_inline_rhs_and_keeps_opaque_rhs() {
        for intrinsic in ["__and__", "__or__"] {
            let module = recover_one(
                "main",
                &format!(
                    "mod main; import __intrinsics__; host type Bool role(bool); host fn right() -> Bool; fn inline(left: Bool) -> Bool {{ {intrinsic}[Bool](left, .() {{ right() }}) }} fn opaque(left: Bool, rhs: . -> Bool) -> Bool {{ {intrinsic}[Bool](left, rhs) }} fn packet(input: Bool & (. -> Bool)) -> Bool {{ {intrinsic}[Bool](input) }}"
                ),
                None,
            );
            let inline = fn_body(&module, "inline");
            assert_eq!(count(inline, &|e| matches!(e, Expr::FnExpr { .. })), 0);
            assert_eq!(count(inline, &|e| direct_call_name(e) == Some("right")), 1);
            let opaque = fn_body(&module, "opaque");
            assert_eq!(count(opaque, &|e| direct_call_name(e) == Some("rhs")), 1);
            let packet = fn_body(&module, "packet");
            assert_eq!(
                count(packet, &|e| matches!(e, Expr::EnrichedConditional { .. })),
                1
            );
            assert_eq!(
                count(packet, &|e| matches!(e, Expr::Call { callee, .. }
                if matches!(callee.as_ref(), Expr::EnrichedProject { index: 1, arity: 2, .. }))),
                1
            );
        }
    }

    #[test]
    fn conditional_stages_one_computed_thunk_beside_one_path_thunk() {
        let m = recover_one(
            "main",
            "mod main; import __intrinsics__; host type Bool role(bool); host fn condition() -> Bool; host fn then_factory() -> . -> .; fn choose(otherwise: . -> .) -> . { __if_then_else__[Bool][ .]( condition(), then_factory(), otherwise) }",
            None,
        );
        let body = fn_body(&m, "choose");
        let (bindings, terminal) = leading_let_spine(body);
        assert_eq!(
            bindings.len(),
            2,
            "computed condition and then factory stage"
        );
        assert_eq!(direct_call_name(bindings[0].1), Some("condition"));
        assert_eq!(direct_call_name(bindings[1].1), Some("then_factory"));
        let Expr::EnrichedConditional {
            then_branch,
            else_branch,
            ..
        } = terminal
        else {
            panic!("expected staged EnrichedConditional, got {terminal:?}");
        };
        assert_eq!(direct_call_name(then_branch), Some(bindings[1].0));
        assert_eq!(direct_call_name(else_branch), Some("otherwise"));
    }

    /// A direct product projection recovers to an `EnrichedProject`
    /// node.
    #[test]
    fn product_match_recovers_projections() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; fn first[A][B](p: (A & B)) -> (A | B) { __left__[A][ B]( __fst__[A][ B]( p)) }",
            None,
        );
        let body = fn_body(&m, "first");
        let projects = count(body, &|e| matches!(e, Expr::EnrichedProject { .. }));
        assert!(projects >= 1, "at least one EnrichedProject recovered");
        // No bare `__fst__` / `__snd__` call survives.
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1
                            && (segments[0] == "__fst__" || segments[0] == "__snd__"))
            )),
            0,
            "no `__fst__` / `__snd__` call should survive recovery"
        );
    }

    /// `__snd__` whose `R` type argument is a parametric application
    /// (`Foo[A]`) retains its nominal identity through standalone checking.
    #[test]
    fn snd_with_parametric_type_argument_recovers() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; type { Box[A]: A { pub mk; pub get; }; } fn snd_of[A](p: (A & Box[A])) -> Box[A] { __snd__[A][ Box[A]]( p) }",
            None,
        );
        let body = fn_body(&m, "snd_of");
        // `Box[A]` is a nominal (newtype application) — `product_spine_count`
        // treats nominals as opaque (count 1), so the outer spine is
        // 2 and `__snd__` projects to slot 1 of a 2-spine product.
        assert!(
            matches!(
                body,
                Expr::EnrichedProject {
                    index: 1,
                    arity: 2,
                    ..
                }
            ),
            "expected EnrichedProject{{index:1, arity:2}}, got {body:?}"
        );
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__snd__")
            )),
            0,
            "no `__snd__` call should survive recovery"
        );
    }

    #[test]
    fn snd_retains_the_whole_right_tail_in_a_two_slot_view() {
        for (head, tail) in [
            ("A", "B & C"),
            ("A & B", "B & C"),
            ("A", "(B & C) & A"),
            ("A", "."),
            ("A", ". & B"),
            ("A", "B & ."),
            ("A", "B"),
            ("A", "Alias[B][C]"),
            ("A", "Opaque[B & C]"),
            ("A", "B -> C"),
            ("A", "[X] X -> X"),
        ] {
            let module = recover_one(
                "x/main",
                &format!(
                    "mod x/main; import __intrinsics__; type Alias[B][C] = B & C; type {{ Opaque[A]: A {{ mk; get; }}; }} fn rest[A][B][C](p: ({head}) & ({tail})) -> ({tail}) {{ __snd__[{head}][{tail}](p) }}"
                ),
                None,
            );
            let Expr::EnrichedProject {
                target,
                index,
                arity,
                target_ty,
                ..
            } = fn_body(&module, "rest")
            else {
                panic!("{head} / {tail}: direct tail projection expected");
            };
            assert_eq!((*index, *arity), (1, 2), "{head} / {tail}");
            assert!(
                matches!(target.as_ref(), Expr::Path { segments, .. } if segments.len() == 1 && segments[0] == "p")
            );
            let definition = module
                .items
                .iter()
                .find_map(|item| match item {
                    Item::FnDef(def) if def.name == "rest" => Some(def),
                    _ => None,
                })
                .unwrap();
            let Type::Product { right, .. } = target_ty else {
                panic!("original product type retained");
            };
            assert!(
                structural_type_equal(right, &definition.ret),
                "{head} / {tail}: {right:?} != {:?}",
                definition.ret
            );
        }
    }

    #[test]
    fn snd_recovers_an_effectful_receiver_once_without_suffix_reconstruction() {
        let module = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host fn packet() -> . & (. & .); fn rest() -> . & . { __snd__[.][. & .](packet()) }",
            None,
        );
        let body = fn_body(&module, "rest");
        assert_eq!(
            count(body, &|expr| direct_call_name(expr) == Some("packet")),
            1
        );
        assert_eq!(
            count(body, &|expr| matches!(expr, Expr::EnrichedTuple { .. })),
            0
        );
        assert_eq!(
            count(body, &|expr| matches!(
                expr,
                Expr::EnrichedProject {
                    index: 1,
                    arity: 2,
                    ..
                }
            )),
            1
        );
    }

    #[test]
    fn nested_right_injection_preserves_the_inner_view_across_aliases() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__;
             type Tail = . | .;
             fn shorter(t: Tail) -> . | . | . | . {
               __right__[.][. | . | .](__right__[.][Tail](t))
             }
             fn longer(x: .) -> . | . | . | . {
               __right__[.][. | Tail](__right__[.][. | .](__right__[.][.](x)))
             }",
            None,
        );
        for (name, width, value) in [("shorter", 3, "t"), ("longer", 4, "x")] {
            let Expr::EnrichedInject {
                variant,
                variants,
                payload,
                ..
            } = fn_body(&m, name)
            else {
                panic!("expected a static injection in {name}");
            };
            assert_eq!((*variant, *variants), (width - 1, width), "{name}");
            assert!(is_local_path(payload, value), "{name}");
        }
    }

    /// `__right__` whose payload is a *dynamic* sub-sum value (`R`
    /// is structurally a sum, the payload is not a static
    /// `__left__` / `__right__` chain) recovers as an
    /// `EnrichedMatch` that re-injects each variant of the inner sum
    /// into the outer n-ary sum at offset 1. The dynamic payload's
    /// own structure lives inside the recovered scrutinee.
    #[test]
    fn mk_right_of_dynamic_sub_sum_recovers_as_reinjection_match() {
        let m = recover_one(
            "x/main",
            // The payload `x : (B | C)` is a variable, not an
            // injection chain — recovery must re-tag.
            "mod x/main; import __intrinsics__; fn widen[A][B][C](x: (B | C)) -> (A | (B | C)) { __right__[A][ (B | C)]( x) }",
            None,
        );
        let body = fn_body(&m, "widen");
        // The inner sum `(B | C)` has 2 variants; the outer has 3.
        // The match re-injects: arm 0 → outer variant 1, arm 1 →
        // outer variant 2.
        match body {
            Expr::EnrichedMatch { arms, .. } => {
                assert_eq!(arms.len(), 2, "two arms (one per inner variant)");
                for (i, arm) in arms.iter().enumerate() {
                    match &arm.body {
                        Expr::EnrichedInject {
                            variant, variants, ..
                        } => {
                            assert_eq!(*variant, i + 1, "arm {i} re-injects at offset 1+i");
                            assert_eq!(*variants, 3, "outer n-ary 3 variants");
                        }
                        other => panic!("arm {i} body: expected EnrichedInject, got {other:?}"),
                    }
                }
            }
            other => panic!("expected EnrichedMatch, got {other:?}"),
        }
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__right__")
            )),
            0,
            "no `__right__` call should survive recovery"
        );
    }

    /// `__if_then_else__` with already-bound thunk paths recovers without
    /// staging — each branch becomes `Call(thunk, [])`, so only the selected
    /// thunk is invoked.
    #[test]
    fn if_then_else_with_path_branch_thunks_recovers_via_call() {
        let m = recover_one(
            "main",
            "mod main; import __intrinsics__; host type Bool role(bool); fn pick(c: Bool, t: . -> ., e: . -> .) -> . { __if_then_else__[Bool][ .]( c, t, e) }",
            None,
        );
        let body = fn_body(&m, "pick");
        let (bindings, terminal) = leading_let_spine(body);
        assert!(bindings.is_empty(), "bound paths need no staging");
        match terminal {
            Expr::EnrichedConditional {
                then_branch,
                else_branch,
                ..
            } => {
                // Each branch is now `Call(<thunk>, [])`.
                assert!(
                    matches!(&**then_branch, Expr::Call { args, .. } if args.is_empty()),
                    "then-branch is a zero-arg Call: {then_branch:?}"
                );
                assert!(
                    matches!(&**else_branch, Expr::Call { args, .. } if args.is_empty()),
                    "else-branch is a zero-arg Call: {else_branch:?}"
                );
            }
            other => panic!("expected EnrichedConditional, got {other:?}"),
        }
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__if_then_else__")
            )),
            0,
            "no `__if_then_else__` call should survive recovery"
        );
    }

    /// A surface tuple of nominal constructor calls recovers to one flat
    /// [`Expr::EnrichedTuple`]
    /// while retaining each constructor wrap. Prime canonicalization
    /// may lift the constructor and intermediate pair calls onto the
    /// statement spine; recovery follows the binding relationships
    /// and removes only the single-use pair temporaries.
    #[test]
    fn nominal_constructor_tuple_recovers_to_enriched_tuple() {
        let m = recover_one(
            "x/main",
            "mod x/main; type { Hed: .; Mid: .; Tal: .; }; fn rec() -> (Hed & Mid & Tal) { (Hed.mk(()), Mid.mk(()), Tal.mk(())) }",
            None,
        );
        let body = fn_body(&m, "rec");
        let (bindings, terminal) = leading_let_spine(body);
        let Expr::EnrichedTuple {
            items, synth_ty, ..
        } = terminal
        else {
            panic!("expected terminal EnrichedTuple, got {terminal:?}");
        };
        assert_eq!(items.len(), 3, "three slots flat");
        assert_eq!(
            items.len(),
            Type::right_spine_product(synth_ty).len(),
            "tuple width matches its synthesized product type"
        );
        let mut previous_constructor = None;
        for (slot_index, (slot, expected_newtype)) in
            items.iter().zip(["Hed", "Mid", "Tal"]).enumerate()
        {
            let (constructor_index, _, payload) =
                constructor_slot(slot, &bindings, expected_newtype, slot_index);
            if let Some(previous) = previous_constructor {
                assert!(
                    previous < constructor_index,
                    "constructor bindings preserve source order"
                );
            }
            previous_constructor = Some(constructor_index);
            assert!(
                matches!(payload, Expr::Unit { .. }),
                "{expected_newtype}: constructor payload: {payload:?}"
            );
        }
        assert_eq!(
            count(body, &|e| matches!(e, Expr::EnrichedTuple { .. })),
            1,
            "the recovered product has one maximally-flat tuple node"
        );
        assert_eq!(
            count(body, &|e| matches!(e,
                Expr::Call { callee, .. }
                    if matches!(callee.as_ref(), Expr::Path { segments, .. }
                        if segments.len() == 2 && segments[1].name == "mk"
                            && ["Hed", "Mid", "Tal"].contains(&segments[0].name.as_str())))),
            3,
            "each constructor wrap appears exactly once"
        );
    }

    #[test]
    fn qualified_and_selective_projectors_use_their_exact_provider() {
        let sources = [
            (
                "provider.kio",
                "mod provider; pub type { Hed: . { pub mk; pub get; }; }; pub type { Tal: . { pub mk; pub get; }; };",
            ),
            (
                "decoy.kio",
                "mod decoy; pub type { Hed: . { pub mk; pub get; }; }; pub type { Tal: . { pub mk; pub get; }; };",
            ),
            (
                "qualified.kio",
                "mod qualified; import __intrinsics__; import provider as p; import decoy as d; fn read(r: (p.Hed & p.Tal)) -> . { p.Hed.get(__fst__(r)) } fn read_decoy(r: (d.Hed & d.Tal)) -> . { d.Hed.get(__fst__(r)) }",
            ),
            (
                "selective.kio",
                "mod selective; import __intrinsics__; import provider {type Hed; type Tal} fn read(r: (Hed & Tal)) -> . { Hed.get(__fst__(r)) }",
            ),
        ];
        let parsed = sources
            .into_iter()
            .map(|(path, source)| {
                (
                    PathBuf::from(path),
                    parse(source).unwrap_or_else(|error| panic!("parse {path}: {error:?}")),
                )
            })
            .collect();
        let (lowered_modules, _) =
            FullPipeline::lower_package(parsed, None).expect("lower package");
        let package = Package::build(Path::new(""), lowered_modules, None).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check in-body resolution");
        let prime = check_package(&package).expect("check package");
        let recovered = recover_package(&prime);

        for (module, function) in [
            ("qualified", "read"),
            ("qualified", "read_decoy"),
            ("selective", "read"),
        ] {
            let module = &recovered.module(module).expect("consumer module").module;
            let body = fn_body(module, function);
            assert!(
                matches!(
                    body,
                    Expr::EnrichedFieldGet {
                        index: 0,
                        arity: 2,
                        ..
                    }
                ),
                "{module:?}::{function} must recover through its exact lexical provider: {body:?}"
            );
        }
    }

    #[test]
    fn existential_projector_on_a_product_keeps_its_continuation() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__;
             type { Box <U>: U { mk; get } }
             fn open(pair: Box & .) -> [R] ([U] U -> R) -> R {
               Box.get(__fst__[Box][.](pair))
             }",
            None,
        );
        let body = fn_body(&m, "open");
        assert!(matches!(body, Expr::Call { callee, args, .. }
            if matches!(callee.as_ref(), Expr::Path { segments, .. }
                if segments.iter().map(|s| s.as_str()).eq(["Box", "get"]))
            && matches!(args.as_slice(),
                [CallArg::Value(Expr::EnrichedProject { index: 0, arity: 2, .. })])));
    }

    /// Alias projectors retain their terminal owner through recovery and routing.
    #[test]
    fn alias_projectors_retain_exact_terminal_owner_through_recovery_and_routing() {
        let sources = [
            (
                "provider.kio",
                "mod provider; pub type { Provider_hed: . { pub mk; pub get; }; }; pub type Hed = Provider_hed; pub type { Tal: . { pub mk; pub get; }; };",
            ),
            (
                "decoy.kio",
                "mod decoy; pub type { Decoy_hed: . { pub mk; pub get; }; }; pub type Hed = Decoy_hed; pub type { Tal: . { pub mk; pub get; }; };",
            ),
            (
                "qualified.kio",
                "mod qualified; import __intrinsics__; import provider as p; import decoy as d; fn read(r: (p.Hed & p.Tal)) -> . { p.Hed.get(__fst__(r)) } fn read_decoy(r: (d.Hed & d.Tal)) -> . { d.Hed.get(__fst__(r)) }",
            ),
            (
                "selective.kio",
                "mod selective; import __intrinsics__; import provider {type Hed; type Tal} fn read(r: (Hed & Tal)) -> . { Hed.get(__fst__(r)) }",
            ),
        ];
        let parsed = sources
            .into_iter()
            .map(|(path, source)| {
                (
                    PathBuf::from(path),
                    parse(source).unwrap_or_else(|error| panic!("parse {path}: {error:?}")),
                )
            })
            .collect();
        let (lowered_modules, _) =
            FullPipeline::lower_package(parsed, None).expect("lower package");
        let package = Package::build(Path::new(""), lowered_modules, None).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check in-body resolution");
        let prime = check_package(&package).expect("check package");
        let recovered = recover_package(&prime);

        let routed = crate::pass::route::route_package(&recovered);
        for (module, function, alias_path, owner, nominal) in [
            (
                "qualified",
                "read",
                vec!["p", "Hed", "get"],
                "provider",
                "Provider_hed",
            ),
            (
                "qualified",
                "read_decoy",
                vec!["d", "Hed", "get"],
                "decoy",
                "Decoy_hed",
            ),
            (
                "selective",
                "read",
                vec!["Hed", "get"],
                "provider",
                "Provider_hed",
            ),
        ] {
            let recovered_module = &recovered.module(module).expect("consumer module").module;
            let body = fn_body(recovered_module, function);
            let Expr::Call { callee, args, .. } = body else {
                panic!("{module}::{function} must preserve the alias call: {body:?}");
            };
            assert!(matches!(callee.as_ref(), Expr::Path { segments, .. }
                if segments.iter().map(|segment| segment.as_str()).eq(alias_path.iter().copied())));
            let [
                CallArg::Value(Expr::EnrichedProject {
                    index: 0,
                    arity: 2,
                    target_ty,
                    ..
                }),
            ] = args.as_slice()
            else {
                panic!("{module}::{function} must project its record: {args:?}");
            };
            assert!(matches!(target_ty, Type::Product { left, .. }
                if matches!(left.as_ref(), Type::Path { segments, .. }
                    if segments.last().is_some_and(|segment| segment.as_str() == nominal))));

            let routed_module = &routed.module(module).expect("routed module").module;
            let routed_body = routed_module
                .items
                .iter()
                .find_map(|item| match item {
                    Item::FnDef(def) if def.name == function => Some(&def.body),
                    _ => None,
                })
                .expect("routed function");
            assert!(
                matches!(routed_body, Expr::LowQualifiedNewtypeMember {
                module_path, newtype, member, payload, ..
            } if module_path == owner && newtype == nominal && member == "get"
                && matches!(payload.as_ref(), Expr::EnrichedProject { target, index: 0, arity: 2, .. }
                    if matches!(target.as_ref(), Expr::LowBoundRef { name, .. } if name == "r"))),
                "{module}::{function} must route to the terminal owner: {routed_body:?}"
            );
        }
    }

    /// The member projector spelling `Hed.get(__fst__(r))` on a
    /// positional access into a record `Hed & Tal` folds to an
    /// [`Expr::EnrichedFieldGet`] carrying the field name and the
    /// underlying projection's positional layout. No `__fst__` call
    /// and no surviving projector `Call` remain.
    #[test]
    fn projector_on_positional_recovers_to_field_get_one_segment() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; type { Hed: .; Tal: .; }; fn read(r: (Hed & Tal)) -> . { Hed.get(__fst__(r)) }",
            None,
        );
        let body = fn_body(&m, "read");
        match body {
            Expr::EnrichedFieldGet {
                field_name,
                index,
                arity,
                target,
                ..
            } => {
                assert_eq!(field_name, "Hed", "field name is the FFI key");
                assert_eq!(*index, 0, "`__fst__` projects slot 0");
                assert_eq!(*arity, 2, "two-slot product");
                assert!(
                    matches!(&**target, Expr::Path { .. }),
                    "field-get reads from the bare record value: {target:?}"
                );
            }
            other => panic!("expected EnrichedFieldGet, got {other:?}"),
        }
        // No `__fst__` call survives — the projection folded into the
        // field-get's positional layout.
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__fst__")
            )),
            0,
            "no `__fst__` call should survive recovery"
        );
        // No raw projector `Call` survives either.
        assert_eq!(
            count(body, &|e| matches!(e, Expr::Call { .. })),
            0,
            "no `Call` should survive — the projector folded to a field-get"
        );
    }

    /// The 2-segment member spelling `Tal.get(__snd__(r))` folds the
    /// same way as the 1-segment form. The `__snd__` projects slot 1
    /// of the 2-slot product.
    #[test]
    fn projector_on_positional_recovers_to_field_get_two_segment() {
        let m = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; type { Hed: .; Tal: .; }; fn read(r: (Hed & Tal)) -> . { Tal.get(__snd__(r)) }",
            None,
        );
        let body = fn_body(&m, "read");
        match body {
            Expr::EnrichedFieldGet {
                field_name,
                index,
                arity,
                ..
            } => {
                assert_eq!(field_name, "Tal", "field name is the FFI key");
                assert_eq!(*index, 1, "`__snd__` projects slot 1");
                assert_eq!(*arity, 2, "two-slot product");
            }
            other => panic!("expected EnrichedFieldGet, got {other:?}"),
        }
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__snd__")
            )),
            0,
            "no `__snd__` call should survive recovery"
        );
    }

    /// A projector call whose argument is *not* a positional access
    /// (a bare record value, here a `fn` parameter of the nominal type)
    /// stays a structural projector call — recovery is opportunistic
    /// and leaves the projector untouched; so no `EnrichedFieldGet`
    /// appears.
    #[test]
    fn projector_on_non_positional_stays_a_call() {
        let m = recover_one(
            "x/main",
            "mod x/main; type { Hed: .; }; fn read(h: Hed) -> . { Hed.get(h) }",
            None,
        );
        let body = fn_body(&m, "read");
        assert_eq!(
            count(body, &|e| matches!(e, Expr::EnrichedFieldGet { .. })),
            0,
            "no EnrichedFieldGet when the argument is not a positional access"
        );
        // The projector call survives structurally.
        assert!(
            matches!(body, Expr::Call { .. }),
            "expected a structural projector Call; got {body:?}"
        );
    }

    /// Mixed named and unnamed components retain the nominal constructor
    /// only on the named slot of the recovered tuple.
    #[test]
    fn mixed_named_tuple_stays_enriched_tuple() {
        let m = recover_one(
            "x/main",
            "mod x/main; type { Hed: .; }; fn mixed() -> (Hed & .) { (Hed.mk(()), ()) }",
            None,
        );
        let body = fn_body(&m, "mixed");
        let (bindings, terminal) = leading_let_spine(body);
        let Expr::EnrichedTuple {
            items, synth_ty, ..
        } = terminal
        else {
            panic!("expected 2-item EnrichedTuple, got {terminal:?}");
        };
        assert_eq!(items.len(), 2, "mixed tuple retains both slots");
        assert_eq!(items.len(), Type::right_spine_product(synth_ty).len());
        let (_, _, payload) = constructor_slot(&items[0], &bindings, "Hed", 0);
        assert!(
            matches!(payload, Expr::Unit { .. }),
            "named slot retains its constructor payload: {payload:?}"
        );
        assert!(matches!(&items[1], Expr::Unit { .. }), "unnamed unit slot");
        assert_eq!(
            count(body, &|e| matches!(e,
                Expr::Call { callee, .. }
                    if matches!(callee.as_ref(), Expr::Path { segments, .. }
                        if segments.len() == 2
                            && segments[0].name == "Hed" && segments[1].name == "mk"))),
            1,
            "the constructor wrap appears exactly once"
        );
    }

    /// A 5-component tuple recovers as one flat n-ary `EnrichedTuple`
    /// with five items — one slot per source-level intent.
    #[test]
    fn five_component_tuple_recovers_as_nary_flat() {
        let m = recover_one(
            "x/main",
            "mod x/main; fn quint() -> (. & . & . & . & .) { ((), (), (), (), ()) }",
            None,
        );
        let body = fn_body(&m, "quint");
        match body {
            Expr::EnrichedTuple { items, .. } => {
                assert_eq!(items.len(), 5, "five flat slots");
                for (i, leaf) in items.iter().enumerate() {
                    assert!(
                        matches!(leaf, Expr::Unit { .. }),
                        "slot {i} is `()`: {leaf:?}"
                    );
                }
            }
            other => panic!("expected EnrichedTuple, got {other:?}"),
        }
        assert_eq!(
            count(body, &|e| matches!(
                e,
                Expr::Call { callee, .. }
                    if matches!(&**callee, Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0] == "__pair__")
            )),
            0,
            "no bare `__pair__` call should survive recovery"
        );
    }

    /// A 4-field record with effectful payloads recovers to one flat
    /// n-ary tuple. Payload effects and constructors retain source order,
    /// and every tuple slot still resolves through its matching constructor.
    #[test]
    fn four_field_record_keeps_wraps() {
        let m = recover_one(
            "main",
            "mod main; host type Int role(i32); host fn mark(value: Int) -> Int; type { A: Int; B: Int; C: Int; D: Int; }; fn quad(_kp0: Int) -> (A & B & C & D) { (A.mk(mark(10[Int])), B.mk(mark(20[Int])), C.mk(mark(30[Int])), D.mk(mark(40[Int]))) }",
            None,
        );
        let body = fn_body(&m, "quad");
        let (bindings, terminal) = leading_let_spine(body);
        assert!(
            bindings.iter().all(|(name, _)| *name != "_kp0"),
            "generated bindings do not capture the user parameter"
        );
        let Expr::EnrichedTuple {
            items, synth_ty, ..
        } = terminal
        else {
            panic!("expected terminal EnrichedTuple, got {terminal:?}");
        };
        assert_eq!(items.len(), 4, "four slots flat");
        assert_eq!(
            items.len(),
            Type::right_spine_product(synth_ty).len(),
            "tuple width matches its synthesized product type"
        );

        let mut previous_payload = None;
        let mut previous_constructor = None;
        for (slot_index, ((slot, expected_newtype), expected_digits)) in items
            .iter()
            .zip(["A", "B", "C", "D"])
            .zip(["10", "20", "30", "40"])
            .enumerate()
        {
            let (constructor_index, payload_index, payload) =
                constructor_slot(slot, &bindings, expected_newtype, slot_index);
            if let Some(payload_index) = payload_index {
                assert!(
                    payload_index < constructor_index,
                    "{expected_newtype}: bound payload evaluates before its constructor"
                );
            }
            // An inline argument executes at its constructor's position; a
            // separately bound payload executes at that earlier binding.
            let payload_index = payload_index.unwrap_or(constructor_index);
            if let Some(previous) = previous_payload {
                assert!(
                    previous < payload_index,
                    "payload effects preserve source order"
                );
            }
            if let Some(previous) = previous_constructor {
                assert!(
                    previous < constructor_index,
                    "constructors preserve source order"
                );
            }
            previous_payload = Some(payload_index);
            previous_constructor = Some(constructor_index);

            let Expr::Call { callee, args, .. } = payload else {
                panic!("{expected_newtype}: expected effectful payload Call, got {payload:?}");
            };
            assert!(
                matches!(callee.as_ref(), Expr::Path { segments, .. }
                    if segments.len() == 1 && segments[0].name == "mark"),
                "{expected_newtype}: payload callee: {callee:?}"
            );
            assert!(
                args.iter().any(|arg| matches!(arg,
                    CallArg::Value(Expr::IntLit { digits, .. })
                        if digits.as_str() == expected_digits)),
                "{expected_newtype}: payload carries {expected_digits}: {args:?}"
            );
        }
        assert_eq!(
            count(body, &|e| matches!(e, Expr::EnrichedTuple { .. })),
            1,
            "intermediate pair bindings are absorbed into one flat tuple"
        );
        assert_eq!(
            count(body, &|e| matches!(e,
                Expr::Call { callee, .. }
                    if matches!(callee.as_ref(), Expr::Path { segments, .. }
                        if segments.len() == 1 && segments[0].name == "mark"))),
            4,
            "each payload effect appears exactly once"
        );
        assert_eq!(
            count(body, &|e| matches!(e,
                Expr::Call { callee, .. }
                    if matches!(callee.as_ref(), Expr::Path { segments, .. }
                        if segments.len() == 2
                            && segments[1].name == "mk"
                            && ["A", "B", "C", "D"].contains(&segments[0].name.as_str())))),
            4,
            "each constructor wrap appears exactly once"
        );
    }

    /// A module with no recoverable intrinsic chains is carried across
    /// the `Prime → Enriched` boundary unchanged in shape — item count,
    /// kinds, and module path all survive.
    #[test]
    fn module_without_chains_passes_through() {
        let m = recover_one(
            "x/main",
            "mod x/main; fn id[A](x: A) -> A { x } fn use_id(y: .) -> . { id[.](y) }",
            None,
        );
        assert_eq!(m.path.segments, vec!["x", "main"]);
        assert_eq!(m.items.len(), 2);
        for it in &m.items {
            assert!(matches!(it, Item::FnDef(_)), "got {it:?}");
        }
    }
    #[test]
    fn opaque_dispatch_packets_are_evaluated_once_before_projection() {
        for (types, result, intrinsic, packet_ty) in [
            (
                "host type Bool role(bool); host type N;",
                "N",
                "__if_then_else__[Bool][N]",
                "Bool & (. -> N) & (. -> N)",
            ),
            (
                "host type A; host type B; host type N;",
                "N",
                "__either__[A][B][N]",
                "(A | B) & (A -> N) & (B -> N)",
            ),
        ] {
            let module = recover_one(
                "x/main",
                &format!(
                    "mod x/main; import __intrinsics__; {types} host fn make_packet() -> {packet_ty}; fn run() -> {result} {{ {intrinsic}(make_packet()) }}"
                ),
                None,
            );
            let body = fn_body(&module, "run");
            let (bindings, terminal) = leading_let_spine(body);
            assert_eq!(bindings.len(), 1, "{body:?}");
            assert_eq!(direct_call_name(bindings[0].1), Some("make_packet"));
            assert_eq!(
                count(body, &|e| direct_call_name(e) == Some("make_packet")),
                1
            );
            assert!(matches!(
                terminal,
                Expr::EnrichedMatch { .. } | Expr::EnrichedConditional { .. }
            ));
            assert_eq!(
                count(terminal, &|e| matches!(
                    e,
                    Expr::EnrichedProject { arity: 3, .. }
                )),
                3
            );
            assert_eq!(
                count(body, &|e| direct_call_name(e).is_some_and(|name| matches!(
                    name,
                    "__either__" | "__if_then_else__"
                ))),
                0
            );
        }
    }

    #[test]
    fn partially_opaque_dispatch_packet_preserves_both_eager_operands() {
        let module = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type Bool role(bool); host type N; host fn condition() -> Bool; host fn handlers() -> (. -> N) & (. -> N); fn run() -> N { __if_then_else__[Bool][N](condition(), handlers()) }",
            None,
        );
        let body = fn_body(&module, "run");
        let (bindings, terminal) = leading_let_spine(body);
        assert_eq!(bindings.len(), 1, "{body:?}");
        let Expr::EnrichedTuple { items, .. } = bindings[0].1 else {
            panic!("the whole packet is retained before dispatch");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(direct_call_name(&items[0]), Some("condition"));
        assert_eq!(direct_call_name(&items[1]), Some("handlers"));
        for name in ["condition", "handlers"] {
            assert_eq!(count(body, &|e| direct_call_name(e) == Some(name)), 1);
        }
        assert!(matches!(terminal, Expr::EnrichedConditional { .. }));
        assert_eq!(
            count(terminal, &|e| matches!(
                e,
                Expr::EnrichedProject { arity: 3, .. }
            )),
            3
        );
    }

    #[test]
    fn opaque_pair_packet_keeps_nested_product_payload_once() {
        let module = recover_one(
            "x/main",
            "mod x/main; import __intrinsics__; host type N; host fn make_packet() -> (N & N) & (N & N); fn run() -> (N & N) & (N & N) { __pair__[N & N][N & N](make_packet()) }",
            None,
        );
        let body = fn_body(&module, "run");
        assert_eq!(direct_call_name(body), Some("make_packet"));
        assert_eq!(
            count(body, &|e| direct_call_name(e) == Some("make_packet")),
            1
        );
        assert_eq!(
            count(body, &|e| matches!(e, Expr::EnrichedProject { .. })),
            0
        );
    }
}
