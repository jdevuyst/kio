//! Kio' → TypeScript `.d.ts` skin renderer.
//!
//! TypeScript is a pure-skin backend (`super` module docs): the runtime
//! `<ns>.js` is the JS backend's, byte-identical, and the only new
//! artifact is the `<ns>.d.ts` sidecar this module renders. The
//! `.d.ts` is *type annotations for that JS* — it declares the typed
//! FFI skin a TypeScript host calls against, with no runtime code.
//!
//! Because the runtime body is the JS backend's verbatim, every value
//! crosses the boundary in the JS backend's shape (`specs/backends/js.md`
//! § FFI surface): a product `(A & B)` is a `{ _0, _1 }` object keyed by
//! the right-spine slot, a sum is a single-keyed object, a payload-visible
//! newtype is `{ <ffi_key>: payload }`, a member-hidden newtype is a private
//! nominal handle, and an atomic role type is a JS-native
//! primitive, unit is `null`, a function value is a JS function. This
//! renderer emits the *TypeScript types* of exactly those shapes. Public
//! callables, nominal identities, semantic structural keys, and paired source
//! parameter partitions all come from the shared
//! [`PreparedBoundaryCallableSites`] transaction. The JavaScript emitter
//! consumes that same prepared contract for its runtime adapters, so neither
//! backend independently reconstructs the public boundary from raw types.
//!
//! What the `.d.ts` declares (`specs/backends/ts.md`) — every name
//! derived from the Kio package name `<Handle>` within its ES module:
//!
//! - `<Handle>HostTypes` — the declaration-keyed selection map for every
//!   roleless host type. Nullary slots select a concrete type directly;
//!   positive-arity slots select a structural `<Handle>TypeLambda` witness.
//! - `<Handle>Host<B>` — one readonly callable property per `host fn`, nested
//!   by the declaring module's runtime namespace (rung 1, the same
//!   `__host__.<NS>.<fn>` nesting the JS factory expects), with every
//!   roleless type resolved through `B`.
//! - `create<B>(host)` — the JS factory, with hostful inference and
//!   hostless explicit selection governed by the generated binding validator.
//! - `<Handle><B>` and `<Handle>Types<B>` — the exported value surface and
//!   readable public type catalogue, both retaining the root selection.
//! - `<Handle>TypeLambda`, `<Handle>Apply`, and `<Handle>Bind` — the
//!   package-branded but structurally interoperable natural-exact protocol.
//! - Structural shapes are anonymous TS object / union types matching what the
//!   JS `.js` produces. A recursive reference behind an atomic hidden carrier
//!   may use a private, unbranded structural interface only to keep that shape
//!   finite. Member-hidden and existential newtypes, plus payload-visible
//!   recursive cycles not cut by an atomic carrier, use generated
//!   declaration-private nominal carriers, per `specs/backends/ts.md` § FFI
//!   surface.

use crate::ast::{Kind, Role, Routed};
use crate::backends::boundary_facade::{
    BoundaryAliasUse, BoundaryAliasUses, BoundaryCallableHeadStage, BoundaryFacadeExecutionPlan,
    BoundaryFacadePlan, BoundaryFacadeSiteOwner, BoundaryHostBinding, BoundaryHostBindingOrigin,
    BoundaryHostTypeBinding, BoundaryNewtypePayloadPlan, BoundaryNominalDeclaration,
    BoundaryNominalDependencies, BoundaryPublicNewtypeInventoryEntry, CallableExecutionStage,
    CallablePresentationLayout, CallableValueStageLayout, FacadeBinderId, FacadeUse, FacadeUseId,
    PreparedBoundaryAlias, PreparedBoundaryCallableSite, PreparedBoundaryCallableSites,
    QualifiedTypeName, prepare_live_alias_display_argument, project_live_callable_aliases,
    project_live_declared_aliases, project_live_nominal_payload_aliases,
};
use crate::backends::js::emit as js;
use crate::backends::public_names::host_name_core;
use crate::backends::value_plan::{ValueDomainStep, ValuePlan, ValueUse, ValueUseId};
use crate::pass::resolve::Package;
use std::collections::{BTreeMap, BTreeSet};

use super::catalog_names::{CatalogKind, TypeCatalogNameHistory, TypeCatalogNames};

#[cfg(all(test, feature = "surface"))]
use crate::host_descriptor::exact_host_type_role;
#[cfg(all(test, feature = "surface"))]
type Type = crate::ast::Type<Routed>;
#[derive(Default)]
struct OpaqueTsTypes {
    nominal: BTreeMap<String, (Vec<Kind>, QualifiedTypeName)>,
    nominal_retained_at: BTreeMap<String, u32>,
    recursive_structural: BTreeSet<QualifiedTypeName>,
    recursive_structural_pending: BTreeSet<QualifiedTypeName>,
    recursive_structural_retained_at: BTreeMap<QualifiedTypeName, u32>,
    #[cfg(test)]
    recursive_structural_selection_steps: usize,
    structural_stack: Vec<String>,
    host_binding_origins: BTreeMap<QualifiedTypeName, BoundaryHostBindingOrigin>,
    live_semantic_nominals: BTreeSet<QualifiedTypeName>,
    source_aliases: BTreeMap<QualifiedTypeName, TsSourceAlias>,
    aliases_using_bindings: BTreeSet<QualifiedTypeName>,
    collect_alias_bindings: Option<TsAliasBindingUses>,
    alias_payloads: BTreeMap<QualifiedTypeName, std::sync::Arc<BoundaryAliasUses>>,
    active_retained_at: Option<u32>,
}

struct TsSourceAlias {
    declaration: String,
    arity: usize,
}

#[derive(Default)]
struct TsAliasBindingUses {
    direct: bool,
    aliases: BTreeSet<QualifiedTypeName>,
}

struct TsAliasBody {
    text: String,
    binders: Vec<String>,
    constraints: Vec<String>,
}

#[derive(Clone, Copy)]
struct TsNominalPresentation<'a> {
    declaration: &'a BoundaryNominalDeclaration,
    dependencies: &'a BoundaryNominalDependencies,
    layout: &'a CallablePresentationLayout,
}

impl OpaqueTsTypes {
    fn use_bindings(&mut self) {
        if let Some(uses) = &mut self.collect_alias_bindings {
            uses.direct = true;
        }
    }

    fn insert(&mut self, rendered: String, kinds: Vec<Kind>, semantic: &QualifiedTypeName) {
        self.nominal
            .insert(rendered.clone(), (kinds, semantic.clone()));
        if let Some(version) = self
            .active_retained_at
            .filter(|_| !self.live_semantic_nominals.contains(semantic))
        {
            self.mark_nominal_retained(&rendered, version);
        } else if self.live_semantic_nominals.contains(semantic) {
            self.nominal_retained_at.remove(&rendered);
        }
    }

    fn mark_nominal_retained(&mut self, name: &str, version: u32) {
        self.nominal_retained_at
            .entry(name.to_owned())
            .and_modify(|retained_at| *retained_at = (*retained_at).min(version))
            .or_insert(version);
    }

    fn insert_recursive_structural(&mut self, name: &QualifiedTypeName) {
        if self.recursive_structural.insert(name.clone()) {
            self.recursive_structural_pending.insert(name.clone());
        }
        if let Some(version) = self
            .active_retained_at
            .filter(|_| !self.live_semantic_nominals.contains(name))
        {
            self.recursive_structural_retained_at
                .entry(name.clone())
                .and_modify(|retained_at| *retained_at = (*retained_at).min(version))
                .or_insert(version);
        } else if self.live_semantic_nominals.contains(name) {
            self.recursive_structural_retained_at.remove(name);
        }
    }

    fn pop_next_recursive_structural(&mut self) -> Option<QualifiedTypeName> {
        let next = self.recursive_structural_pending.pop_first();
        #[cfg(test)]
        if next.is_some() {
            self.recursive_structural_selection_steps += 1;
        }
        next
    }
}

struct TsNames {
    handle: String,
    callable: String,
    poly: String,
    host_types: String,
    type_lambda: String,
    partial_type_lambda: String,
    apply: String,
    bind: String,
    type_error: String,
    types: String,
    source_alias_names: BTreeSet<String>,
}

/// Names for the TypeScript package handle and its host contract.
struct Brand {
    handle: String,
    host_ty: String,
}

impl Brand {
    fn derive(source_package: &str) -> Self {
        let handle = crate::backends::namespace::source_package_type_name(source_package);
        Self {
            host_ty: format!("{handle}Host"),
            handle,
        }
    }
}

impl TsNames {
    fn from_brand(brand: &Brand) -> Self {
        Self {
            handle: brand.handle.clone(),
            callable: format!("{}Callable", brand.handle),
            poly: format!("{}Poly", brand.handle),
            host_types: format!("{}HostTypes", brand.handle),
            type_lambda: format!("{}TypeLambda", brand.handle),
            partial_type_lambda: format!("{}PartialTypeLambda", brand.handle),
            apply: format!("{}Apply", brand.handle),
            bind: format!("{}Bind", brand.handle),
            type_error: format!("{}TypeError", brand.handle),
            types: format!("{}Types", brand.handle),
            source_alias_names: BTreeSet::new(),
        }
    }

    fn support_types(&self) -> [&str; 10] {
        [
            &self.handle,
            &self.callable,
            &self.poly,
            &self.host_types,
            &self.type_lambda,
            &self.partial_type_lambda,
            &self.apply,
            &self.bind,
            &self.type_error,
            &self.types,
        ]
    }

    fn alias_reserved(&self) -> BTreeSet<String> {
        self.support_types()
            .into_iter()
            .map(str::to_owned)
            .chain([format!("{}Host", self.handle), "B".to_owned()])
            .collect()
    }

    fn is_support_type(&self, name: &str) -> bool {
        self.support_types().contains(&name)
            || name.strip_suffix("Host") == Some(self.handle.as_str())
            || self.source_alias_names.contains(name)
    }
}

/// A `.d.ts` render failure. Mirrors the JS emitter's `EmitError`
/// shape so the build dispatcher reports both targets uniformly.
#[derive(Debug)]
pub struct EmitError {
    pub message: String,
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EmitError {}

/// Render the package's `<ns>.d.ts` skin: the natural-exact type protocol,
/// `<Handle>HostTypes`, the validated `<Handle>Host<B>` and `<Handle><B>`
/// aliases, `<Handle>Types<B>`, and the `create` factory.
/// The Kio package declaration names these types. For a module collection
/// with no package declaration, the caller supplies the source package name.
///
/// The `.js` that this `.d.ts` annotates is produced separately by the
/// JS emitter ([`crate::backends::js::emit::lower_package_to_factory_module`]),
/// byte-identical to `target=js`; the build dispatcher writes both.
pub fn lower_package_to_dts(
    package: &Package<Routed>,
    package_name: &str,
) -> Result<String, EmitError> {
    lower_package_to_dts_with_signature(package, package_name, None)
}

/// Render the declaration skin using validated signature chronology.
pub fn lower_package_to_dts_with_changelog(
    package: &Package<Routed>,
    package_name: &str,
    source: &str,
) -> Result<String, EmitError> {
    let declared_name = package
        .package_file()
        .map(|file| file.package_name.as_str());
    let file =
        crate::pass::parser::parse_signature_file(source, declared_name).map_err(|error| {
            EmitError {
                message: format!("cannot parse signature changelog: {}", error.diag().1),
            }
        })?;
    let policy = crate::backends::js::return_names::POLICY;
    let mut exports = crate::backends::js::return_names::export_history(package, &file);
    let mut hosts =
        crate::backends::return_names::ReturnNameHistory::host_retained(package, &file, policy);
    let mut catalog = TypeCatalogNameHistory::new(package, &file);
    let prefix = crate::sig::validate_signature_prefix_observed(&file, &mut |generation, epoch| {
        exports.observe(generation, epoch);
        hosts.observe(generation, epoch);
        catalog.observe(generation, epoch);
    })
    .map_err(|error| EmitError {
        message: format!("cannot replay signature changelog: {}", error.diag().1),
    })?;
    prefix.validate(&file).map_err(|error| EmitError {
        message: format!("cannot replay signature changelog: {}", error.diag().1),
    })?;
    let sealed = (file.version.saturating_sub(1), prefix.sealed());
    lower_package_to_dts_with_histories(
        package,
        package_name,
        Some(&sealed),
        &exports.finish(),
        &hosts
            .finish_checked()
            .map_err(|message| EmitError { message })?,
        &catalog
            .finish_checked()
            .map_err(|message| EmitError { message })?,
    )
}

/// Render a declaration skin whose sealed removals remain as optional,
/// deprecated Host properties with their exact frozen type dependencies.
/// Retained sites never contribute a package member or JavaScript dispatch
/// path.
pub fn lower_package_to_dts_with_signature(
    package: &Package<Routed>,
    package_name: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
) -> Result<String, EmitError> {
    lower_package_to_dts_with_history(package, package_name, sig, &[])
}

pub(crate) fn lower_package_to_dts_with_history(
    package: &Package<Routed>,
    package_name: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<String, EmitError> {
    lower_package_to_dts_with_histories(package, package_name, sig, history, &[], &[])
}

pub(crate) fn lower_package_to_dts_with_histories(
    package: &Package<Routed>,
    package_name: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    history: &[crate::backends::public_names::PublicNameDelta],
    host_history: &[crate::backends::public_names::PublicNameDelta],
    type_catalog_history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<String, EmitError> {
    let source_name = package
        .package_file()
        .map_or(package_name, |file| file.package_file.name.as_str());
    let brand = Brand::derive(source_name);
    let mut names = TsNames::from_brand(&brand);
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n");

    let prepared =
        PreparedBoundaryCallableSites::collect(package, sig.map(|(_, replayed)| replayed))
            .map_err(|error| {
                internal_type_error(&format!("TypeScript facade collection failed: {error}"))
            })?;
    let aliases = prepared
        .public_aliases(package, sig.map(|(_, replayed)| replayed))
        .map_err(|error| {
            internal_type_error(&format!(
                "TypeScript type alias preparation failed: {error}"
            ))
        })?;
    let source_stable_host_types = source_stable_host_types(&prepared);
    let catalog_names = TypeCatalogNames::new(
        source_stable_host_types
            .iter()
            .map(|binding| (binding.name(), CatalogKind::Host))
            .chain(
                prepared
                    .public_newtypes()
                    .chain(prepared.retained_public_newtypes())
                    .map(|newtype| (newtype.name(), CatalogKind::Newtype)),
            )
            .chain(aliases.keys().map(|name| (name, CatalogKind::Alias))),
        type_catalog_history,
        names.alias_reserved(),
    )
    .map_err(|message| internal_type_error(&message))?;
    names.source_alias_names.extend(
        aliases
            .keys()
            .map(|name| catalog_names.alias_name(name).to_owned()),
    );
    let rows = crate::backends::js::rows::prepare(&aliases, &prepared);
    let return_names = crate::backends::js::return_names::ReturnNames::with_aliases(
        &prepared,
        rows.iter().map(|row| row.name),
        history,
        crate::backends::js::return_names::POLICY,
    )
    .map_err(|message| internal_type_error(&message))?;
    let host_names = crate::backends::js::return_names::ReturnNames::host_with_retained(
        &prepared,
        host_history,
        crate::backends::js::return_names::POLICY,
    )
    .map_err(|message| internal_type_error(&message))?;
    let mut opaque_types = OpaqueTsTypes {
        host_binding_origins: prepared
            .host_bindings()
            .map(|binding| (binding.name().clone(), binding.origin()))
            .collect(),
        live_semantic_nominals: prepared
            .public_newtypes()
            .map(|declaration| declaration.name().clone())
            .chain(
                prepared
                    .sites()
                    .filter(|site| site.execution().is_some())
                    .flat_map(|site| site.nominals().declarations().map(|(name, _)| name.clone())),
            )
            .chain(
                aliases
                    .values()
                    .filter(|alias| alias.removed_at_version.is_none())
                    .flat_map(|alias| alias.nominals.declarations().map(|(name, _)| name.clone())),
            )
            .collect(),
        source_aliases: aliases
            .iter()
            .filter(|(_, alias)| alias.removed_at_version.is_none())
            .map(|(name, alias)| {
                (
                    name.clone(),
                    TsSourceAlias {
                        declaration: catalog_names.alias_name(name).to_owned(),
                        arity: alias.binders().len(),
                    },
                )
            })
            .collect(),
        ..OpaqueTsTypes::default()
    };
    let nominal_presentations = index_nominal_presentations(&prepared);
    let context = TsDeclarationContext {
        package,
        prepared: &prepared,
        names: &names,
    };
    collect_alias_binding_dependencies(&context, &aliases, &mut opaque_types)?;

    out.push_str(
        "// Import create to get started. Its documentation describes the host requirements.\n",
    );
    // An ambient module with only declaration modifiers implicitly exports
    // its other declarations too, including classes absent from the JS file.
    out.push_str("export {};\n");
    crate::backends::js::rows::render_tuple_views(
        &mut out,
        &prepared.product_view_widths(&aliases),
        true,
    );
    render_type_lambda_protocol(&brand, &names, &mut out);
    render_callable_protocol(&names, &mut out);
    // Source-owned members inside a namespace can shadow even the package's
    // own support types. These private references lie outside source names.
    out.push_str(&format!(
        "\ntype __KioCarrierBindings = {};\ntype __KioSelected<B extends __KioCarrierBindings> = __{}Errors<B> extends never ? B : never;\ntype __KioCarrierLambda<A extends readonly unknown[]> = {}<A>;\n",
        names.host_types, names.handle, names.type_lambda,
    ));
    render_host_types(package, &source_stable_host_types, &brand, &names, &mut out);
    render_host_interface(
        package,
        &prepared,
        &host_names,
        &brand,
        &names,
        &mut opaque_types,
        &mut out,
    )?;
    render_package_interface(
        &context,
        &rows,
        &return_names,
        &brand,
        &mut opaque_types,
        &mut out,
    )?;
    render_type_catalog(
        &context,
        &source_stable_host_types,
        &nominal_presentations,
        &aliases,
        &catalog_names,
        &mut opaque_types,
        &mut out,
    )?;
    render_recursive_structural_interfaces(
        package,
        &prepared,
        &nominal_presentations,
        &names,
        &mut opaque_types,
        &mut out,
    )?;
    render_opaque_type_declarations(package, &prepared, &opaque_types, &names, &mut out);
    render_create_package(&prepared, &brand, &names, &mut out);

    Ok(out)
}

fn render_callable_protocol(names: &TsNames, out: &mut String) {
    out.push_str(&format!(
        "\nexport type {callable}<A, R> = (value: A) => R;\n\nexport interface {poly}<Advance extends () => unknown> {{\n  advance: Advance;\n}}\n",
        callable = names.callable,
        poly = names.poly,
    ));
}

fn render_type_lambda_protocol(brand: &Brand, names: &TsNames, out: &mut String) {
    let private = format!("__{}", brand.handle);
    out.push_str(&format!(
        r#"
declare const {private}TypeErrorBrand: unique symbol;

export interface {error}<Message extends string> {{
  readonly [{private}TypeErrorBrand]: (message: Message) => Message;
}}

export interface {lambda}<Args extends readonly unknown[]> {{
  readonly arguments: Args;
  readonly __kio_type_lambda_variance?: (args: Args) => Args;
}}

interface {private}TypeLambdaLike {{
  readonly arguments: readonly unknown[];
}}

interface {private}CheckedPartial<
  Root,
  Prefix extends readonly unknown[],
  Remaining extends readonly unknown[],
> extends {lambda}<Remaining> {{
  readonly __kio_type_lambda_partial: readonly [Root, Prefix];
}}

export interface {partial}<
  Root extends {private}TypeLambdaLike,
  Prefix extends readonly unknown[],
  Remaining extends readonly unknown[],
> extends {private}CheckedPartial<Root, Prefix, Remaining> {{}}

interface {private}MissingTypeLambdaResult {{
  readonly {private}MissingTypeLambdaResult: unique symbol;
}}

interface {private}WrongArityTypeLambdaResult {{
  readonly {private}WrongArityTypeLambdaResult: unique symbol;
}}

interface {private}BindingArgument<Index extends number> {{
  readonly {private}BindingArgument: Index;
}}

type {private}IsAny<T> = 0 extends (1 & T) ? true : false;
type {private}IsNever<T> = [T] extends [never] ? true : false;
type {private}IsUnknown<T> = {private}IsAny<T> extends true
  ? false
  : unknown extends T
    ? true
    : false;

type {private}RawApply<F, Args extends readonly unknown[]> =
  F extends {{ readonly __kio_type_lambda_partial: readonly [infer Root, infer Prefix] }}
    ? {private}IsAny<Root> extends true
      ? {private}WrongArityTypeLambdaResult
      : {private}IsNever<Root> extends true
        ? {private}WrongArityTypeLambdaResult
        : Root extends {private}TypeLambdaLike
          ? {private}IsAny<Prefix> extends true
            ? {private}WrongArityTypeLambdaResult
            : {private}IsNever<Prefix> extends true
              ? {private}WrongArityTypeLambdaResult
              : Prefix extends readonly unknown[]
                ? {private}HasSameFlattenedArity<Root, readonly [...Prefix, ...Args]> extends true
                  ? {private}RawApply<Root, readonly [...Prefix, ...Args]>
                  : {private}WrongArityTypeLambdaResult
                : {private}WrongArityTypeLambdaResult
          : {private}WrongArityTypeLambdaResult
    : (F & {{ readonly arguments: Args }}) extends {{ readonly type: infer Result }}
      ? Result
      : {private}MissingTypeLambdaResult;

type {private}SameArity<
  Expected extends readonly unknown[],
  Actual extends readonly unknown[],
> = Expected extends readonly []
  ? Actual extends readonly []
    ? true
    : false
  : Expected extends readonly [unknown, ...infer ExpectedTail]
    ? Actual extends readonly [unknown, ...infer ActualTail]
      ? {private}SameArity<ExpectedTail, ActualTail>
      : false
    : false;

type {private}ArgumentSatisfies<Expected, Actual> = unknown extends Expected
  ? true
  : [Actual] extends [Expected]
    ? true
    : false;

type {private}ArgumentsSatisfy<
  Expected extends readonly unknown[],
  Actual extends readonly unknown[],
> = Expected extends readonly []
  ? Actual extends readonly []
    ? true
    : false
  : Expected extends readonly [infer ExpectedHead, ...infer ExpectedTail]
    ? Actual extends readonly [infer ActualHead, ...infer ActualTail]
      ? {private}ArgumentSatisfies<ExpectedHead, ActualHead> extends true
        ? {private}ArgumentsSatisfy<ExpectedTail, ActualTail>
        : false
      : false
    : false;

type {private}CheckedApplyResult<Result> = {private}IsAny<Result> extends true
  ? {error}<"type-lambda application resolved to any">
  : {private}IsUnknown<Result> extends true
    ? {error}<"type-lambda application resolved to unknown">
    : Result extends {private}WrongArityTypeLambdaResult
      ? {error}<"type-lambda application has the wrong argument arity">
      : Result extends {private}MissingTypeLambdaResult
        ? {error}<"type lambda has no concrete result">
        : Result;

export type {apply}<
  F,
  Args,
> = {private}IsAny<F> extends true
  ? {error}<"cannot apply any as a type lambda">
  : {private}IsNever<F> extends true
    ? {error}<"cannot apply never as a type lambda">
    : {private}IsUnknown<F> extends true
      ? {error}<"cannot apply unknown as a type lambda">
      : F extends {private}TypeLambdaLike
        ? {private}IsAny<Args> extends true
          ? {error}<"type-lambda arguments cannot be any">
          : {private}IsNever<Args> extends true
            ? {error}<"type-lambda arguments cannot be never">
            : {private}IsUnknown<Args> extends true
              ? {error}<"type-lambda arguments cannot be unknown">
              : Args extends readonly unknown[]
                ? {private}HasSameFlattenedArity<F, Args> extends true
                  ? {private}FlattenedArgumentsAccept<F, Args> extends true
                    ? {private}CheckedApplyResult<{private}RawApply<F, Args>>
                    : {error}<"type-lambda arguments do not satisfy the constructor constraints">
                  : {error}<"type-lambda application has the wrong argument arity">
                : {error}<"type-lambda arguments must be a readonly tuple">
        : {error}<"value is not a type lambda">;

type {private}DropPrefix<
  Remaining extends readonly unknown[],
  Prefix extends readonly unknown[],
> = Prefix extends readonly []
  ? readonly [...Remaining]
  : Prefix extends readonly [infer PrefixHead, ...infer PrefixTail]
    ? Remaining extends readonly [infer RemainingHead, ...infer RemainingTail]
      ? {private}ArgumentSatisfies<RemainingHead, PrefixHead> extends true
        ? {private}DropPrefix<RemainingTail, PrefixTail>
        : never
      : never
    : never;

type {private}PrefixWithinArity<
  Remaining extends readonly unknown[],
  Prefix extends readonly unknown[],
> = Prefix extends readonly []
  ? true
  : Prefix extends readonly [unknown, ...infer PrefixTail]
    ? Remaining extends readonly [unknown, ...infer RemainingTail]
      ? {private}PrefixWithinArity<RemainingTail, PrefixTail>
      : false
    : false;

type {private}ArgumentsOf<F> = F extends {{ readonly arguments: infer Args }}
  ? Args extends readonly unknown[]
    ? Args
    : never
  : never;

type {private}FlattenedArgumentsOf<F> = {private}IsAny<F> extends true
  ? never
  : {private}IsNever<F> extends true
    ? never
    : F extends {{ readonly __kio_type_lambda_partial: readonly [infer Root, infer Prefix] }}
      ? {private}IsAny<Prefix> extends true
        ? never
        : {private}IsNever<Prefix> extends true
          ? never
          : Prefix extends readonly unknown[]
            ? {private}DropPrefix<{private}FlattenedArgumentsOf<Root>, Prefix>
            : never
      : {private}ArgumentsOf<F>;

type {private}HasSameFlattenedArity<
  F,
  Args extends readonly unknown[],
> = {private}IsNever<{private}FlattenedArgumentsOf<F>> extends true
  ? false
  : {private}SameArity<{private}FlattenedArgumentsOf<F>, Args>;

type {private}FlattenedArgumentsAccept<
  F,
  Args extends readonly unknown[],
> = {private}IsNever<{private}FlattenedArgumentsOf<F>> extends true
  ? false
  : {private}ArgumentsSatisfy<{private}FlattenedArgumentsOf<F>, Args>;

type {private}FlattenedConstraintsEqual<
  F,
  Args extends readonly unknown[],
> = {private}FlattenedArgumentsAccept<F, Args> extends true
  ? {private}ArgumentsSatisfy<Args, {private}FlattenedArgumentsOf<F>>
  : false;

export type {bind}<
  F,
  Prefix,
> = {private}IsAny<F> extends true
  ? {error}<"cannot bind any as a type lambda">
  : {private}IsNever<F> extends true
    ? {error}<"cannot bind never as a type lambda">
    : {private}IsUnknown<F> extends true
      ? {error}<"cannot bind unknown as a type lambda">
      : F extends {private}TypeLambdaLike
        ? {private}IsAny<Prefix> extends true
          ? {error}<"type-lambda prefix cannot be any">
          : {private}IsNever<Prefix> extends true
            ? {error}<"type-lambda prefix cannot be never">
            : {private}IsUnknown<Prefix> extends true
              ? {error}<"type-lambda prefix cannot be unknown">
              : Prefix extends readonly unknown[]
                ? {private}PrefixWithinArity<{private}FlattenedArgumentsOf<F>, Prefix> extends true
                  ? {private}DropPrefix<{private}FlattenedArgumentsOf<F>, Prefix> extends infer Remaining
                    ? {private}IsNever<Remaining> extends true
                      ? {error}<"type-lambda prefix does not satisfy the constructor constraints">
                      : Remaining extends readonly [unknown, ...unknown[]]
                        ? {partial}<F, Prefix, Remaining>
                        : {error}<"type-lambda prefix must leave at least one argument">
                    : {error}<"invalid type-lambda prefix">
                  : {error}<"type-lambda prefix exceeds the constructor arity">
                : {error}<"type-lambda prefix must be a readonly tuple">
        : {error}<"value is not a type lambda">;
"#,
        error = names.type_error,
        lambda = names.type_lambda,
        partial = names.partial_type_lambda,
        apply = names.apply,
        bind = names.bind,
    ));
}

fn roleless_host_types<'a>(
    source_stable: &[&'a BoundaryHostBinding],
) -> Vec<&'a BoundaryHostBinding> {
    source_stable
        .iter()
        .copied()
        .filter(|declaration| matches!(declaration.binding(), BoundaryHostTypeBinding::Roleless))
        .collect()
}

fn source_stable_host_types(prepared: &PreparedBoundaryCallableSites) -> Vec<&BoundaryHostBinding> {
    let retained_nominals = prepared
        .sites()
        .filter(|site| site.retained().is_some())
        .flat_map(|site| site.nominals().declarations().map(|(name, _)| name.clone()))
        .collect::<BTreeSet<_>>();
    prepared
        .host_bindings()
        .filter(|binding| {
            matches!(binding.origin(), BoundaryHostBindingOrigin::Live)
                || retained_nominals.contains(binding.name())
        })
        .collect()
}

fn index_nominal_presentations(
    prepared: &PreparedBoundaryCallableSites,
) -> BTreeMap<QualifiedTypeName, TsNominalPresentation<'_>> {
    let mut indexed = BTreeMap::new();
    // A live declaration owns shared support presentation when history reaches
    // the same exact identity; the retained pass fills only missing entries.
    for live in [true, false] {
        for site in prepared
            .sites()
            .filter(|site| site.execution().is_some() == live)
        {
            for (name, declaration) in site.nominals().declarations() {
                indexed
                    .entry(name.clone())
                    .or_insert(TsNominalPresentation {
                        declaration,
                        dependencies: site.nominals(),
                        layout: site.presentation(),
                    });
            }
        }
    }
    indexed
}

fn retained_host_binding_version(binding: &BoundaryHostBinding) -> Option<u32> {
    match binding.origin() {
        BoundaryHostBindingOrigin::Live => None,
        BoundaryHostBindingOrigin::Retained { removed_at_version } => Some(removed_at_version),
    }
}

fn render_doc(out: &mut String, indent: &str, doc: Option<&crate::ast::DocComment>) {
    render_doc_body(out, indent, crate::backends::js::emit::property_doc(doc));
}

fn render_doc_body(out: &mut String, indent: &str, body: Option<String>) {
    if let Some(body) = body {
        let framed = super::super::doc::jsdoc(&body);
        for line in framed.lines() {
            out.push_str(indent);
            out.push_str(line);
            out.push('\n');
        }
    }
}

fn render_deprecated_jsdoc(out: &mut String, indent: &str, message: &str) {
    out.push_str(indent);
    out.push_str("/** @deprecated ");
    out.push_str(message);
    out.push_str(" */\n");
}

fn render_host_types(
    package: &Package<Routed>,
    source_stable: &[&BoundaryHostBinding],
    brand: &Brand,
    names: &TsNames,
    out: &mut String,
) {
    let declarations = roleless_host_types(source_stable);
    let mut by_module: BTreeMap<String, Vec<&BoundaryHostBinding>> = BTreeMap::new();
    for declaration in &declarations {
        // The descriptor already owns the canonical slash-separated module
        // path. It is exact declaration identity, unlike the runtime ABI key
        // whose spelling is optimized for property access. Nesting only
        // declaration leaves under this path makes additions monotone: a new
        // module or host type adds one key and cannot retarget an existing one.
        by_module
            .entry(ts_host_module_path(
                &declaration.name().module_segments().join("/"),
            ))
            .or_default()
            .push(declaration);
    }

    out.push_str(&format!("\nexport interface {} {{", names.host_types));
    if by_module.is_empty() {
        out.push_str("}\n");
    } else {
        out.push('\n');
        for (module, declarations) in &by_module {
            let module_is_retained = declarations
                .iter()
                .all(|declaration| retained_host_binding_version(declaration).is_some());
            if module_is_retained {
                render_deprecated_jsdoc(
                    out,
                    "  ",
                    &format!("Host module `{module}` is retained for removed host types."),
                );
            }
            out.push_str(&format!(
                "  readonly {}{}: {{\n",
                ts_property_key(module),
                if module_is_retained { "?" } else { "" }
            ));
            for declaration in declarations {
                render_doc(
                    out,
                    "    ",
                    super::super::boundary_docs::host_type(package, declaration),
                );
                let retained_at = retained_host_binding_version(declaration);
                let binding = if declaration.type_params().is_empty() {
                    "unknown".to_owned()
                } else {
                    let args = declaration
                        .type_params()
                        .iter()
                        .map(|parameter| type_lambda_argument_constraint(parameter.kind(), names))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{}<readonly [{args}]>", names.type_lambda)
                };
                if let Some(version) = retained_at {
                    render_deprecated_jsdoc(
                        out,
                        "    ",
                        &format!(
                            "Host type `{}.{}` was removed at v({version}).",
                            module,
                            declaration.name().name()
                        ),
                    );
                }
                out.push_str(&format!(
                    "    readonly {}{}: {binding};\n",
                    ts_property_key(&host_name_core(declaration.name().name())),
                    if retained_at.is_some() { "?" } else { "" }
                ));
            }
            out.push_str("  };\n");
        }
        out.push_str("}\n");
    }

    let private = format!("__{}", brand.handle);
    out.push_str(&format!(
        "\ntype {private}RejectBinding<Value, Name extends string> = {private}IsAny<Value> extends true\n  ? {}<`binding ${{Name}} cannot be any`>\n  : {private}IsNever<Value> extends true\n    ? {}<`binding ${{Name}} cannot be never`>\n    : {private}IsUnknown<Value> extends true\n      ? {}<`binding ${{Name}} must select a concrete type`>\n      : never;\n",
        names.type_error, names.type_error, names.type_error
    ));
    out.push_str(&format!(
        "\ntype {private}RejectConstructor<Value, Args extends readonly unknown[], Name extends string> =\n  {private}RejectBinding<Value, Name> extends never\n    ? Value extends {}<Args>\n      ? {private}FlattenedConstraintsEqual<Value, Args> extends true\n        ? {private}RawApply<Value, {{ [Index in keyof Args]: Index extends `${{infer N extends number}}` ? {private}BindingArgument<N> : Args[Index] }}> extends infer Result\n          ? {private}IsNever<Result> extends true\n            ? {}<`binding ${{Name}} resolves to never`>\n            : Result extends {private}WrongArityTypeLambdaResult\n              ? {}<`binding ${{Name}} has the wrong constructor arity`>\n              : Result extends {private}MissingTypeLambdaResult\n                ? {}<`binding ${{Name}} has no concrete result`>\n                : {private}IsAny<Result> extends true\n                  ? {}<`binding ${{Name}} resolves to any`>\n                  : {private}IsUnknown<Result> extends true\n                    ? {}<`binding ${{Name}} resolves to unknown`>\n                    : never\n          : never\n        : {}<`binding ${{Name}} has incompatible constructor constraints`>\n      : {}<`binding ${{Name}} has the wrong constructor arity`>\n    : {private}RejectBinding<Value, Name>;\n",
        names.type_lambda,
        names.type_error,
        names.type_error,
        names.type_error,
        names.type_error,
        names.type_error,
        names.type_error,
        names.type_error,
    ));

    out.push_str(&format!(
        "\ntype {private}BindingErrors<B extends {}> = ",
        names.host_types
    ));
    let live_declarations = declarations
        .iter()
        .copied()
        .filter(|declaration| matches!(declaration.origin(), BoundaryHostBindingOrigin::Live))
        .collect::<Vec<_>>();
    if live_declarations.is_empty() {
        out.push_str("never;\n");
    } else {
        let errors = live_declarations
            .iter()
            .map(|declaration| {
                let module = declaration.name().module_segments().join("/");
                let access = format!(
                    "B[{}][{}]",
                    ts_string_literal(&ts_host_module_path(&module)),
                    ts_string_literal(&host_name_core(declaration.name().name()))
                );
                let identity = format!("{}.{}", module, declaration.name().name());
                if declaration.type_params().is_empty() {
                    format!(
                        "{private}RejectBinding<{access}, {}>",
                        ts_string_literal(&identity)
                    )
                } else {
                    let args = declaration
                        .type_params()
                        .iter()
                        .map(|parameter| type_lambda_argument_constraint(parameter.kind(), names))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "{private}RejectConstructor<{access}, readonly [{args}], {}>",
                        ts_string_literal(&identity)
                    )
                }
            })
            .collect::<Vec<_>>();
        out.push_str(&errors.join(" |\n  "));
        out.push_str(";\n");
    }
    out.push_str(&format!(
        "\ntype {private}Errors<B extends {}> = {private}IsAny<B> extends true\n  ? {}<\"host-type bindings cannot be any\">\n  : {private}IsNever<B> extends true\n    ? {}<\"host-type bindings must be selected\">\n    : {private}BindingErrors<B>;\n",
        names.host_types, names.type_error, names.type_error
    ));
    if declarations.iter().any(|declaration| {
        matches!(
            declaration.origin(),
            BoundaryHostBindingOrigin::Retained { .. }
        )
    }) {
        render_deprecated_jsdoc(
            out,
            "\n",
            "Internal compatibility helper for removed host declarations.",
        );
        out.push_str(&format!(
            "type {private}RetainedHostBinding<B, Module extends globalThis.PropertyKey, Name extends globalThis.PropertyKey> =\n  Module extends keyof B\n    ? globalThis.NonNullable<B[Module]> extends infer Bindings\n      ? Name extends keyof Bindings\n        ? globalThis.NonNullable<Bindings[Name]>\n        : unknown\n      : unknown\n    : unknown;\n"
        ));
    }
}

struct TsDeclarationContext<'a> {
    package: &'a Package<Routed>,
    prepared: &'a PreparedBoundaryCallableSites,
    names: &'a TsNames,
}

/// A public type path has the same owner at declaration and use sites.
/// The type-only namespace merges with an existing exported type. Keeping
/// every owner component separate distinguishes e.g. a_b from a/b.
struct TypePath {
    module: String,
    name: String,
}

impl TypePath {
    fn owned(root: &str, name: &QualifiedTypeName) -> Self {
        let mut module = root.to_owned();
        for segment in name.module_segments() {
            module.push('.');
            module.push_str(&crate::backends::namespace::title_case(segment));
        }
        Self {
            module,
            name: host_name_core(name.name()),
        }
    }

    fn reference(&self) -> String {
        format!("{}.{}", self.module, self.name)
    }

    /// A consumer exporting an inferred value must be able to name the type
    /// without importing our class, its constructor or a recursive helper.
    fn declare(
        &self,
        private: &str,
        uses_bindings: bool,
        kinds: &[Kind],
        doc: Option<&crate::ast::DocComment>,
        retained: Option<u32>,
        out: &mut String,
    ) {
        let mut binders = uses_bindings
            .then(|| "B extends __KioCarrierBindings".to_owned())
            .into_iter()
            .collect::<Vec<_>>();
        // Keep the outer alias intact for declaration emit. An invalid map
        // must never select a compatible binding in an invariant carrier.
        let mut arguments = uses_bindings
            .then(|| "__KioSelected<B>".to_owned())
            .into_iter()
            .collect::<Vec<_>>();
        for (index, kind) in kinds.iter().enumerate() {
            let argument = format!("T{index}");
            binders.push(if matches!(kind, Kind::Star) {
                argument.clone()
            } else {
                format!(
                    "{argument} extends {}",
                    lambda_constraint(kind, "__KioCarrierLambda")
                )
            });
            arguments.push(argument);
        }
        out.push_str(&format!("\nexport declare namespace {} {{\n", self.module));
        render_doc(out, "  ", doc);
        if let Some(version) = retained {
            render_deprecated_jsdoc(
                out,
                "  ",
                &format!("Retained only for host declarations removed at v({version})."),
            );
        }
        out.push_str(&format!(
            "  type {} = {};\n}}\n",
            ts_type_application(&self.name, &binders),
            ts_type_application(private, &arguments),
        ));
    }
}

/// Project the validated record under its public name. This keeps inferred
/// declaration output compact even for packages with many exported members,
/// without exposing an unchecked specialization of a private interface.
fn render_checked_record(out: &mut String, names: &TsNames, public: &str, suffix: &str) {
    let private = format!("__{}", names.handle);
    let checked = format!("{private}Checked{suffix}");
    let bindings = &names.host_types;
    out.push_str(&format!(
        "\ntype {checked}<B extends {bindings}> =\n  {private}Errors<B> extends never ? {private}{suffix}<B> : {private}Errors<B>;\n\nexport type {public}<B extends {bindings} = {bindings}> = {{\n  [Key in keyof {checked}<B>]: {checked}<B>[Key];\n}};\n"
    ));
}

// A rejected selection passes never to the private witness. Returning
// unknown then makes Apply and host selection reject even a result
// independent of B, including in packages with different private brands.
fn checked_witness_result(result: &str) -> String {
    format!("[B] extends [never] ? unknown : {result}")
}

fn render_type_catalog(
    context: &TsDeclarationContext<'_>,
    source_stable: &[&BoundaryHostBinding],
    nominal_presentations: &BTreeMap<QualifiedTypeName, TsNominalPresentation<'_>>,
    aliases: &BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
    catalog_names: &TypeCatalogNames,
    opaque_types: &mut OpaqueTsTypes,
    out: &mut String,
) -> Result<(), EmitError> {
    let TsDeclarationContext {
        package,
        prepared,
        names,
    } = *context;
    let private = format!("__{}", names.handle);
    type CatalogEntry<'a> = (String, Option<u32>, Option<&'a crate::ast::DocComment>);
    let mut by_module: BTreeMap<String, BTreeMap<String, CatalogEntry<'_>>> = BTreeMap::new();
    for declaration in source_stable {
        let module = declaration.name().module_segments().join("/");
        let retained_at = retained_host_binding_version(declaration);
        let ty = match declaration.binding() {
            BoundaryHostTypeBinding::Role(role) => role_to_ts_type(role).to_owned(),
            BoundaryHostTypeBinding::Roleless if retained_at.is_some() => format!(
                "{private}RetainedHostBinding<B, {}, {}>",
                ts_string_literal(&ts_host_module_path(&module)),
                ts_string_literal(&host_name_core(declaration.name().name()))
            ),
            BoundaryHostTypeBinding::Roleless => format!(
                "B[{}][{}]",
                ts_string_literal(&ts_host_module_path(&module)),
                ts_string_literal(&host_name_core(declaration.name().name()))
            ),
        };
        let (module_key, name_key) = catalog_names.name(declaration.name(), CatalogKind::Host);
        by_module.entry(module_key).or_default().insert(
            name_key,
            (
                ty,
                retained_at,
                super::super::boundary_docs::host_type(package, declaration),
            ),
        );
    }

    let catalog_newtypes = prepared
        .public_newtypes()
        .map(|declaration| {
            (
                declaration,
                None,
                super::super::boundary_docs::newtype(package, declaration),
            )
        })
        .chain(prepared.retained_public_newtypes().map(|declaration| {
            (
                declaration,
                prepared.retained_public_newtype_removed_at(declaration.name()),
                None,
            )
        }))
        .collect::<Vec<_>>();
    for (declaration, retained_at, doc) in catalog_newtypes {
        let module = declaration.name().module_segments().join("/");
        let ty = if declaration.type_params().is_empty() {
            render_catalog_newtype(
                context,
                declaration,
                &[],
                retained_at,
                nominal_presentations,
                opaque_types,
            )?
        } else {
            let witness = newtype_witness_name(names, declaration.name());
            let alias = format!(
                "__{}Newtype_H{}",
                names.handle,
                js::encoded_newtype_identity(&module, declaration.name().name())
            );
            let args = (0..declaration.type_params().len())
                .map(|index| catalog_binder(index, names))
                .collect::<Vec<_>>();
            let result = render_catalog_newtype(
                context,
                declaration,
                &args,
                retained_at,
                nominal_presentations,
                opaque_types,
            )?;
            let constraints = declaration
                .type_params()
                .iter()
                .map(|parameter| type_lambda_argument_constraint(parameter.kind(), names))
                .collect::<Vec<_>>()
                .join(", ");
            let generic_parameters = declaration
                .type_params()
                .iter()
                .enumerate()
                .map(|(index, parameter)| {
                    let binder = args[index].clone();
                    if matches!(parameter.kind(), Kind::Star) {
                        binder
                    } else {
                        format!(
                            "{binder} extends {}",
                            type_lambda_argument_constraint(parameter.kind(), names)
                        )
                    }
                })
                .collect::<Vec<_>>();
            let witness_arguments = (0..declaration.type_params().len())
                .map(|index| format!("this[\"arguments\"][{index}]"))
                .collect::<Vec<_>>()
                .join(", ");
            if let Some(version) = retained_at {
                out.push('\n');
                render_deprecated_jsdoc(
                    out,
                    "",
                    &format!(
                        "Host type carrier `{}.{}` was removed at v({version}).",
                        module,
                        declaration.name().name()
                    ),
                );
            }
            render_doc(out, "", doc);
            out.push_str(&format!(
                "{}type {alias}<B extends {}, {}> = {result};\n\n",
                if retained_at.is_some() { "" } else { "\n" },
                names.host_types,
                generic_parameters.join(", "),
            ));
            if let Some(version) = retained_at {
                render_deprecated_jsdoc(
                    out,
                    "",
                    &format!(
                        "Host type carrier `{}.{}` was removed at v({version}).",
                        module,
                        declaration.name().name()
                    ),
                );
            }
            render_doc(out, "", doc);
            let result = checked_witness_result(&format!("{alias}<B, {witness_arguments}>"));
            out.push_str(&format!(
                "interface {witness}<B extends {}> extends {}<readonly [{constraints}]> {{\n  readonly type: {result};\n}}\n",
                names.host_types,
                names.type_lambda,
            ));
            let path = TypePath::owned(&names.type_lambda, declaration.name());
            path.declare(&witness, true, &[], doc, retained_at, out);
            format!("{}<B>", path.reference())
        };
        let (module_key, name_key) = catalog_names.name(declaration.name(), CatalogKind::Newtype);
        by_module
            .entry(module_key)
            .or_default()
            .insert(name_key, (ty, retained_at, doc));
    }
    for (name, alias) in aliases {
        let ty = render_catalog_alias(
            context,
            name,
            catalog_names.alias_name(name),
            alias,
            opaque_types,
            out,
        )?;
        let (module_key, name_key) = catalog_names.name(name, CatalogKind::Alias);
        by_module
            .entry(module_key)
            .or_default()
            .insert(name_key, (ty, alias.removed_at_version, None));
    }

    out.push_str(&format!(
        "\ninterface {private}Types<B extends {}> {{",
        names.host_types
    ));
    if by_module.is_empty() {
        out.push_str("}\n");
    } else {
        out.push('\n');
        for (module, declarations) in by_module {
            let module_is_retained = declarations
                .values()
                .all(|(_, retained_at, _)| retained_at.is_some());
            if module_is_retained {
                render_deprecated_jsdoc(
                    out,
                    "  ",
                    &format!("Module `{module}` is retained only for removed host signatures."),
                );
            }
            out.push_str(&format!("  readonly {}: {{\n", ts_property_key(&module)));
            for (name, (ty, retained_at, doc)) in declarations {
                render_doc(out, "    ", doc);
                if let Some(version) = retained_at {
                    render_deprecated_jsdoc(
                        out,
                        "    ",
                        &format!(
                            "Type `{module}.{name}` is retained only for host declarations removed at v({version})."
                        ),
                    );
                }
                out.push_str(&format!("    readonly {}: {ty};\n", ts_property_key(&name)));
            }
            out.push_str("  };\n");
        }
        out.push_str("}\n");
    }
    render_checked_record(out, names, &names.types, "Types");
    Ok(())
}

fn source_alias_witness_name(names: &TsNames, name: &QualifiedTypeName) -> String {
    let module = name.module_segments().join("/");
    let exact = js::encoded_newtype_identity(&module, name.name());
    format!("__{}SourceAliasWitness_H{exact}", names.handle)
}

fn render_catalog_alias(
    context: &TsDeclarationContext<'_>,
    name: &QualifiedTypeName,
    declaration: &str,
    alias: &PreparedBoundaryAlias,
    opaque_types: &mut OpaqueTsTypes,
    out: &mut String,
) -> Result<String, EmitError> {
    let names = context.names;
    let uses_bindings = opaque_types.aliases_using_bindings.contains(name);
    let TsAliasBody {
        text,
        binders,
        constraints,
    } = render_declared_alias_body(context, name, alias, opaque_types)?;
    let parameters = uses_bindings
        .then(|| format!("B extends {}", names.host_types))
        .into_iter()
        .chain(binders)
        .collect::<Vec<_>>();
    out.push('\n');
    if alias.removed_at_version.is_some() {
        render_deprecated_jsdoc(out, "", "Retained only for removed host signatures.");
    }
    out.push_str(&format!(
        "export type {} = {text};\n",
        ts_type_application(declaration, &parameters)
    ));
    if constraints.is_empty() {
        return Ok(ts_type_application(
            declaration,
            &binding_argument(uses_bindings),
        ));
    }
    let witness = source_alias_witness_name(names, name);
    let mut arguments = binding_argument(uses_bindings);
    arguments.extend((0..constraints.len()).map(|index| format!("this[\"arguments\"][{index}]")));
    if alias.removed_at_version.is_some() {
        render_deprecated_jsdoc(out, "", "Retained only for removed host signatures.");
    }
    let witness_parameters = uses_bindings.then(|| format!("B extends {}", names.host_types));
    let mut result = ts_type_application(declaration, &arguments);
    if uses_bindings {
        result = checked_witness_result(&result);
    }
    out.push_str(&format!(
        "interface {} extends {}<readonly [{}]> {{\n  readonly type: {result};\n}}\n",
        ts_type_application(&witness, witness_parameters.as_slice()),
        names.type_lambda,
        constraints.join(", "),
    ));
    let path = TypePath {
        module: declaration.to_owned(),
        name: "Constructor".to_owned(),
    };
    path.declare(
        &witness,
        uses_bindings,
        &[],
        None,
        alias.removed_at_version,
        out,
    );
    Ok(ts_type_application(
        &path.reference(),
        &binding_argument(uses_bindings),
    ))
}

fn binding_argument(uses_bindings: bool) -> Vec<String> {
    uses_bindings.then(|| "B".to_owned()).into_iter().collect()
}

fn ts_type_application(name: &str, args: &[String]) -> String {
    if args.is_empty() {
        name.to_owned()
    } else {
        format!("{name}<{}>", args.join(", "))
    }
}

fn collect_alias_binding_dependencies(
    context: &TsDeclarationContext<'_>,
    aliases: &BTreeMap<QualifiedTypeName, PreparedBoundaryAlias>,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<(), EmitError> {
    // Follow the displayed references. An exact source argument can remain
    // visible even when expansion erases it from the canonical value plan.
    let mut dependents = BTreeMap::<_, Vec<_>>::new();
    let mut pending = Vec::new();
    for (name, alias) in aliases {
        opaque_types.collect_alias_bindings = Some(TsAliasBindingUses::default());
        render_declared_alias_body(context, name, alias, opaque_types)?;
        let uses = opaque_types
            .collect_alias_bindings
            .take()
            .expect("collecting alias uses");
        if uses.direct {
            pending.push(name.clone());
        }
        for dependency in uses.aliases {
            dependents.entry(dependency).or_default().push(name.clone());
        }
    }
    while let Some(name) = pending.pop() {
        if opaque_types.aliases_using_bindings.insert(name.clone()) {
            pending.extend(dependents.remove(&name).into_iter().flatten());
        }
    }
    Ok(())
}

fn render_declared_alias_body(
    context: &TsDeclarationContext<'_>,
    name: &QualifiedTypeName,
    alias: &PreparedBoundaryAlias,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<TsAliasBody, EmitError> {
    let TsDeclarationContext {
        package,
        prepared,
        names,
    } = *context;
    let mut scope = TsFacadeScope::default();
    let mut parameters = Vec::new();
    let mut constraints = Vec::new();
    for id in alias.binders() {
        let binder = alias.values.binder(id);
        parameters.push(scope.bind(id, &binder.name, &binder.kind, names));
        constraints.push(type_lambda_argument_constraint(&binder.kind, names));
    }
    let projection = if alias.removed_at_version.is_none() {
        project_live_declared_aliases(package, name, alias, |name| {
            opaque_types.source_aliases.contains_key(name)
        })
    } else {
        BoundaryAliasUses::default()
    };
    let context = TsFacadeRenderContext {
        plan: &alias.plan,
        values: &alias.values,
        execution: &alias.execution,
        transparent_payloads: &alias.transparent_payloads,
        nominals: &alias.nominals,
        names,
        scope: &scope,
        alias_display: if alias.removed_at_version.is_none() {
            TsAliasDisplay::Occurrences {
                aliases: &projection,
                package,
                prepared,
            }
        } else {
            TsAliasDisplay::None
        },
    };
    Ok(TsAliasBody {
        text: render_value_use(context, alias.values.root(), opaque_types)?,
        binders: parameters,
        constraints,
    })
}

fn render_catalog_newtype(
    context: &TsDeclarationContext<'_>,
    inventory: &BoundaryPublicNewtypeInventoryEntry,
    args: &[String],
    retained_at: Option<u32>,
    nominal_presentations: &BTreeMap<QualifiedTypeName, TsNominalPresentation<'_>>,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    let TsDeclarationContext {
        package,
        prepared,
        names,
    } = *context;
    let name = inventory.name();
    if args.len() != inventory.type_params().len() {
        return Err(internal_type_error(
            "type catalog newtype application disagrees with its declaration arity",
        ));
    }
    let carrier = opaque_ts_type_name(&name.module_segments().join("/"), name.name());
    let dependency = nominal_presentations.get(name).copied();
    let recursive = dependency.is_some_and(|dependency| {
        dependency
            .declaration
            .public_structural_payload()
            .is_some_and(|payload| {
                transparent_payload_is_recursive(name, payload, dependency.dependencies)
            })
    });
    if inventory.surface().uses_nominal_carrier()
        || !inventory.existential_params().is_empty()
        || recursive
    {
        opaque_types.insert(
            carrier.clone(),
            inventory
                .type_params()
                .iter()
                .map(|parameter| parameter.kind().clone())
                .collect(),
            name,
        );
        if let Some(version) =
            retained_at.filter(|_| !opaque_types.live_semantic_nominals.contains(name))
        {
            opaque_types.mark_nominal_retained(&carrier, version);
        }
        let mut all = vec!["B".to_owned()];
        all.extend(args.iter().cloned());
        return Ok(format!(
            "{}<{}>",
            TypePath::owned(&names.types, name).reference(),
            all.join(", ")
        ));
    }
    let Some(dependency) = dependency else {
        return Err(internal_type_error(
            "payload-visible public newtype has no prepared member dependency",
        ));
    };
    let BoundaryNominalDeclaration::Newtype {
        transparent_payload: Some(payload),
        ..
    } = dependency.declaration
    else {
        return Err(internal_type_error(
            "payload-visible public newtype has no prepared member dependency",
        ));
    };
    let dependencies = dependency.dependencies;
    let presentation_layout = dependency.layout;
    let payload_presentation = presentation_layout
        .transparent_payload(name)
        .ok_or_else(|| {
            internal_type_error("type catalog newtype has no payload presentation layout")
        })?;
    opaque_types.structural_stack.push(carrier.clone());
    let scope = TsFacadeScope::default();
    let context = TsFacadeRenderContext {
        plan: payload.facade(),
        values: payload.value_plan(),
        execution: payload_presentation,
        transparent_payloads: presentation_layout.transparent_payloads(),
        nominals: dependencies,
        names,
        scope: &scope,
        alias_display: if retained_at.is_some() {
            TsAliasDisplay::None
        } else {
            TsAliasDisplay::Package { package, prepared }
        },
    };
    let rendered = render_newtype_payload(
        context,
        name,
        payload,
        args,
        payload_presentation,
        opaque_types,
    );
    let popped = opaque_types.structural_stack.pop();
    debug_assert_eq!(popped.as_deref(), Some(carrier.as_str()));
    Ok(format!(
        "{{ {}: {} }}",
        ts_property_key(&host_name_core(name.name())),
        rendered?
    ))
}

fn internal_type_error(message: &str) -> EmitError {
    EmitError {
        message: format!("internal TypeScript emitter error: {message}"),
    }
}

fn type_lambda_argument_constraint(kind: &Kind, names: &TsNames) -> String {
    lambda_constraint(kind, &names.type_lambda)
}

fn lambda_constraint(kind: &Kind, lambda: &str) -> String {
    match kind {
        Kind::Star => "unknown".to_owned(),
        Kind::Arrow(_, _) => {
            let args = kind_argument_domains(kind)
                .into_iter()
                .map(|domain| lambda_constraint(domain, lambda))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{lambda}<readonly [{args}]>")
        }
    }
}

fn kind_argument_domains(kind: &Kind) -> Vec<&Kind> {
    let mut domains = Vec::new();
    let mut remaining = kind;
    while let Kind::Arrow(domain, codomain) = remaining {
        domains.push(domain.as_ref());
        remaining = codomain;
    }
    domains
}

// =========================================================================
/// The TS type for a `role(...)` atomic, per `specs/backends/ts.md`
/// § FFI surface. Narrow integers and floats are JS `number`; wide
/// integers (`i64` / `i128` / `u64` / `u128`) are JS `bigint`; `str` is
/// `string`; `bool` is `boolean`. This is the TS view of the JS value
/// shape in `specs/backends/js.md` § Atomic types.
fn role_to_ts_type(role: Role) -> &'static str {
    match role {
        Role::Str => "string",
        Role::Bool => "boolean",
        Role::I8
        | Role::I16
        | Role::I32
        | Role::U8
        | Role::U16
        | Role::U32
        | Role::F32
        | Role::F64 => "number",
        Role::I64 | Role::I128 | Role::U64 | Role::U128 => "bigint",
    }
}

// =========================================================================
// Surface tree — nested package namespaces
// =========================================================================

/// A leaf of the package surface: either an exported `pub fn` (a typed
/// arrow) or a `pub newtype` namespace object (a map of typed members).
enum SurfaceLeaf {
    /// An exported `pub fn`'s arrow type, e.g. `(p0: string) => null`.
    Fn(String),
    /// A `pub newtype`'s namespace — member name → its arrow type.
    Namespace(BTreeMap<String, String>),
}

/// Tree of the package's exported surface: each path segment (the
/// module path, then the item leaf) nests a level. Leaves are typed
/// members; interior nodes are nested object types. Mirrors the JS
/// emitter's `ReturnTree`, byte-stable via `BTreeMap` ordering.
#[derive(Default)]
struct SurfaceTree {
    entries: BTreeMap<String, SurfaceEntry>,
}

enum SurfaceEntry {
    Leaf(SurfaceLeaf, Option<String>),
    Subtree(SurfaceTree),
}

impl SurfaceTree {
    /// Insert `leaf` at a role-framed facade `path`.
    fn insert(&mut self, path: &[String], leaf: SurfaceLeaf, doc: Option<String>) {
        debug_assert!(!path.is_empty());
        if path.len() == 1 {
            assert!(
                self.entries
                    .insert(
                        path[0].clone(),
                        SurfaceEntry::Leaf(leaf, doc.map(|doc| super::super::doc::jsdoc(&doc)))
                    )
                    .is_none(),
                "resolved facade path is unique"
            );
            return;
        }
        let entry = self
            .entries
            .entry(path[0].clone())
            .or_insert_with(|| SurfaceEntry::Subtree(SurfaceTree::default()));
        let SurfaceEntry::Subtree(sub) = entry else {
            unreachable!("role-framed facade path cannot cross a value leaf")
        };
        sub.insert(&path[1..], leaf, doc);
    }

    /// Render the tree as a TS object type literal at `depth`
    /// indentation. Leaves render as members; subtrees nest.
    fn render(&self, out: &mut String, depth: usize) {
        if self.entries.is_empty() {
            out.push_str("{}");
            return;
        }
        let indent = "  ".repeat(depth + 1);
        let close_indent = "  ".repeat(depth);
        out.push_str("{\n");
        for (key, entry) in &self.entries {
            if let SurfaceEntry::Leaf(_, Some(doc)) = entry {
                for line in doc.lines() {
                    out.push_str(&indent);
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out.push_str(&indent);
            out.push_str(&ts_property_key(key));
            out.push_str(": ");
            match entry {
                SurfaceEntry::Leaf(SurfaceLeaf::Fn(arrow), _) => {
                    out.push_str(arrow);
                    out.push_str(";\n");
                }
                SurfaceEntry::Leaf(SurfaceLeaf::Namespace(members), _) => {
                    out.push_str("{\n");
                    let member_indent = "  ".repeat(depth + 2);
                    for (name, arrow) in members {
                        out.push_str(&member_indent);
                        out.push_str(&ts_property_key(name));
                        out.push_str(": ");
                        out.push_str(arrow);
                        out.push_str(";\n");
                    }
                    out.push_str(&indent);
                    out.push_str("};\n");
                }
                SurfaceEntry::Subtree(sub) => {
                    sub.render(out, depth + 1);
                    out.push_str(";\n");
                }
            }
        }
        out.push_str(&close_indent);
        out.push('}');
    }
}

// =========================================================================
// TS identifier / key rendering
// =========================================================================

/// Render an object-property key for a TS type literal: a bare
/// identifier when legal, else a quoted string-literal key. The
/// step-2 qualified FFI spelling (`<modulepath>.<F>`) carries a `.`,
/// which TS accepts only as a quoted key — the same rule the JS
/// emitter applies to object keys (`specs/backends/js.md` § FFI keys for
/// newtype slots).
fn ts_property_key(key: &str) -> String {
    if is_legal_ts_identifier(key) {
        key.to_owned()
    } else {
        format!("\"{}\"", key.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn ts_string_literal(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
    )
}

pub(super) fn ts_host_module_path(source: &str) -> String {
    source
        .split('/')
        .map(host_name_core)
        .collect::<Vec<_>>()
        .join("/")
}

/// `true` when `s` is a legal bare TypeScript identifier (the ASCII
/// subset Kio item names occupy). TS additionally accepts reserved
/// words in property / member positions, so no reserved-word mangling
/// is needed — the same property-position rule as the JS backend
/// (`specs/backends/js.md` § Item naming).
fn is_legal_ts_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

#[cfg(all(test, feature = "surface"))]
mod tests {
    use super::*;
    use crate::pass::parser::{parse, parse_package_file};
    use crate::pass::resolve::PackageFileEntry;
    use crate::pass::structural_recovery;
    use std::path::{Path, PathBuf};

    fn module_file_path(module: &crate::ast::Module<crate::ast::Surface>) -> PathBuf {
        let segs = &module.path.segments;
        let mut path = PathBuf::new();
        for seg in &segs[..segs.len().saturating_sub(1)] {
            path.push(&seg.name);
        }
        let stem = segs.last().map(|s| s.name.as_str()).unwrap_or("module");
        path.push(format!("{stem}.kio"));
        path
    }

    /// Compile module sources + a package file through the full
    /// pipeline to `Package<Routed>` — the phase
    /// [`lower_package_to_dts`] consumes. The TS renderer needs the
    /// typed form (host types, exports), so this runs the real typer
    /// rather than the lowering-only bypass the JS unit tests use.
    fn build_package(name: &str, srcs: &[&str], package_file_src: &str) -> Package<Routed> {
        use crate::pass::full::FullPipeline;
        use crate::pass::typecheck_full::check_package;
        use crate::pipeline::Pipeline;

        let parsed_modules: Vec<(PathBuf, _)> = srcs
            .iter()
            .map(|src| {
                let parsed = parse(src).expect("parse");
                (module_file_path(&parsed), parsed)
            })
            .collect();
        let parsed_package_file =
            parse_package_file(&format!("pkg {name};\n{package_file_src}"), None)
                .expect("parse package file");
        let (lowered_modules, lowered_package_file) =
            FullPipeline::lower_package(parsed_modules, Some(parsed_package_file))
                .expect("lower_package");
        let package_file_entry = lowered_package_file.map(|e| PackageFileEntry {
            file_path: PathBuf::from(format!("{name}.pkg.kio")),
            package_name: name.to_owned(),
            package_file: e,
        });
        let pkg = crate::pass::resolve::Package::build(
            Path::new(""),
            lowered_modules,
            package_file_entry,
        )
        .expect("build");
        pkg.resolve_imports().expect("resolve_imports");
        pkg.check_in_body_resolution().expect("body resolution");
        let prime = check_package(&pkg).expect("typecheck");
        let enriched = structural_recovery::recover_package(&prime);
        crate::pass::route::route_package(&enriched)
    }

    #[test]
    fn recursive_structural_worklist_eliminates_ordered_rescans() {
        const DECLARATIONS: usize = 128;
        let mut types = OpaqueTsTypes::default();
        let names = (0..DECLARATIONS)
            .map(|index| {
                QualifiedTypeName::new(
                    vec!["recursive".to_owned()],
                    format!("Declaration{index:03}"),
                )
                .expect("test identity is valid")
            })
            .collect::<Vec<_>>();

        let former_selection = || {
            let mut discovered = names.iter().step_by(2).cloned().collect::<BTreeSet<_>>();
            let mut emitted = BTreeSet::new();
            let mut selected = Vec::new();
            let mut candidate_visits = 0;
            loop {
                let next = discovered.iter().find_map(|name| {
                    candidate_visits += 1;
                    (!emitted.contains(name)).then(|| name.clone())
                });
                let Some(name) = next else {
                    break;
                };
                emitted.insert(name.clone());
                selected.push(name);
                if selected.len() == 1 {
                    // This is the former rescan path's equivalent of one
                    // rendered interface discovering the complete closure.
                    discovered.extend(names.iter().cloned());
                }
            }
            (selected, candidate_visits)
        };

        let (former_selected, former_candidate_visits) = former_selection();
        for name in names.iter().step_by(2) {
            types.insert_recursive_structural(name);
        }

        let mut selected = Vec::new();
        while let Some(name) = types.pop_next_recursive_structural() {
            selected.push(name);
            if selected.len() == 1 {
                // Rendering one interface may discover more recursive
                // declarations, including identities already seen.
                for name in &names {
                    types.insert_recursive_structural(name);
                }
            }
        }

        assert_eq!(selected, names);
        assert_eq!(former_selected, selected);
        assert_eq!(former_candidate_visits, 8_384);
        assert_eq!(
            types.recursive_structural_selection_steps, DECLARATIONS,
            "each recursive declaration must take exactly one worklist extraction",
        );
    }

    fn retained_carrier_signature() -> (u32, crate::sig::ReplayedInterface) {
        let source = r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Box[A];
        host type Unused[A];
        host fn old(value: Box[Token[.]]) -> Box[Token[.]];
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Token[A]: A { pub mk; get } };
      };
    };
  };
}

v(2) {
  breaking {
    remove {
      api.Token;
    };
  };
  nonbreaking {
    remove {
      api.Box;
      api.Unused;
      api.old;
    };
  };
}
"#;
        retained_signature(source, "retained TypeScript fixture")
    }

    fn retained_transparent_payload_signature() -> (u32, crate::sig::ReplayedInterface) {
        let source = r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Str role(str);
        host fn old(value: Token[Str]) -> Token[Str];
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Token[A]: A { pub mk; pub get } };
      };
    };
  };
}

v(2) {
  breaking {
    remove {
      api.Token;
    };
  };
  nonbreaking {
    remove {
      api.old;
    };
  };
}
"#;
        retained_signature(source, "retained transparent TypeScript fixture")
    }

    fn retained_unsaturated_transparent_signature() -> (u32, crate::sig::ReplayedInterface) {
        let source = r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Str role(str);
        host fn old(value: Lift[Wrap]) -> Lift[Wrap];
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Lift[*F]: F[Str] { pub mk; pub get } };
        pub type { Wrap[A]: A { pub mk; pub get } };
      };
    };
  };
}

v(2) {
  breaking {
    remove {
      api.Lift;
      api.Wrap;
    };
  };
  nonbreaking {
    remove {
      api.old;
    };
  };
}
"#;
        retained_signature(source, "retained unsaturated TypeScript fixture")
    }

    fn reintroduced_host_signature() -> (u32, crate::sig::ReplayedInterface) {
        let source = r#"sig pkg v(3);
v(1) {
  breaking {
    add {
      mod api {
        host type Str role(str);
        host fn old(value: Str) -> Str;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.old;

    }
  }
}
"#;
        retained_signature(source, "reintroduced TypeScript fixture")
    }

    fn retained_signature(source: &str, fixture: &str) -> (u32, crate::sig::ReplayedInterface) {
        let file = crate::pass::parser::parse_signature_file(source, None)
            .unwrap_or_else(|error| panic!("parse {fixture}: {error:?}"));
        crate::sig::replay(&file).unwrap_or_else(|error| panic!("replay {fixture}: {error:?}"));
        let version = file.version.saturating_sub(1);
        let replayed = crate::sig::replay_through(&file, version)
            .unwrap_or_else(|error| panic!("replay sealed {fixture}: {error:?}"));
        (version, replayed)
    }

    #[test]
    fn retained_signature_emits_optional_deprecated_exact_surface_only() {
        let pkg = build_package(
            "facade",
            &["mod api; pub fn unit() -> . { () }"],
            "bridge { api; }",
        );
        let live = lower_package_to_dts(&pkg, "facade").expect("render live skin");
        let sig = retained_carrier_signature();
        let retained = lower_package_to_dts_with_signature(&pkg, "facade", Some(&sig))
            .expect("render retained skin");

        let token = opaque_ts_type_name("api", "Token");
        assert!(!live.contains(&token), "{live}");
        assert!(
            retained.contains(&format!("declare class {token}<"))
                && retained.contains("export declare namespace FacadeTypes.Api {")
                && retained.contains(&format!("@deprecated Retained only for host declarations removed at v(2). */\n  type Token<B extends __KioCarrierBindings, T0> = {token}<__KioSelected<B>, T0>;")),
            "{retained}"
        );
        assert!(
            retained.contains("/** @deprecated Host type `api.Box` was removed at v(2). */")
                && retained.contains("readonly api?: {")
                && retained.contains("readonly Box?: FacadeTypeLambda<"),
            "{retained}"
        );
        assert!(
            retained.contains(
                "/** @deprecated Host module `api` is retained for removed host types. */\n  readonly api?: {"
            ),
            "{retained}"
        );
        assert!(
            retained.contains("/** @deprecated Host fn `api.old` was removed at v(2). */")
                && retained.contains("readonly old?:"),
            "{retained}"
        );
        assert!(
            retained.contains(
                "/** @deprecated Host module `api` is retained for removed host functions. */\n  readonly api?: {"
            ),
            "{retained}"
        );
        assert!(
            retained.contains(
                "/** @deprecated Internal compatibility helper for removed host declarations. */\ntype __FacadeRetainedHostBinding<"
            ),
            "{retained}"
        );
        assert!(
            retained.contains(&format!(
                "/** @deprecated Retained only for host declarations removed at v(2). */\ndeclare class {token}<"
            )),
            "{retained}"
        );
        assert_eq!(
            retained
                .matches("/** @deprecated Host type carrier `api.Token` was removed at v(2). */")
                .count(),
            2,
            "{retained}"
        );
        assert!(!retained.contains("Unused"), "{retained}");
        assert!(!retained.contains("KioType_Token"), "{retained}");
    }

    #[test]
    fn exported_callable_uses_its_written_public_alias() {
        let package = build_package(
            "app",
            &["mod api;
                 host type Text role(str);
                 pub type A = Text & Text;
                 pub type B = Text & Text;
                 pub type Empty = .;
                 pub fn echo(value: B) -> B { value }
                 pub fn staged(seed: Empty)[T](value: B) -> B { value }
                 pub fn raw(value: Text & Text) -> Text & Text { value }"],
            "bridge { api; }",
        );
        let declarations = lower_package_to_dts(&package, "app").expect("render public aliases");
        let catalog_type = |name| {
            let property = format!("readonly {name}: ");
            declarations
                .lines()
                .find_map(|line| line.trim().strip_prefix(&property))
                .and_then(|ty| ty.strip_suffix(';'))
                .unwrap_or_else(|| panic!("missing catalog entry {name}\n{declarations}"))
        };
        let left = catalog_type("A");
        let right = catalog_type("B");
        assert_ne!(left, right, "catalog aliases lost their independent names");
        let (parameter, result) = declarations
            .lines()
            .find_map(|line| line.trim().strip_prefix("echo: ("))
            .and_then(|signature| signature.strip_suffix(';'))
            .and_then(|signature| signature.split_once(") => "))
            .unwrap_or_else(|| panic!("missing echo signature\n{declarations}"));
        let (_, parameter_type) = parameter.split_once(": ").expect("echo parameter type");
        assert_eq!(parameter_type, right);
        assert_eq!(result, right);
        assert!(
            declarations.contains(&format!("staged: <T>(value: {right}) => {right};")),
            "{declarations}"
        );
        assert!(
            declarations.contains(
                "raw: (value: { _0: string; _1: string }) => { _0: string; _1: string };"
            ),
            "{declarations}"
        );
    }

    #[test]
    fn alias_use_projection_preserves_nested_live_applications() {
        let package = build_package(
            "app",
            &[
                "mod api;
                 host type Text role(str);
                 host type Either[A][B];
                 host type Hidden;
                 pub type Left = Text & Text;
                 pub type Right = Text & Text;
                 pub type Pair[T] = T & T;
                 pub type Unary[E] = Either[E];
                 pub type Swap[A][B] = B & A;
                 pub type Drop[A][B] = A;
                 pub type Erased = Drop[Text][Hidden];
                 pub type Twice[A] = A & A;
                 pub type Scoped[A] = [T] A -> T;
                 pub type Apply_one[*F][T] = F[T];
                 pub fn swap(value: Swap[Left][Right]) -> Swap[Left][Right] { value }
                 pub fn drop(value: Drop[Left][Right]) -> Drop[Left][Right] { value }
                 pub fn erased(value: Erased) -> Erased { value }
                 pub fn twice(value: Twice[Right]) -> Twice[Right] { value }
                 pub fn nested(value: Left | Right) -> Left | Right { value }
                 pub fn wrap[T](value: Pair[Pair[T]]) -> Pair[Pair[T]] { value }
                 pub fn shadow[T](value: Scoped[Pair[T]]) -> Scoped[Pair[T]] { value }
                 pub fn higher(value: Apply_one[Unary[Text]][Text]) -> Apply_one[Unary[Text]][Text] { value }",
            ],
            "bridge { api; }",
        );
        let declarations = lower_package_to_dts(&package, "app").expect("render alias grafts");
        let alias = host_name_core;
        let signature = |name| {
            let prefix = format!("{name}: ");
            declarations
                .lines()
                .find_map(|line| line.trim().strip_prefix(&prefix))
                .unwrap_or_else(|| panic!("missing signature for {name}\n{declarations}"))
        };
        let left = alias("Left");
        let right = alias("Right");
        let swapped = format!("{}<{left}, {right}>", alias("Swap"));
        let dropped = format!("{}<{left}, {right}>", alias("Drop"));
        let doubled = format!("{}<{right}>", alias("Twice"));
        let nested = format!("({{ _0: {left} }} | {{ _1: {right} }})");
        assert_eq!(
            signature("swap"),
            format!("(value: {swapped}) => {swapped};")
        );
        assert_eq!(
            signature("drop"),
            format!("(value: {dropped}) => {dropped};")
        );
        assert_eq!(signature("erased"), "(value: Erased<B>) => Erased<B>;");
        assert!(
            declarations.contains(
                "export type Erased<B extends AppHostTypes> = Drop<string, B[\"api\"][\"Hidden\"]>;"
            ),
            "{declarations}"
        );
        assert_eq!(
            signature("twice"),
            format!("(value: {doubled}) => {doubled};")
        );
        assert_eq!(
            signature("nested"),
            format!("(value: {nested}) => {nested};")
        );
        let pair = alias("Pair");
        let wrapped = format!("{pair}<{pair}<T>>");
        assert_eq!(
            signature("wrap"),
            format!("<T>(value: {wrapped}) => {wrapped};")
        );
        assert_eq!(
            signature("shadow").matches(&format!("{pair}<T>")).count(),
            2
        );
        let higher = format!(
            "{}<{}<B, string>, string>",
            alias("Apply_one"),
            alias("Unary")
        );
        assert_eq!(
            signature("higher"),
            format!("(value: {higher}) => {higher};")
        );
    }

    #[test]
    fn alias_declaration_names_are_readable_and_keep_their_sealed_allocation() {
        let package = build_package(
            "app",
            &[
                "mod newer; pub type Contact = . & .; pub fn echo(value: Contact) -> Contact { value }",
                "mod older; pub type Contact = . | .; pub fn echo(value: Contact) -> Contact { value }",
            ],
            "bridge { newer; older; }",
        );
        let history = r#"sig app v(3);
v(1) {
  nonbreaking { add { mod older { type Contact = . | .; } } }
}
v(2) {
  nonbreaking { add { mod newer { type Contact = . & .; } } }
}
"#;
        let declarations = lower_package_to_dts_with_changelog(&package, "app", history)
            .expect("render history-allocated aliases");
        assert!(
            declarations.contains("type Contact = ({ _0: null } | { _1: null });"),
            "{declarations}"
        );
        assert!(
            declarations.contains("type Contact_ = { _0: null; _1: null };"),
            "{declarations}"
        );
        assert!(
            declarations.contains("echo: (value: Contact) => Contact;"),
            "{declarations}"
        );
        assert!(
            declarations.contains("echo: (value: Contact_) => Contact_;"),
            "{declarations}"
        );
    }

    #[test]
    fn retained_signature_uses_frozen_transparent_payload_presentation() {
        let pkg = build_package(
            "facade",
            &["mod api; host type Str role(str); pub fn unit() -> . { () }"],
            "bridge { api; }",
        );
        let sig = retained_transparent_payload_signature();
        let dts = lower_package_to_dts_with_signature(&pkg, "facade", Some(&sig))
            .expect("render retained transparent skin");

        assert!(
            dts.contains("readonly old?: (value: { Token: string }) => { Token: string };"),
            "{dts}"
        );
        assert!(
            !dts.contains(&format!(
                "declare class {}<",
                opaque_ts_type_name("api", "Token")
            )),
            "{dts}"
        );
    }

    #[test]
    fn retained_unsaturated_transparent_dependency_declares_deprecated_witness() {
        let pkg = build_package(
            "facade",
            &["mod api; host type Str role(str); pub fn unit() -> . { () }"],
            "bridge { api; }",
        );
        let sig = retained_unsaturated_transparent_signature();
        let dts = lower_package_to_dts_with_signature(&pkg, "facade", Some(&sig))
            .expect("render retained unsaturated transparent skin");
        let wrap_witness = format!(
            "__FacadeNewtypeK_H{}",
            js::encoded_newtype_identity("api", "Wrap")
        );

        assert!(
            dts.contains("FacadeApply<FacadeTypeLambda.Api.Wrap<B>, readonly [string]>"),
            "{dts}"
        );
        assert!(
            dts.contains(&format!(
                "/** @deprecated Host type carrier `api.Wrap` was removed at v(2). */\ninterface {wrap_witness}<"
            )),
            "{dts}"
        );
    }

    #[test]
    fn live_callable_provenance_dominates_same_identity_history() {
        let pkg = build_package(
            "facade",
            &["mod api; host type Str role(str); host fn old(value: Str) -> Str;"],
            "bridge { api; }",
        );
        let sig = reintroduced_host_signature();
        let dts = lower_package_to_dts_with_signature(&pkg, "facade", Some(&sig))
            .expect("render live-dominant skin");

        assert!(
            dts.contains("readonly old: (value: string) => string;"),
            "{dts}"
        );
        assert!(dts.contains("readonly api: {"), "{dts}");
        assert!(!dts.contains("readonly old?:"), "{dts}");
        assert!(!dts.contains("Host fn `api.old` was removed"), "{dts}");
    }

    #[test]
    fn role_to_ts_type_table() {
        assert_eq!(role_to_ts_type(Role::Str), "string");
        assert_eq!(role_to_ts_type(Role::Bool), "boolean");
        assert_eq!(role_to_ts_type(Role::I32), "number");
        assert_eq!(role_to_ts_type(Role::U32), "number");
        assert_eq!(role_to_ts_type(Role::F64), "number");
        // Wide integers are JS `bigint`, not `number`.
        assert_eq!(role_to_ts_type(Role::I64), "bigint");
        assert_eq!(role_to_ts_type(Role::I128), "bigint");
        assert_eq!(role_to_ts_type(Role::U64), "bigint");
        assert_eq!(role_to_ts_type(Role::U128), "bigint");
    }

    #[test]
    fn ts_property_key_quotes_dotted_and_passes_bare() {
        assert_eq!(ts_property_key("Foo"), "Foo");
        assert_eq!(ts_property_key("_0"), "_0");
        // The step-2 qualified FFI key carries a `.` — quoted.
        assert_eq!(ts_property_key("m.Foo"), "\"m.Foo\"");
    }

    #[test]
    fn natural_exact_protocol_is_structural_fail_closed_and_kind_exact() {
        let brand = Brand::derive("greeter");
        let names = TsNames::from_brand(&brand);
        let mut protocol = String::new();
        render_type_lambda_protocol(&brand, &names, &mut protocol);

        let base = protocol
            .split("export interface GreeterTypeLambda")
            .nth(1)
            .and_then(|tail| tail.split("interface __GreeterTypeLambdaLike").next())
            .expect("base protocol");
        assert!(base.contains("readonly arguments: Args;"), "{protocol}");
        assert!(
            base.contains("readonly __kio_type_lambda_variance?: (args: Args) => Args;")
                && !base.contains("readonly type:"),
            "{protocol}"
        );
        assert!(
            protocol.contains("readonly __kio_type_lambda_partial: readonly [Root, Prefix];")
                && protocol.contains("__GreeterRawApply<Root, readonly [...Prefix, ...Args]>")
                && protocol.contains("type-lambda application has the wrong argument arity")
                && protocol.contains("type lambda has no concrete result")
                && protocol.contains("type-lambda prefix must leave at least one argument"),
            "{protocol}"
        );
        assert!(
            protocol
                .contains("__GreeterHasSameFlattenedArity<Root, readonly [...Prefix, ...Args]>")
                && protocol.contains("type __GreeterFlattenedArgumentsOf<F>")
                && protocol.contains("type __GreeterFlattenedArgumentsAccept<")
                && protocol.contains(
                    "type __GreeterArgumentSatisfies<Expected, Actual> = unknown extends Expected\n  ? true\n  : [Actual] extends [Expected]"
                )
                && protocol
                    .contains("type-lambda arguments do not satisfy the constructor constraints")
                && protocol.contains("__GreeterWrongArityTypeLambdaResult"),
            "{protocol}"
        );

        let higher_order_domain = Kind::Arrow(
            Box::new(Kind::Arrow(Box::new(Kind::Star), Box::new(Kind::Star))),
            Box::new(Kind::Star),
        );
        assert_eq!(
            type_lambda_argument_constraint(&higher_order_domain, &names),
            "GreeterTypeLambda<readonly [GreeterTypeLambda<readonly [unknown]>]>"
        );
    }

    #[test]
    fn returned_forall_values_reach_the_type_surface() {
        let pkg = build_package(
            "facade",
            &["mod stages; host fn produce(_unit: .) -> [A] A;"],
            "bridge { stages; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render returned forall");

        assert!(
            dts.contains("readonly produce: () => FacadePoly<<A>() => A>;"),
            "{dts}"
        );
    }

    #[test]
    fn host_type_keys_are_readable_exact_and_additive() {
        let base_sources = [
            "mod plain; host type Token; host type Box[A]; host fn keep(value: Token) -> Token;",
            "mod nested/with_key; host type Token; host fn keep_nested(value: Token) -> Token;",
        ];
        let base = build_package(
            "greeter",
            &base_sources,
            "bridge { plain; nested/with_key; }",
        );
        let base_dts = lower_package_to_dts(&base, "greeter").expect("render");
        let host_types = base_dts
            .split("export interface GreeterHostTypes {")
            .nth(1)
            .and_then(|tail| tail.split("type __GreeterRejectBinding").next())
            .expect("HostTypes body");

        assert!(
            host_types.contains("readonly plain: {")
                && host_types.contains("readonly Token: unknown;")
                && host_types.contains("readonly Box: GreeterTypeLambda<readonly [unknown]>;")
                && host_types.contains("readonly \"nested/withKey\": {")
                && !host_types.contains("KioModule_"),
            "{base_dts}"
        );
        // The type selection map retains its exact slash-qualified keys;
        // the runtime Host follows the allocated nested owner path.
        assert!(
            base_dts.contains("readonly plain: {")
                && base_dts.contains("readonly nested: {")
                && base_dts.contains("readonly withKey: {")
                && base_dts.contains("B[\"plain\"][\"Token\"]")
                && base_dts.contains("B[\"nested/withKey\"][\"Token\"]"),
            "{base_dts}"
        );

        let added = build_package(
            "greeter",
            &[
                "mod plain; host type Token; host type Box[A]; host type Added; host fn keep(value: Token) -> Token;",
                base_sources[1],
            ],
            "bridge { plain; nested/with_key; }",
        );
        let added_dts = lower_package_to_dts(&added, "greeter").expect("render");
        let existing_line = |dts: &str| {
            dts.lines()
                .find(|line| line.contains("readonly keep:"))
                .expect("existing host callable")
                .to_owned()
        };
        assert_eq!(existing_line(&base_dts), existing_line(&added_dts));
    }

    #[test]
    fn prepared_sites_drive_exact_host_bindings_and_direct_generics() {
        let pkg = build_package(
            "facade",
            &[
                "mod api; host type Token; host type Box[A]; host fn round_token(value: Token) -> Token; host fn box[A](value: A) -> Box[A]; pub fn keep[A](value: A) -> A { value }",
            ],
            "bridge { api; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");

        assert!(
            dts.contains("export interface FacadeHostTypes")
                && dts.contains("readonly Token: unknown;")
                && dts.contains("readonly Box: FacadeTypeLambda<readonly [unknown]>;"),
            "{dts}"
        );
        assert!(
            dts.contains("export type FacadeHost<B extends FacadeHostTypes")
                && dts.contains(
                    "readonly roundToken: (value: B[\"api\"][\"Token\"]) => B[\"api\"][\"Token\"];"
                )
                && dts.contains(
                    "readonly box: <A>(value: A) => FacadeApply<B[\"api\"][\"Box\"], readonly [A]>;"
                ),
            "{dts}"
        );
        assert!(
            dts.contains("keep: <A>(value: A) => A;")
                && dts.contains("export function create<__KioBindings extends FacadeHostTypes"),
            "{dts}"
        );
    }

    #[test]
    fn host_type_maps_roles_and_nests_by_runtime_module() {
        // A `host fn` reaches the host nested under its module's JS
        // namespace; each role maps to its TS primitive.
        let pkg = build_package(
            "greeter",
            &[
                "mod main; host type Str role(str); host type I64 role(i64); host fn emit(p0: Str, p1: I64) -> .; fn dummy() -> . { () }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "greeter").expect("render");
        assert!(
            dts.contains("interface __GreeterHost<B extends GreeterHostTypes> {"),
            "{dts}"
        );
        assert!(dts.contains("readonly main: {"), "{dts}");
        // str → string, i64 → bigint, () → null; the host callable is a
        // readonly property so strict function-parameter variance applies.
        assert!(
            dts.contains("readonly emit: (p0: string, p1: bigint) => null;"),
            "{dts}"
        );
        // Host functions require the validated generic host argument.
        assert!(
            dts.contains("? [host: GreeterHost<__KioBindings>]")
                && dts.contains("): Greeter<__KioBindings>;"),
            "{dts}"
        );
    }

    #[test]
    fn same_leaf_host_types_keep_exact_roles() {
        let pkg = build_package(
            "facade",
            &[
                "mod left; host type Shared role(i32); host fn keep_left(value: Shared) -> Shared;",
                "mod right; host type Shared role(str); host fn keep_right(value: Shared) -> Shared;",
            ],
            "bridge { left; right; }",
        );
        let ty = |segments: &[&str]| {
            Type::synth_path(
                segments
                    .iter()
                    .map(|segment| (*segment).to_owned())
                    .collect(),
                Vec::new(),
                crate::span::Span::new(0, 0),
            )
        };

        assert_eq!(
            exact_host_type_role(&pkg, &ty(&["left", "Shared"])),
            Some(Role::I32)
        );
        assert_eq!(
            exact_host_type_role(&pkg, &ty(&["right", "Shared"])),
            Some(Role::Str)
        );
        assert_eq!(exact_host_type_role(&pkg, &ty(&["Shared"])), None);

        let dts = lower_package_to_dts(&pkg, "facade").expect("render");
        assert!(
            dts.contains("readonly keepLeft: (value: number) => number;"),
            "{dts}"
        );
        assert!(
            dts.contains("readonly keepRight: (value: string) => string;"),
            "{dts}"
        );
    }

    #[test]
    fn comptime_prefixed_user_types_keep_exact_boundary_identity() {
        let pkg = build_package(
            "facade",
            &[
                "mod main; host type I32 role(i32); host type Comptime_host role(i32); pub type Comptime_alias = I32; pub type { Comptime_bool: I32 { pub mk; pub get; }; }; pub type { Wrapped: Comptime_host { pub mk; pub get; }; }; pub fn round_nominal(value: Comptime_bool) -> Comptime_bool { value } pub fn round_host(value: Comptime_host) -> Comptime_host { value } pub fn round_wrapped(value: Wrapped) -> Wrapped { value } pub fn round_alias(value: Comptime_alias) -> Comptime_alias { value } pub fn keep[Comptime_str](value: Comptime_str) -> Comptime_str { value }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");

        assert!(
            dts.contains(
                "roundNominal: (value: { ComptimeBool: number }) => { ComptimeBool: number };"
            ),
            "{dts}"
        );
        assert!(
            dts.contains("roundHost: (value: number) => number;")
                && dts
                    .contains("roundWrapped: (value: { Wrapped: number }) => { Wrapped: number };")
                && dts.contains("export type ComptimeAlias = number;")
                && dts.contains("roundAlias: (value: ComptimeAlias) => ComptimeAlias;")
                && dts.contains("keep: <ComptimeStrN2>(value: ComptimeStrN2) => ComptimeStrN2;"),
            "{dts}"
        );
    }

    #[test]
    fn returned_function_preserves_product_source_parameter() {
        let pkg = build_package(
            "facade",
            &[
                "mod main; host type I32 role(i32); pub fn make() -> (& I32 & I32) -> I32 { .(, left: I32, right: I32) { left } }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");

        assert!(
            dts.contains("make: () => FacadeCallable<{ _0: number; _1: number }, number>;"),
            "{dts}"
        );
        assert!(
            !dts.contains("make: () => (p0: number, p1: number) => number;"),
            "{dts}"
        );
    }

    #[test]
    fn visible_newtype_payloads_resolve_nested_nominals_in_their_module() {
        let pkg = build_package(
            "facade",
            &[
                "mod aaa; pub type { Nested: . { mk; get; }; };",
                "mod zed; host type I32 role(i32); pub type { Nested: I32 { pub mk; pub get; }; }; pub type { Outer: Nested { pub mk; pub get; }; }; pub fn round(value: Outer) -> Outer { value }",
            ],
            "bridge { zed; }",
        );
        let js = js::lower_package_to_factory_module(&pkg, "facade").expect("render JS");
        let dts = lower_package_to_dts(&pkg, "facade").expect("render TypeScript");
        let unrelated = opaque_ts_type_name("aaa", "Nested");

        assert!(
            js.contains("__kioNominals.get(\"M1_C3_zedN5_Outer\").wrap")
                && js.contains("__kioNominals.get(\"M1_C3_zedN6_Nested\").wrap"),
            "{js}"
        );
        assert!(
            dts.contains(
                "round: (value: { Outer: { Nested: number } }) => { Outer: { Nested: number } };"
            ) && !dts.contains(&unrelated),
            "{dts}"
        );
    }

    #[test]
    fn facade_binders_reserve_support_names_after_word_casing() {
        use crate::naming::{NameRole, NameViolation, validate_user_name};

        let names = TsNames::from_brand(&Brand::derive("demo"));
        let mut scope = TsFacadeScope::default();
        for (index, source) in [
            "Demo",
            "Demo_callable",
            "Demo_poly",
            "Demo_host",
            "Demo_host_types",
            "Demo_type_lambda",
            "Demo_partial_type_lambda",
            "Demo_apply",
            "Demo_bind",
            "Demo_type_error",
            "Demo_types",
            "B",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(validate_user_name(source, NameRole::Type), Ok(()));
            let id = FacadeBinderId::from_index(index);
            let rendered = scope.bind(id, source, &Kind::Star, &names);
            assert_eq!(rendered, format!("__KioType{index}"));
            assert_eq!(scope.lookup(id).unwrap(), rendered);
            assert_eq!(
                validate_user_name(&rendered, NameRole::Type),
                Err(NameViolation::ReservedPrefix)
            );
        }
        for (index, source) in [
            "A",
            "Kio_type0",
            "_Kio_type0",
            "String",
            "Number",
            "Readonly",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(validate_user_name(source, NameRole::Type), Ok(()));
            let rendered = scope.bind(
                FacadeBinderId::from_index(100 + index),
                source,
                &Kind::Star,
                &names,
            );
            assert_eq!(rendered, host_name_core(source));
            assert!(!rendered.starts_with("__"));
        }
    }

    #[test]
    fn facade_binder_scope_keeps_outer_references_and_nested_private_ids() {
        let names = TsNames::from_brand(&Brand::derive("demo"));
        let outer_id = FacadeBinderId::from_index(0);
        let mut outer = TsFacadeScope::default();
        assert_eq!(outer.bind(outer_id, "B", &Kind::Star, &names), "__KioType0");
        let mut payload = outer.clone();
        // A payload plan has its own binder IDs; enclosing rendered arguments
        // remain free in that plan's types.
        assert_eq!(
            payload.bind(outer_id, "B", &Kind::Star, &names),
            "__KioType1"
        );
        assert_eq!(outer.lookup(outer_id).unwrap(), "__KioType0");
        assert_eq!(payload.lookup(outer_id).unwrap(), "__KioType1");
        let inner_id = FacadeBinderId::from_index(1);
        assert_eq!(payload.bind(inner_id, "A", &Kind::Star, &names), "A");
        let shadow_id = FacadeBinderId::from_index(2);
        assert_eq!(
            payload.bind(shadow_id, "A", &Kind::Star, &names),
            "__KioType2"
        );
        assert_eq!(payload.lookup(inner_id).unwrap(), "A");
        assert_eq!(payload.lookup(shadow_id).unwrap(), "__KioType2");
    }

    #[test]
    fn facade_binder_hygiene_preserves_callable_constraints_and_primitive_types() {
        let source = "mod api; host type Text role(str); host fn use[Demo_callable](value: Demo_callable, callback: . -> .) -> Demo_callable; host fn higher[*Demo_type_lambda][Demo_apply](value: Demo_type_lambda[Demo_apply]) -> Demo_type_lambda[Demo_apply]; host fn nested[Demo_poly](value: Demo_poly, callback: [Demo_callable] Demo_callable -> Demo_poly) -> Demo_poly; host fn primitive[String](value: String, text: Text) -> String;";
        let pkg = build_package("demo", &[source], "bridge { api; }");
        let dts = lower_package_to_dts(&pkg, "demo").expect("render");
        for signature in [
            "readonly use: <__KioType0>(value: __KioType0, callback: DemoCallable<null, null>) => __KioType0;",
            "readonly higher: <__KioType0 extends DemoTypeLambda<readonly [unknown]>, __KioType1>(value: DemoApply<__KioType0, readonly [__KioType1]>) => DemoApply<__KioType0, readonly [__KioType1]>;",
            "readonly nested: <__KioType0>(value: __KioType0, callback: DemoPoly<<__KioType1>() => DemoCallable<__KioType1, __KioType0>>) => __KioType0;",
            "readonly primitive: <String>(value: String, text: string) => String;",
        ] {
            assert!(dts.contains(signature), "{dts}");
        }
        let extended = format!("{source} pub fn unrelated[A](value: A) -> A {{ value }}");
        let extended_pkg = build_package("demo", &[&extended], "bridge { api; }");
        let extended_dts = lower_package_to_dts(&extended_pkg, "demo").expect("render extension");
        for signature in dts.lines().filter(|line| {
            line.contains("readonly use:")
                || line.contains("readonly higher:")
                || line.contains("readonly nested:")
        }) {
            assert!(
                extended_dts.lines().any(|line| line == signature),
                "{extended_dts}"
            );
        }
    }

    #[test]
    fn package_handles_cannot_capture_factory_binders_or_intrinsic_types() {
        let pkg = build_package("b", &["mod api; pub fn unit() { () }"], "bridge { api; }");
        let dts = lower_package_to_dts(&pkg, "b").expect("render B handle");
        assert!(
            dts.contains("export function create<__KioBindings extends BHostTypes")
                && dts.contains("): B<__KioBindings>;"),
            "{dts}"
        );
        let signature = retained_carrier_signature();
        for name in ["property_key", "non_nullable"] {
            let pkg = build_package(name, &["mod api; pub fn unit() { () }"], "bridge { api; }");
            let dts = lower_package_to_dts_with_signature(&pkg, name, Some(&signature))
                .expect("render intrinsic-named handle");
            assert!(dts.contains("extends globalThis.PropertyKey"), "{dts}");
            assert!(dts.contains("globalThis.NonNullable<B[Module]>"), "{dts}");
            assert!(
                dts.contains("globalThis.NonNullable<Bindings[Name]>"),
                "{dts}"
            );
        }
    }

    #[test]
    fn exact_type_variables_observe_ordered_and_nested_binder_scope() {
        let pkg = build_package(
            "greeter",
            &[
                "mod main; host type Str role(str); pub type { T: Str { pub mk; pub get; }; }; pub type { Box[A]: A { pub mk; pub get; }; }; pub type { Shadow[T]: T & ([T] T -> T) { pub mk; pub get; }; }; pub type { Pack <T>: T { pub mk; pub get; }; }; host fn apply_poly(f: [T] T -> T) -> Str; host fn round_shadow(value: Shadow[Box[Str]]) -> Shadow[Box[Str]]; host fn round_pack(value: Pack) -> Pack; pub fn ordered(value: T)[T](later: T) -> T { later }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "greeter").expect("render");

        assert!(
            dts.contains(
                "readonly applyPoly: (f: GreeterPoly<<T>() => GreeterCallable<T, T>>) => string;"
            ),
            "{dts}"
        );
        // The first value group sees the module newtype T; the later binder
        // shadows only its own source occurrences. The shared presentation layout
        // combines the declaration-head groups into one host call.
        assert!(
            dts.contains("ordered: <T>(value: { T: string }, later: T) => T;"),
            "{dts}"
        );
        // A declaration binder wins before slot-level nominal resolution,
        // while the nested forall receives its own collision-free TS binder.
        assert!(
            dts.contains(
                "mk: <T>(payload: { _0: T; _1: GreeterPoly<<TN2>() => GreeterCallable<TN2, TN2>> }) => { Shadow: { _0: T; _1: GreeterPoly<<TN2>() => GreeterCallable<TN2, TN2>> } };"
            ),
            "{dts}"
        );
        assert!(
            dts.contains(
                "readonly roundShadow: (value: { Shadow: { _0: { Box: string }; _1: GreeterPoly<<TN2>() => GreeterCallable<TN2, TN2>> } }) => { Shadow: { _0: { Box: string }; _1: GreeterPoly<<TN2>() => GreeterCallable<TN2, TN2>> } };"
            ),
            "{dts}"
        );
        assert!(
            dts.contains("readonly roundPack: (value: GreeterTypes.Main.Pack<B>) => GreeterTypes.Main.Pack<B>;"),
            "{dts}"
        );
    }

    #[test]
    fn first_class_callable_protocols_keep_stages_and_unit_domain() {
        let pkg = build_package(
            "facade",
            &[
                "mod main; pub fn relay(value: [A] A -> A) -> [A] A -> A { value } pub fn unit(value: . -> .) -> . -> . { value }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");
        assert!(
            dts.contains("FacadePoly<<A>() => FacadeCallable<A, A>>"),
            "{dts}"
        );
        assert!(dts.contains("FacadeCallable<null, null>"), "{dts}");
        assert!(
            dts.contains("export type FacadeCallable<A, R> = (value: A) => R;"),
            "{dts}"
        );
        assert!(
            dts.contains("export interface FacadePoly<Advance extends () => unknown> {\n  advance: Advance;\n}"),
            "{dts}"
        );
        assert!(!dts.contains("adapt("), "{dts}");
        assert!(!dts.contains("export function liftFacade"), "{dts}");
    }

    #[test]
    fn hostless_package_has_zero_argument_factory_branch() {
        // No package-declared host fns or roleless host types means an empty
        // Host/HostTypes pair and a zero-argument factory branch.
        let pkg = build_package(
            "greeter",
            &["mod main; pub fn run() -> . { () }"],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "greeter").expect("render");
        assert!(
            dts.contains("export interface GreeterHostTypes {}"),
            "{dts}"
        );
        assert!(
            dts.contains("interface __GreeterHost<B extends GreeterHostTypes> {}"),
            "{dts}"
        );
        assert!(
            dts.contains(
                "export function create<__KioBindings extends GreeterHostTypes = GreeterHostTypes>("
            ) && dts.contains("? []")
                && dts.contains("): Greeter<__KioBindings>;"),
            "{dts}"
        );
    }

    #[test]
    fn structural_product_and_sum_export_shapes() {
        // A product-typed source parameter remains one structural JS object;
        // the returned sum keeps its discriminated JS shape.
        let pkg = build_package(
            "greeter",
            &[
                "mod main; import __intrinsics__; host type I32 role(i32); host type Str role(str); pub fn split(p: (I32 & Str)) -> (I32 | Str) { __left__[I32][ Str]( __fst__[I32][ Str]( p)) }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "greeter").expect("render");
        assert!(
            dts.contains(
                "split: (p: { _0: number; _1: string }) => ({ _0: number } | { _1: string });"
            ),
            "{dts}"
        );
    }

    #[test]
    fn newtype_namespace_members_named_and_typed() {
        // A pub newtype exposes only its public constructor / projector.
        // The members consume and produce the same structural newtype shape
        // as an exported fn. An opaque newtype still has an empty namespace.
        let pkg = build_package(
            "greeter",
            &[
                "mod main; host type I32 role(i32); pub type { Opaque: I32 { mk; get; }; }; pub fn make_opaque(value: I32) -> Opaque { Opaque.mk(value) } pub fn read_opaque(value: Opaque) -> I32 { Opaque.get(value) } pub type { Constructor_only: I32 { pub mk; get; }; }; pub type { Projector_only: I32 { mk; pub get; }; }; pub type { Counter: I32 { pub mk; pub get; }; };",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "greeter").expect("render");
        assert!(dts.contains("Opaque: {\n    };"), "{dts}");
        assert!(
            dts.contains("declare class __KioOpaque_H6d61696e004f7061717565"),
            "{dts}"
        );
        assert!(
            dts.contains("makeOpaque: (value: number) => GreeterTypes.Main.Opaque<B>;"),
            "{dts}"
        );
        assert!(
            dts.contains("readOpaque: (value: GreeterTypes.Main.Opaque<B>) => number;"),
            "{dts}"
        );
        let namespace = |name: &str| {
            dts.split_once(&format!("{name}: {{\n"))
                .unwrap_or_else(|| panic!("missing {name} namespace"))
                .1
                .split_once("\n    };")
                .expect("namespace end")
                .0
        };
        let counter = namespace("Counter");
        assert!(
            counter.contains("mk: (payload: number) => { Counter: number };"),
            "{dts}"
        );
        assert!(
            counter.contains("get: (value: { Counter: number }) => number;"),
            "{dts}"
        );
        let constructor_only = "__KioOpaque_H6d61696e00436f6e7374727563746f725f6f6e6c79";
        let projector_only = "__KioOpaque_H6d61696e0050726f6a6563746f725f6f6e6c79";
        let constructor = namespace("ConstructorOnly");
        assert!(
            constructor.contains("mk: (payload: number) => GreeterTypes.Main.ConstructorOnly<B>;"),
            "{dts}"
        );
        assert!(!constructor.contains("get:"), "{dts}");
        let projector = namespace("ProjectorOnly");
        assert!(
            projector.contains("get: (value: GreeterTypes.Main.ProjectorOnly<B>) => number;"),
            "{dts}"
        );
        assert!(!projector.contains("mk:"), "{dts}");
        assert!(
            dts.contains(&format!("declare class {constructor_only}")),
            "{dts}"
        );
        assert!(
            dts.contains(&format!("declare class {projector_only}")),
            "{dts}"
        );
    }

    #[test]
    fn transparent_public_wrapper_keys_case_words_in_every_declaration_surface() {
        let pkg = build_package(
            "facade",
            &[
                "mod main; pub type { _Word_box__[Item_type]: Item_type { pub mk; pub get; }; }; pub type { Hidden[Item_type]: . { mk; get; }; }; pub rec type { _Root_word_: Hidden[_Root_word_] { pub mk; pub get; }; }; pub fn keep_word(value: _Root_word_) -> _Root_word_ { value }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");
        assert!(
            dts.contains("mk: <ItemType>(payload: ItemType) => { _WordBox__: ItemType };"),
            "{dts}"
        );
        assert!(dts.contains("readonly _WordBox__:"), "{dts}");
        assert!(dts.contains("keepWord: (value: { _RootWord_:"), "{dts}");
        assert!(dts.contains("\n  _RootWord_:"), "{dts}");
        assert!(!dts.contains("_Word_box__:"), "{dts}");
        assert!(!dts.contains("_Root_word_:"), "{dts}");
    }

    #[test]
    fn newtype_namespace_types_follow_parametric_existential_nested_and_recursive_schemes() {
        let pkg = build_package(
            "facade",
            &[
                "mod shapes; host type I32 role(i32); pub type { Nested: I32 & (I32 | I32) { pub mk; pub get; }; }; pub type { Box[A]: A { pub mk; pub get; }; }; pub type { Packed <A>: A { pub mk; pub get; }; }; pub type { Field: I32; }; pub rec type { Recursive: . | (I32 & Recursive) { pub mk; pub get; }; };",
            ],
            "bridge { shapes; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");

        assert!(
            dts.contains(
                "mk: (payload: { _0: number; _1: ({ _0: number } | { _1: number }) }) => { Nested: { _0: number; _1: ({ _0: number } | { _1: number }) } };"
            ),
            "{dts}"
        );
        assert!(dts.contains("mk: <A>(payload: A) => { Box: A };"), "{dts}");
        assert!(dts.contains("get: <A>(value: { Box: A }) => A;"), "{dts}");
        let packed = "FacadeTypes.Shapes.Packed<B>";
        assert!(
            dts.contains(&format!("mk: <A>(payload: A) => {packed};")),
            "{dts}"
        );
        assert!(
            dts.contains(&format!(
                "get: (value: {packed}) => FacadePoly<<__KioType0>() => FacadeCallable<FacadePoly<<A>() => FacadeCallable<A, __KioType0>>, __KioType0>>;"
            )),
            "{dts}"
        );
        assert!(
            dts.contains("mk: (payload: number) => { Field: number };"),
            "{dts}"
        );
        assert!(
            dts.contains("get: (value: { Field: number }) => number;"),
            "{dts}"
        );
        let recursive = "FacadeTypes.Shapes.Recursive<B>";
        assert!(
            dts.contains(&format!(
                "mk: (payload: ({{ _0: null }} | {{ _1: {{ _0: number; _1: {recursive} }} }})) => {recursive};"
            )),
            "{dts}"
        );
        assert!(
            dts.contains(&format!(
                "get: (value: {recursive}) => ({{ _0: null }} | {{ _1: {{ _0: number; _1: {recursive} }} }});"
            )),
            "{dts}"
        );
    }

    #[test]
    fn opaque_types_are_exact_nominals_and_nested_payloads_stay_hidden() {
        let pkg = build_package(
            "facade",
            &[
                "mod left; type { Secret: . { mk; get; }; }; pub type { Token: Secret { mk; get; }; }; pub fn echo_token(value: Token) -> Token { value } pub fn echo_pair(value: Token & .) -> Token & . { value }",
                "mod right; pub type { Token: . { mk; get; }; }; pub fn echo_token(value: Token) -> Token { value }",
            ],
            "bridge { left; right; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");
        let left = "__KioOpaque_H6c65667400546f6b656e";
        let right = "__KioOpaque_H726967687400546f6b656e";

        assert!(dts.contains(&format!("declare class {left}")), "{dts}");
        assert!(dts.contains(&format!("declare class {right}")), "{dts}");
        for (owner, carrier) in [("Left", left), ("Right", right)] {
            assert!(dts.contains(&format!("export declare namespace FacadeTypes.{owner} {{\n  type Token<B extends __KioCarrierBindings> = {carrier}<__KioSelected<B>>;")), "{dts}");
        }
        let left = "FacadeTypes.Left.Token";
        let right = "FacadeTypes.Right.Token";
        assert!(
            dts.contains(&format!("echoToken: (value: {left}<B>) => {left}<B>;")),
            "{dts}"
        );
        assert!(
            dts.contains(&format!("echoToken: (value: {right}<B>) => {right}<B>;")),
            "{dts}"
        );
        assert!(
            dts.contains(&format!(
                "echoPair: (value: {{ _0: {left}<B>; _1: null }}) => {{ _0: {left}<B>; _1: null }};"
            )),
            "{dts}"
        );
        assert!(!dts.contains("Secret"), "{dts}");
        assert_eq!(
            dts.matches("private readonly __kioOpaque: (value: readonly [B]) => readonly [B];")
                .count(),
            2
        );
        assert_eq!(dts.matches("private constructor();").count(), 2);
    }

    #[test]
    fn hidden_generic_argument_keeps_enclosing_newtype_structural() {
        let pkg = build_package(
            "facade",
            &[
                "mod main; pub type { Hidden[A]: . { mk; get; }; }; pub rec type { Root: Hidden[Root] { pub mk; pub get; }; }; pub fn keep(value: Root) -> Root { value }",
            ],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "facade").expect("render");

        assert!(dts.contains("keep: (value: { Root:"), "{dts}");
        assert!(!dts.contains("keep: (value: unknown) => unknown;"), "{dts}");
        let structural = "__KioStructural_H6d61696e00526f6f74";
        let hidden = "FacadeTypes.Main.Hidden";
        assert!(
            dts.contains(&format!(
                "interface {structural}<B extends FacadeHostTypes> {{\n  Root: {hidden}<B, FacadeTypes.Main.Root<B>>;\n}}"
            )),
            "{dts}"
        );
    }

    #[test]
    fn package_without_host_items_renders_complete_skin() {
        let pkg = build_package(
            "greeter",
            &["mod main; pub fn run() -> . { () }"],
            "bridge { main; }",
        );
        let dts = lower_package_to_dts(&pkg, "greeter").expect("render");
        assert!(dts.starts_with("// Generated by Kio"), "{dts}");
        assert!(dts.contains("export interface GreeterHostTypes"), "{dts}");
        assert!(
            dts.contains("export type GreeterHost<B extends GreeterHostTypes"),
            "{dts}"
        );
        assert!(
            dts.contains("export type Greeter<B extends GreeterHostTypes"),
            "{dts}"
        );
        assert!(dts.contains("export function create"), "{dts}");
    }

    #[test]
    fn public_changelog_entries_report_invalid_input_without_internal_error() {
        let pkg = build_package(
            "greeter",
            &["mod main; pub fn run() { () }"],
            "bridge { main; }",
        );
        let invalid = "sig greeter v(2); v(1) { breaking { remove { main.missing; } } }";
        let js = crate::backends::js::lower_package_to_factory_module_with_changelog(
            &pkg, "greeter", invalid,
        )
        .expect_err("invalid signature must be rejected");
        let ts = lower_package_to_dts_with_changelog(&pkg, "greeter", invalid)
            .expect_err("invalid signature must be rejected");
        for message in [&js.message, &ts.message] {
            assert!(message.contains("signature changelog"), "{message}");
            assert!(!message.contains("internal"), "{message}");
        }
    }

    #[test]
    fn public_changelog_entries_share_retained_host_names() {
        let pkg = build_package(
            "app",
            &[
                "mod api;",
                "mod api/users; host fn echo(); pub fn run() { echo(); }",
            ],
            "bridge { api; api/users; }",
        );
        let sig = "sig app v(4);
v(1) { breaking { add { mod api { host fn users(); } } } }
v(2) { breaking { add { mod api/users { host fn echo(); } } }; nonbreaking { add { mod api/users { pub fn run(); } } } }
v(3) { nonbreaking { remove { api.users; } } }";
        let js =
            crate::backends::js::lower_package_to_factory_module_with_changelog(&pkg, "app", sig)
                .expect("render JS with host history");
        let ts = lower_package_to_dts_with_changelog(&pkg, "app", sig)
            .expect("render TS with host history");
        assert!(
            js.contains(concat!(
                r#"const __kioProvider0 = __kioHostOwner(host, "api");"#,
                "\n  ",
                r#"const __kioProvider1 = __kioHostOwner(__kioProvider0, "users_");"#,
                "\n  ",
                r#"const __kioMethods0 = Object.freeze({ echo: __kioHostItem(__kioProvider1, "echo", "api.users_.echo")"#,
            )),
            "{js}"
        );
        assert!(
            ts.contains("readonly users?:")
                && ts
                    .split_once("readonly users_: {")
                    .and_then(|(_, users)| users.lines().nth(1))
                    .is_some_and(|method| method.trim_start().starts_with("readonly echo:")),
            "{ts}"
        );
    }
}

// Host type
// =========================================================================

/// Allocated host-owner tree. Retained-only subtrees and methods remain
/// optional and deprecated; live descendants make their owners required.
#[derive(Default)]
struct HostTree<'a> {
    owner: String,
    entries: BTreeMap<String, HostTreeEntry<'a>>,
}

enum HostTreeEntry<'a> {
    Child(HostTree<'a>),
    Function(PreparedBoundaryCallableSite<'a>),
}

impl<'a> HostTree<'a> {
    fn insert(
        &mut self,
        path: &[String],
        source: &[String],
        site: PreparedBoundaryCallableSite<'a>,
    ) {
        if path.len() == 1 {
            assert!(
                self.entries
                    .insert(path[0].clone(), HostTreeEntry::Function(site))
                    .is_none()
            );
            return;
        }
        let owner = if self.owner.is_empty() {
            source[0].clone()
        } else {
            format!("{}/{}", self.owner, source[0])
        };
        let entry = self.entries.entry(path[0].clone()).or_insert_with(|| {
            HostTreeEntry::Child(HostTree {
                owner,
                entries: BTreeMap::new(),
            })
        });
        let HostTreeEntry::Child(child) = entry else {
            unreachable!("host path crosses a callable")
        };
        child.insert(&path[1..], &source[1..], site);
    }

    fn retained_only(&self) -> bool {
        self.entries.values().all(|entry| match entry {
            HostTreeEntry::Child(child) => child.retained_only(),
            HostTreeEntry::Function(site) => site.retained().is_some(),
        })
    }
}

fn render_host_tree(
    tree: &HostTree<'_>,
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    names: &TsNames,
    opaque_types: &mut OpaqueTsTypes,
    out: &mut String,
    depth: usize,
) -> Result<(), EmitError> {
    let indent = "  ".repeat(depth);
    for (key, entry) in &tree.entries {
        match entry {
            HostTreeEntry::Child(child) => {
                let retained = child.retained_only();
                if retained {
                    render_deprecated_jsdoc(
                        out,
                        &indent,
                        &format!(
                            "Host module `{}` is retained for removed host functions.",
                            child.owner
                        ),
                    );
                }
                out.push_str(&format!(
                    "{indent}readonly {}{}: {{\n",
                    ts_property_key(key),
                    if retained { "?" } else { "" }
                ));
                render_host_tree(
                    child,
                    package,
                    prepared,
                    names,
                    opaque_types,
                    out,
                    depth + 1,
                )?;
                out.push_str(&format!("{indent}}};\n"));
            }
            HostTreeEntry::Function(site) => {
                if site.retained().is_none() {
                    render_doc_body(
                        out,
                        &indent,
                        crate::backends::js::emit::callable_doc(package, *site),
                    );
                }
                if let Some(metadata) = site.retained() {
                    let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
                        unreachable!()
                    };
                    render_deprecated_jsdoc(
                        out,
                        &indent,
                        &format!(
                            "Host fn `{}.{name}` was removed at v({}).",
                            site.site().module_segments().join("/"),
                            metadata.removed_at_version()
                        ),
                    );
                }
                out.push_str(&format!(
                    "{indent}readonly {}{}: {};\n",
                    ts_property_key(key),
                    if site.retained().is_some() { "?" } else { "" },
                    render_prepared_callable(*site, package, prepared, names, opaque_types)?
                ));
            }
        }
    }
    Ok(())
}

fn render_host_interface(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    host_names: &crate::backends::js::return_names::ReturnNames,
    brand: &Brand,
    names: &TsNames,
    opaque_types: &mut OpaqueTsTypes,
    out: &mut String,
) -> Result<(), EmitError> {
    let private = format!("__{}", brand.handle);
    let mut tree = HostTree::default();
    for site in prepared.sites() {
        let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
            continue;
        };
        let owner = site.site().module_segments().join("/");
        let mut path = host_names.module_path(&owner);
        path.push(host_names.function(&owner, name).to_owned());
        tree.insert(&path, site.site().module_segments(), site);
    }
    out.push_str(&format!(
        "\ninterface {private}Host<B extends {}> {{",
        names.host_types
    ));
    if !tree.entries.is_empty() {
        out.push('\n');
        render_host_tree(&tree, package, prepared, names, opaque_types, out, 1)?;
    }
    out.push_str("}\n");
    render_checked_record(out, names, &brand.host_ty, "Host");
    Ok(())
}

// =========================================================================
// Package surface
// =========================================================================

/// Render the internal `<Handle><B>` object: the bridged modules' `pub` items,
/// nested by the exporting module's role-framed path, matching the package
/// surface the JS factory returns (`specs/backends/js.md` § Package API).
///
/// A package with no `bridge` block exposes nothing —
/// the internal handle is empty. The exported conditional alias withholds all
/// members when `B` fails validation.
fn render_package_interface(
    context: &TsDeclarationContext<'_>,
    rows: &[crate::backends::js::rows::RowView<'_>],
    return_names: &crate::backends::js::return_names::ReturnNames,
    brand: &Brand,
    opaque_types: &mut OpaqueTsTypes,
    out: &mut String,
) -> Result<(), EmitError> {
    let TsDeclarationContext {
        package,
        prepared,
        names,
    } = *context;
    let mut tree = SurfaceTree::default();
    let mut newtype_members = BTreeMap::new();

    // Inventory owns even memberless public newtypes; callable sites own every
    // public member scheme. Neither branch scans Routed declarations again.
    for declaration in prepared.public_newtypes() {
        let module_path = declaration.name().module_segments().join("/");
        let mut path = return_names.module_path(&module_path);
        path.push(
            return_names
                .nominal(&module_path, declaration.name().name())
                .to_owned(),
        );
        newtype_members.insert(
            path,
            (
                BTreeMap::new(),
                crate::backends::js::emit::property_doc(super::super::boundary_docs::newtype(
                    package,
                    declaration,
                )),
            ),
        );
    }
    for site in prepared.sites().filter(|site| site.execution().is_some()) {
        if matches!(
            site.site().owner(),
            BoundaryFacadeSiteOwner::HostFunction { .. }
        ) {
            continue;
        }
        let module_path = site.site().module_segments().join("/");
        let mut path = return_names.module_path(&module_path);
        match site.site().owner() {
            BoundaryFacadeSiteOwner::ExportedFunction { name } => {
                path.push(return_names.function(&module_path, name).to_owned());
                tree.insert(
                    &path,
                    SurfaceLeaf::Fn(render_prepared_callable(
                        site,
                        package,
                        prepared,
                        names,
                        opaque_types,
                    )?),
                    crate::backends::js::emit::callable_doc(package, site),
                );
            }
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
            | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                path.push(return_names.nominal(&module_path, newtype).to_owned());
                let role = match site.site().owner() {
                    BoundaryFacadeSiteOwner::NewtypeConstructor { .. } => "ctor",
                    BoundaryFacadeSiteOwner::NewtypeProjector { .. } => "projector",
                    _ => unreachable!("newtype member has its semantic role"),
                };
                newtype_members
                    .get_mut(&path)
                    .expect("a public newtype member has a live inventory entry")
                    .0
                    .insert(
                        ts_property_key(return_names.member(&module_path, newtype, role, member)),
                        render_prepared_callable(site, package, prepared, names, opaque_types)?,
                    );
            }
            BoundaryFacadeSiteOwner::HostFunction { .. } => {}
        }
    }
    for (path, (members, doc)) in newtype_members {
        tree.insert(&path, SurfaceLeaf::Namespace(members), doc);
    }
    for row in rows {
        let module = row.name.module_segments().join("/");
        let mut path = return_names.module_path(&module);
        path.push(return_names.alias(&module, row.name.name()).to_owned());
        let members = render_named_product_row(row, context, opaque_types)?;
        tree.insert(&path, SurfaceLeaf::Namespace(members), None);
    }

    let private = format!("__{}", brand.handle);
    out.push_str(&format!(
        "\ninterface {private}Handle<B extends {}> ",
        names.host_types
    ));
    tree.render(out, 0);
    out.push('\n');
    render_checked_record(out, names, &brand.handle, "Handle");
    Ok(())
}

fn render_named_product_row(
    row: &crate::backends::js::rows::RowView<'_>,
    declarations: &TsDeclarationContext<'_>,
    types: &mut OpaqueTsTypes,
) -> Result<BTreeMap<String, String>, EmitError> {
    let TsDeclarationContext {
        package,
        prepared,
        names,
    } = *declarations;
    let mut scope = TsFacadeScope::default();
    let mut binders = Vec::new();
    let mut arguments = Vec::new();
    for id in row.alias.binders() {
        let binder = row.alias.values.binder(id);
        binders.push(scope.bind(id, &binder.name, &binder.kind, names));
        arguments.push(scope.lookup(id)?.to_owned());
    }
    let canonical = render_source_alias(row.name, &arguments, types)?;
    let projection = project_live_declared_aliases(package, row.name, row.alias, |name| {
        types.source_aliases.contains_key(name)
    });
    let context = TsFacadeRenderContext {
        plan: &row.alias.plan,
        values: &row.alias.values,
        execution: &row.alias.execution,
        transparent_payloads: &row.alias.transparent_payloads,
        nominals: &row.alias.nominals,
        names,
        scope: &scope,
        alias_display: TsAliasDisplay::Occurrences {
            aliases: &projection,
            package,
            prepared,
        },
    };
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut tail = context.values.root();
    let mut enclosing_alias = None;
    for (index, field) in row.fields.iter().enumerate() {
        let key = ts_property_key(&crate::backends::js::rows::field_name(field.key));
        let last = index + 1 == row.fields.len();
        if !last {
            if projection.uses.contains_key(&tail) {
                enclosing_alias = Some((index, render_value_use(context, tail, types)?));
            }
            let ValueUse::Product { right, .. } = context.values.use_at(tail) else {
                unreachable!("a prepared product row follows its binary right spine");
            };
            tail = *right;
        }
        let raw_field = (field.constructor.is_none() || field.projector.is_none())
            .then(|| {
                if !projection.uses.contains_key(&field.value)
                    && (enclosing_alias.is_some()
                        || field.nominal.is_some_and(|name| {
                            row.alias
                                .nominals
                                .declaration(name)
                                .is_some_and(|declaration| {
                                    declaration.public_structural_payload().is_none()
                                })
                        }))
                {
                    let (start, base) = enclosing_alias
                        .as_ref()
                        .map_or((0, &canonical), |(start, base)| (*start, base));
                    let right = r#"["_1"]"#.repeat(index - start);
                    let left = if last { "" } else { r#"["_0"]"# };
                    Ok(format!("{base}{right}{left}"))
                } else {
                    render_value_use(context, field.value, types)
                }
            })
            .transpose()?;
        let mut operation =
            |member: Option<&crate::backends::boundary_facade::BoundaryFacadeSiteId>,
             constructor| {
                let Some(member) = member else {
                    return Ok(raw_field
                        .as_ref()
                        .expect("a canonical field needs its type")
                        .clone());
                };
                let site = prepared
                    .site(member)
                    .expect("a named field refers to a public member");
                let arguments = match context.values.use_at(field.value) {
                    ValueUse::Apply { args, .. } => args.as_slice(),
                    _ => &[],
                };
                render_named_row_member(declarations, context, site, arguments, constructor, types)
            };
        let input = operation(field.constructor.as_ref(), true)?;
        let output = operation(field.projector.as_ref(), false)?;
        inputs.push(format!("readonly {key}: {input}"));
        outputs.push(format!("readonly {key}: {output}"));
    }
    let generic = |binders: &[String]| {
        if binders.is_empty() {
            String::new()
        } else {
            format!("<{}>", binders.join(", "))
        }
    };
    Ok(BTreeMap::from([
        (
            "fromFields".to_owned(),
            format!(
                "{}(fields: {{ {} }}) => {canonical}",
                generic(&binders),
                inputs.join("; ")
            ),
        ),
        (
            "fields".to_owned(),
            format!(
                "{}(value: {canonical}) => {{ {} }}",
                generic(&binders),
                outputs.join("; ")
            ),
        ),
    ]))
}

fn render_named_row_member(
    declarations: &TsDeclarationContext<'_>,
    parent: TsFacadeRenderContext<'_>,
    site: PreparedBoundaryCallableSite<'_>,
    arguments: &[ValueUseId],
    constructor: bool,
    types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    let plan = site.plan();
    let values = plan.value_plan();
    let mut scope = parent.scope.clone();
    scope.rendered.clear();
    let mut root = values.root();
    for argument in arguments {
        let ValueUse::Forall { binder, result } = values.use_at(root) else {
            unreachable!("a direct field operation binds its nominal universals");
        };
        let name = render_value_use(parent, *argument, types)?;
        scope.occupied.insert(name.clone());
        scope.rendered.insert(*binder, name);
        root = *result;
    }
    let ValueUse::Function { domain, result, .. } = values.use_at(root) else {
        unreachable!("a public nominal field member has a checked value stage");
    };
    let projection = project_live_callable_aliases(declarations.package, site, |name| {
        types.source_aliases.contains_key(name)
    });
    let context = TsFacadeRenderContext {
        plan: plan.facade(),
        values,
        execution: site.presentation().root_uses(),
        transparent_payloads: site.presentation().transparent_payloads(),
        nominals: site.nominals(),
        names: parent.names,
        scope: &scope,
        alias_display: TsAliasDisplay::Occurrences {
            aliases: &projection,
            package: declarations.package,
            prepared: declarations.prepared,
        },
    };
    render_value_use(context, if constructor { *domain } else { *result }, types)
}

fn opaque_ts_type_name(module_path: &str, name: &str) -> String {
    format!(
        "__KioOpaque_H{}",
        js::encoded_newtype_identity(module_path, name)
    )
}

fn recursive_structural_ts_type_name(name: &QualifiedTypeName) -> String {
    format!(
        "__KioStructural_H{}",
        js::encoded_newtype_identity(&name.module_segments().join("/"), name.name())
    )
}

fn render_recursive_structural_interfaces(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    nominal_presentations: &BTreeMap<QualifiedTypeName, TsNominalPresentation<'_>>,
    names: &TsNames,
    types: &mut OpaqueTsTypes,
    out: &mut String,
) -> Result<(), EmitError> {
    loop {
        let Some(name) = types.pop_next_recursive_structural() else {
            return Ok(());
        };
        let Some(dependency) = nominal_presentations.get(&name).copied() else {
            return Err(internal_type_error(
                "recursive structural request has no prepared transparent payload",
            ));
        };
        let BoundaryNominalDeclaration::Newtype {
            type_params,
            transparent_payload: Some(payload),
            ..
        } = dependency.declaration
        else {
            return Err(internal_type_error(
                "recursive structural request has no prepared transparent payload",
            ));
        };
        let dependencies = dependency.dependencies;
        let presentation_layout = dependency.layout;
        let arguments = (0..type_params.len())
            .map(|index| catalog_binder(index, names))
            .collect::<Vec<_>>();
        let carrier = opaque_ts_type_name(&name.module_segments().join("/"), name.name());
        let payload_presentation =
            presentation_layout
                .transparent_payload(&name)
                .ok_or_else(|| {
                    internal_type_error(
                        "recursive structural type has no payload presentation layout",
                    )
                })?;
        types.structural_stack.push(carrier.clone());
        let scope = TsFacadeScope::default();
        let context = TsFacadeRenderContext {
            plan: payload.facade(),
            values: payload.value_plan(),
            execution: payload_presentation,
            transparent_payloads: presentation_layout.transparent_payloads(),
            nominals: dependencies,
            names,
            scope: &scope,
            alias_display: if prepared.public_newtype(&name).is_some() {
                TsAliasDisplay::Package { package, prepared }
            } else {
                TsAliasDisplay::None
            },
        };
        let payload = render_newtype_payload(
            context,
            &name,
            payload,
            &arguments,
            payload_presentation,
            types,
        );
        let popped = types.structural_stack.pop();
        debug_assert_eq!(popped.as_deref(), Some(carrier.as_str()));

        let mut binders = vec![format!("B extends {}", names.host_types)];
        binders.extend(type_params.iter().enumerate().map(|(index, parameter)| {
            let binder = arguments[index].clone();
            if matches!(parameter.kind(), Kind::Star) {
                binder
            } else {
                format!(
                    "{binder} extends {}",
                    type_lambda_argument_constraint(parameter.kind(), names)
                )
            }
        }));
        out.push('\n');
        render_doc(
            out,
            "",
            prepared
                .public_newtype(&name)
                .and_then(|entry| super::super::boundary_docs::newtype(package, entry)),
        );
        if let Some(version) = types.recursive_structural_retained_at.get(&name) {
            render_deprecated_jsdoc(
                out,
                "",
                &format!("Retained only for host declarations removed at v({version})."),
            );
        }
        out.push_str(&format!(
            "interface {}<{}> {{\n  {}: {};\n}}\n",
            recursive_structural_ts_type_name(&name),
            binders.join(", "),
            ts_property_key(&host_name_core(name.name())),
            payload?,
        ));
        let kinds = type_params
            .iter()
            .map(|param| param.kind().clone())
            .collect::<Vec<_>>();
        TypePath::owned(&names.types, &name).declare(
            &recursive_structural_ts_type_name(&name),
            true,
            &kinds,
            prepared
                .public_newtype(&name)
                .and_then(|entry| super::super::boundary_docs::newtype(package, entry)),
            types.recursive_structural_retained_at.get(&name).copied(),
            out,
        );
    }
}

/// Type-only nominal witnesses for the runtime's private-state-backed opaque handles.
/// The classes are module-private and have no public instance members, so a
/// consumer can infer and shuttle the type but cannot construct it or use a
/// payload-shaped object in its place. A distinct private member origin per
/// exact declaration makes same-shaped newtypes incompatible in TypeScript.
fn render_opaque_type_declarations(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    types: &OpaqueTsTypes,
    names: &TsNames,
    out: &mut String,
) {
    for (name, (kinds, semantic)) in &types.nominal {
        let params = kinds
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                let name = format!("T{index}");
                if kind.arity() == 0 {
                    name
                } else {
                    format!(
                        "{name} extends {}",
                        type_lambda_argument_constraint(kind, names)
                    )
                }
            })
            .collect::<Vec<_>>();
        let mut binders = vec![format!("B extends {}", names.host_types)];
        binders.extend(params.iter().cloned());
        let mut invariant = vec!["B".to_owned()];
        invariant.extend((0..kinds.len()).map(|index| format!("T{index}")));
        let invariant = format!("readonly [{}]", invariant.join(", "));
        out.push('\n');
        render_doc(
            out,
            "",
            prepared
                .public_newtype(semantic)
                .and_then(|entry| super::super::boundary_docs::newtype(package, entry)),
        );
        if let Some(version) = types.nominal_retained_at.get(name) {
            render_deprecated_jsdoc(
                out,
                "",
                &format!("Retained only for host declarations removed at v({version})."),
            );
        }
        out.push_str(&format!(
            "declare class {name}<{}> {{\n  private readonly __kioOpaque: (value: {invariant}) => {invariant};\n  private constructor();\n}}\n",
            binders.join(", ")
        ));
        TypePath::owned(&names.types, semantic).declare(
            name,
            true,
            kinds,
            prepared
                .public_newtype(semantic)
                .and_then(|entry| super::super::boundary_docs::newtype(package, entry)),
            types.nominal_retained_at.get(name).copied(),
            out,
        );
    }
}

// =========================================================================
// Shared prepared-facade realization
// =========================================================================

#[derive(Clone, Default)]
struct TsFacadeScope {
    rendered: BTreeMap<FacadeBinderId, String>,
    occupied: BTreeSet<String>,
    next_private_binder: usize,
}

impl TsFacadeScope {
    fn bind(&mut self, id: FacadeBinderId, source: &str, kind: &Kind, names: &TsNames) -> String {
        let base = host_name_core(source);
        let rendered = if base.is_empty()
            || base == "B"
            || base.starts_with("__")
            || names.is_support_type(&base)
            || self.occupied.contains(&base)
        {
            // Legal Kio names retain at most one leading underscore through
            // host_name_core. This private class is also disjoint from the
            // nominal/support classes; the scope-local supply survives payload
            // substitution even when the nested plan reuses binder IDs.
            let name = format!("__KioType{}", self.next_private_binder);
            self.next_private_binder += 1;
            name
        } else {
            base
        };
        self.occupied.insert(rendered.clone());
        self.rendered.insert(id, rendered.clone());
        if matches!(kind, Kind::Star) {
            rendered
        } else {
            format!(
                "{rendered} extends {}",
                type_lambda_argument_constraint(kind, names)
            )
        }
    }

    fn lookup(&self, id: FacadeBinderId) -> Result<&str, EmitError> {
        self.rendered
            .get(&id)
            .map(String::as_str)
            .ok_or_else(|| internal_type_error("prepared facade refers to an unbound binder"))
    }
}

#[derive(Clone, Copy)]
enum TsAliasDisplay<'a> {
    None,
    Package {
        package: &'a Package<Routed>,
        prepared: &'a PreparedBoundaryCallableSites,
    },
    Occurrences {
        aliases: &'a BoundaryAliasUses,
        package: &'a Package<Routed>,
        prepared: &'a PreparedBoundaryCallableSites,
    },
    Arguments {
        package: &'a Package<Routed>,
        prepared: &'a PreparedBoundaryCallableSites,
    },
}

impl<'a> TsAliasDisplay<'a> {
    fn live_package(self) -> Option<(&'a Package<Routed>, &'a PreparedBoundaryCallableSites)> {
        match self {
            Self::None => None,
            Self::Package { package, prepared }
            | Self::Occurrences {
                package, prepared, ..
            }
            | Self::Arguments { package, prepared } => Some((package, prepared)),
        }
    }
}

#[derive(Clone, Copy)]
struct TsFacadeRenderContext<'a> {
    plan: &'a BoundaryFacadePlan,
    values: &'a ValuePlan,
    execution: &'a BoundaryFacadeExecutionPlan,
    transparent_payloads: &'a BTreeMap<QualifiedTypeName, BoundaryFacadeExecutionPlan>,
    nominals: &'a BoundaryNominalDependencies,
    names: &'a TsNames,
    scope: &'a TsFacadeScope,
    alias_display: TsAliasDisplay<'a>,
}

impl<'a> TsFacadeRenderContext<'a> {
    fn with_scope<'b>(self, scope: &'b TsFacadeScope) -> TsFacadeRenderContext<'b>
    where
        'a: 'b,
    {
        TsFacadeRenderContext {
            plan: self.plan,
            values: self.values,
            execution: self.execution,
            transparent_payloads: self.transparent_payloads,
            nominals: self.nominals,
            names: self.names,
            scope,
            alias_display: self.alias_display,
        }
    }
}

fn render_prepared_callable(
    site: PreparedBoundaryCallableSite<'_>,
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    names: &TsNames,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    let previous = std::mem::replace(
        &mut opaque_types.active_retained_at,
        site.retained()
            .map(|metadata| metadata.removed_at_version()),
    );
    let projection = if opaque_types.source_aliases.is_empty() {
        BoundaryAliasUses::default()
    } else {
        project_live_callable_aliases(package, site, |name| {
            opaque_types.source_aliases.contains_key(name)
        })
    };
    let rendered = render_prepared_callable_inner(
        site,
        TsAliasDisplay::Occurrences {
            aliases: &projection,
            package,
            prepared,
        },
        names,
        opaque_types,
    );
    opaque_types.active_retained_at = previous;
    rendered
}

fn render_prepared_callable_inner(
    site: PreparedBoundaryCallableSite<'_>,
    alias_display: TsAliasDisplay<'_>,
    names: &TsNames,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    let plan = site.plan();
    let entry = plan.entry();
    let presentation = site.presentation();
    let mut value_stage = 0;
    let mut scope = TsFacadeScope::default();
    let mut binders = Vec::new();
    let mut params = Vec::new();
    for (stage, presentation_stage) in entry
        .head_stages
        .into_iter()
        .zip(presentation.head_stages())
    {
        match (stage, presentation_stage) {
            (
                BoundaryCallableHeadStage::Type { id, binder },
                CallableExecutionStage::Type { .. },
            ) => binders.push(scope.bind(id, &binder.name, &binder.kind, names)),
            (BoundaryCallableHeadStage::Value { slots }, CallableExecutionStage::Value(layout)) => {
                let context = TsFacadeRenderContext {
                    plan: plan.facade(),
                    values: plan.value_plan(),
                    execution: presentation.root_uses(),
                    transparent_payloads: presentation.transparent_payloads(),
                    nominals: site.nominals(),
                    names,
                    scope: &scope,
                    alias_display,
                };
                let roots = match alias_display {
                    TsAliasDisplay::Occurrences { aliases, .. } => {
                        aliases.parameters.get(value_stage)
                    }
                    _ => None,
                };
                value_stage += 1;
                params.extend(render_callable_value_params(
                    context,
                    slots,
                    layout,
                    roots.map_or(&[], Vec::as_slice),
                    opaque_types,
                )?)
            }
            _ => {
                return Err(internal_type_error(
                    "prepared TypeScript callable stages disagree with presentation layout",
                ));
            }
        }
    }
    let context = TsFacadeRenderContext {
        plan: plan.facade(),
        values: plan.value_plan(),
        execution: presentation.root_uses(),
        transparent_payloads: presentation.transparent_payloads(),
        nominals: site.nominals(),
        names,
        scope: &scope,
        alias_display,
    };
    let result = render_facade_use(context, entry.returned, opaque_types)?;
    let generics = if binders.is_empty() {
        String::new()
    } else {
        format!("<{}>", binders.join(", "))
    };
    let parameter_names = crate::backends::js::emit::parameter_names(site);
    let params = params
        .into_iter()
        .enumerate()
        .map(|(index, ty)| format!("{}: {ty}", parameter_names[index]))
        .collect::<Vec<_>>();
    Ok(format!("{generics}({}) => {result}", params.join(", ")))
}

fn render_callable_value_params(
    context: TsFacadeRenderContext<'_>,
    slots: &[FacadeUseId],
    layout: &CallableValueStageLayout,
    parameter_roots: &[ValueUseId],
    opaque_types: &mut OpaqueTsTypes,
) -> Result<Vec<String>, EmitError> {
    let mut params = Vec::with_capacity(layout.public_parameter_count());
    for (index, source) in layout.public_params().iter().enumerate() {
        if let Some(&root) = parameter_roots.get(index) {
            params.push(render_value_use(context, root, opaque_types)?);
            continue;
        }
        if let Some(ty) =
            context
                .values
                .native_parameter_domain(source, slots, |step| match step {
                    ValueDomainStep::Value(id) => render_value_use(context, id, opaque_types),
                    ValueDomainStep::Product(left, right) => {
                        Ok(format!("{{ _0: {left}; _1: {right} }}"))
                    }
                })?
        {
            params.push(ty);
        }
    }
    Ok(params)
}

fn render_source_alias(
    name: &QualifiedTypeName,
    args: &[String],
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    let alias = &opaque_types.source_aliases[name];
    if args.len() != alias.arity {
        return Err(internal_type_error(
            "display alias argument count disagrees with its declaration",
        ));
    }
    if let Some(uses) = &mut opaque_types.collect_alias_bindings {
        uses.aliases.insert(name.clone());
    }
    let mut arguments = binding_argument(opaque_types.aliases_using_bindings.contains(name));
    arguments.extend_from_slice(args);
    Ok(ts_type_application(&alias.declaration, &arguments))
}

fn render_projected_alias(
    alias: &BoundaryAliasUse,
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    scope: &TsFacadeScope,
    names: &TsNames,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    let ambient = alias
        .scope
        .iter()
        .map(|(param, _)| param.clone())
        .collect::<Vec<_>>();
    let mut args = Vec::with_capacity(alias.arguments.len());
    for argument in &alias.arguments {
        let (prepared_argument, binders) =
            prepare_live_alias_display_argument(package, &ambient, argument, prepared, |name| {
                opaque_types.source_aliases.contains_key(name)
            })
            .map_err(|error| internal_type_error(&format!("TypeScript alias argument: {error}")))?;
        let mut argument_scope = scope.clone();
        argument_scope.rendered.clear();
        for (local, (_, parent)) in binders.into_iter().zip(&alias.scope) {
            argument_scope
                .rendered
                .insert(local, scope.lookup(*parent)?.to_owned());
        }
        let values = ValuePlan::from_facade(&prepared_argument.semantic);
        let context = TsFacadeRenderContext {
            plan: &prepared_argument.semantic,
            values: &values,
            execution: &prepared_argument.execution,
            transparent_payloads: &prepared_argument.transparent_payloads,
            nominals: &prepared_argument.nominals,
            names,
            scope: &argument_scope,
            alias_display: TsAliasDisplay::Arguments { package, prepared },
        };
        args.push(render_value_use(context, values.root(), opaque_types)?);
    }
    render_source_alias(&alias.name, &args, opaque_types)
}

fn render_facade_use(
    context: TsFacadeRenderContext<'_>,
    use_id: FacadeUseId,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    render_value_use(context, context.values.source(use_id), opaque_types)
}

fn render_value_use(
    context: TsFacadeRenderContext<'_>,
    root: ValueUseId,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    enum Task {
        Enter(ValueUseId),
        Binary(bool),
        Function,
        Apply {
            constructor: ValueUseId,
            len: usize,
            nominal: bool,
        },
        Forall {
            binder: String,
            prior: TsFacadeScope,
        },
    }
    let mut scope = context.scope.clone();
    let mut tasks = vec![Task::Enter(root)];
    let mut rendered = Vec::new();
    while let Some(task) = tasks.pop() {
        match task {
            Task::Enter(id) => {
                if let TsAliasDisplay::Occurrences {
                    aliases,
                    package,
                    prepared,
                } = context.alias_display
                    && let Some(alias) = aliases.uses.get(&id)
                {
                    rendered.push(render_projected_alias(
                        alias,
                        package,
                        prepared,
                        &scope,
                        context.names,
                        opaque_types,
                    )?);
                    continue;
                }
                match context.values.use_at(id) {
                    ValueUse::Unit => rendered.push("null".to_owned()),
                    ValueUse::Bottom => rendered.push("never".to_owned()),
                    ValueUse::Bound(binder) => rendered.push(scope.lookup(*binder)?.to_owned()),
                    ValueUse::Nominal(name) => rendered.push(render_facade_nominal(
                        context.with_scope(&scope),
                        name,
                        Vec::new(),
                        opaque_types,
                    )?),
                    ValueUse::Apply { constructor, args } => {
                        let nominal =
                            matches!(context.values.use_at(*constructor), ValueUse::Nominal(_));
                        tasks.push(Task::Apply {
                            constructor: *constructor,
                            len: args.len(),
                            nominal,
                        });
                        tasks.extend(args.iter().rev().copied().map(Task::Enter));
                        if !nominal {
                            tasks.push(Task::Enter(*constructor));
                        }
                    }
                    ValueUse::Product { left, right } | ValueUse::Sum { left, right } => {
                        tasks.push(Task::Binary(matches!(
                            context.values.use_at(id),
                            ValueUse::Sum { .. }
                        )));
                        tasks.push(Task::Enter(*right));
                        tasks.push(Task::Enter(*left));
                    }
                    ValueUse::Function { domain, result, .. } => {
                        tasks.push(Task::Function);
                        tasks.push(Task::Enter(*result));
                        tasks.push(Task::Enter(*domain));
                    }
                    ValueUse::Forall { binder, result } => {
                        let metadata = context.values.binder(*binder);
                        let prior = scope.clone();
                        let binder =
                            scope.bind(*binder, &metadata.name, &metadata.kind, context.names);
                        tasks.push(Task::Forall { binder, prior });
                        tasks.push(Task::Enter(*result));
                    }
                }
            }
            Task::Binary(sum) => {
                let right = rendered.pop().expect("binary value has a right child");
                let left = rendered.pop().expect("binary value has a left child");
                rendered.push(if sum {
                    format!("({{ _0: {left} }} | {{ _1: {right} }})")
                } else {
                    format!("{{ _0: {left}; _1: {right} }}")
                });
            }
            Task::Function => {
                let result = rendered.pop().expect("function value has a result");
                let domain = rendered.pop().expect("function value has a domain");
                rendered.push(format!("{}<{domain}, {result}>", context.names.callable));
            }
            Task::Forall { binder, prior } => {
                let result = rendered.pop().expect("forall value has a result");
                rendered.push(format!("{}<<{binder}>() => {result}>", context.names.poly));
                scope = prior;
            }
            Task::Apply {
                constructor,
                len,
                nominal,
            } => {
                let args = rendered.split_off(rendered.len() - len);
                let result = if nominal {
                    let ValueUse::Nominal(name) = context.values.use_at(constructor) else {
                        unreachable!()
                    };
                    render_facade_nominal(context.with_scope(&scope), name, args, opaque_types)?
                } else {
                    let head = rendered.pop().expect("application has a constructor");
                    let kind = context.values.kind(constructor, |name| {
                        context
                            .nominals
                            .declaration(name)
                            .map(BoundaryNominalDeclaration::kind)
                            .ok_or_else(|| {
                                internal_type_error(
                                    "prepared constructor has its exact nominal declaration",
                                )
                            })
                    })?;
                    render_facade_application(
                        &head,
                        kind_argument_domains(&kind).into_iter(),
                        &args,
                        context.names,
                    )?
                };
                rendered.push(result);
            }
        }
    }
    assert_eq!(rendered.len(), 1, "a rendered value has one root");
    Ok(rendered.pop().unwrap())
}

#[derive(Clone)]
enum TsRuntimeShapeExpr {
    Atom,
    Nominal(QualifiedTypeName, Vec<TsRuntimeShapeExpr>),
    Compound(Vec<TsRuntimeShapeExpr>),
}

fn materialize_runtime_shape(
    plan: &BoundaryFacadePlan,
    use_id: FacadeUseId,
    substitutions: &BTreeMap<FacadeBinderId, TsRuntimeShapeExpr>,
) -> TsRuntimeShapeExpr {
    match plan.use_at(use_id) {
        FacadeUse::Bound { binder, .. } => substitutions
            .get(binder)
            .cloned()
            .unwrap_or(TsRuntimeShapeExpr::Atom),
        FacadeUse::Nominal { name, .. } => TsRuntimeShapeExpr::Nominal(name.clone(), Vec::new()),
        FacadeUse::Apply {
            constructor, args, ..
        } => {
            if let FacadeUse::Nominal { name, .. } = plan.use_at(*constructor) {
                TsRuntimeShapeExpr::Nominal(
                    name.clone(),
                    args.iter()
                        .map(|arg| materialize_runtime_shape(plan, *arg, substitutions))
                        .collect(),
                )
            } else {
                TsRuntimeShapeExpr::Atom
            }
        }
        FacadeUse::Product { args, .. } | FacadeUse::Sum { args, .. } => {
            TsRuntimeShapeExpr::Compound(
                args.iter()
                    .map(|arg| materialize_runtime_shape(plan, *arg, substitutions))
                    .collect(),
            )
        }
        FacadeUse::Unit { .. }
        | FacadeUse::Bottom { .. }
        | FacadeUse::Function { .. }
        | FacadeUse::Forall { .. } => TsRuntimeShapeExpr::Atom,
    }
}

fn transparent_shape_reaches(
    expression: &TsRuntimeShapeExpr,
    root: &QualifiedTypeName,
    nominals: &BoundaryNominalDependencies,
    active: &mut BTreeSet<QualifiedTypeName>,
) -> bool {
    match expression {
        TsRuntimeShapeExpr::Atom => false,
        TsRuntimeShapeExpr::Compound(children) => children
            .iter()
            .any(|child| transparent_shape_reaches(child, root, nominals, active)),
        TsRuntimeShapeExpr::Nominal(name, args) => {
            if name == root {
                return true;
            }
            if !active.insert(name.clone()) {
                return false;
            }
            let reaches = match nominals
                .declaration(name)
                .and_then(BoundaryNominalDeclaration::public_structural_payload)
            {
                Some(payload) if payload.declaration_binders().len() == args.len() => {
                    let substitutions = payload
                        .declaration_binders()
                        .iter()
                        .copied()
                        .zip(args.iter().cloned())
                        .collect();
                    let expanded = materialize_runtime_shape(
                        payload.facade(),
                        payload.payload_root(),
                        &substitutions,
                    );
                    transparent_shape_reaches(&expanded, root, nominals, active)
                }
                _ => false,
            };
            active.remove(name);
            reaches
        }
    }
}

fn transparent_payload_is_recursive(
    name: &QualifiedTypeName,
    payload: &BoundaryNewtypePayloadPlan,
    nominals: &BoundaryNominalDependencies,
) -> bool {
    let substitutions = payload
        .declaration_binders()
        .iter()
        .copied()
        .map(|binder| (binder, TsRuntimeShapeExpr::Atom))
        .collect();
    let payload =
        materialize_runtime_shape(payload.facade(), payload.payload_root(), &substitutions);
    transparent_shape_reaches(&payload, name, nominals, &mut BTreeSet::new())
}

fn render_facade_nominal(
    context: TsFacadeRenderContext<'_>,
    name: &QualifiedTypeName,
    rendered_args: Vec<String>,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    if matches!(context.alias_display, TsAliasDisplay::Arguments { .. })
        && opaque_types.source_aliases.contains_key(name)
    {
        return render_source_alias(name, &rendered_args, opaque_types);
    }
    let declaration = context.nominals.declaration(name).ok_or_else(|| {
        internal_type_error(&format!(
            "prepared facade omitted nominal dependency `{}.{}`",
            name.module_segments().join("/"),
            name.name()
        ))
    })?;
    match declaration {
        BoundaryNominalDeclaration::HostType {
            type_params,
            binding,
        } => match binding {
            BoundaryHostTypeBinding::Role(role) => {
                if !rendered_args.is_empty() || !type_params.is_empty() {
                    return Err(internal_type_error(
                        "a role-bearing host type reached TypeScript at positive arity",
                    ));
                }
                Ok(role_to_ts_type(*role).to_owned())
            }
            BoundaryHostTypeBinding::Roleless => {
                opaque_types.use_bindings();
                let module = name.module_segments().join("/");
                let head = if matches!(
                    opaque_types.host_binding_origins.get(name),
                    Some(BoundaryHostBindingOrigin::Retained { .. })
                ) {
                    let binding = format!(
                        "__{}RetainedHostBinding<B, {}, {}>",
                        context.names.handle,
                        ts_string_literal(&ts_host_module_path(&module)),
                        ts_string_literal(&host_name_core(name.name()))
                    );
                    if rendered_args.len() < type_params.len() {
                        // An omitted historical binding is unknown. Only a supplied
                        // witness of the declared kind can serve as a constructor.
                        let witness =
                            type_lambda_argument_constraint(&declaration.kind(), context.names);
                        format!("globalThis.Extract<{binding}, {witness}>")
                    } else {
                        binding
                    }
                } else {
                    format!(
                        "B[{}][{}]",
                        ts_string_literal(&ts_host_module_path(&module)),
                        ts_string_literal(&host_name_core(name.name()))
                    )
                };
                render_facade_application(
                    &head,
                    type_params.iter().map(|parameter| parameter.kind()),
                    &rendered_args,
                    context.names,
                )
            }
        },
        BoundaryNominalDeclaration::Newtype { type_params, .. } => {
            if rendered_args.len() > type_params.len() {
                return Err(internal_type_error(
                    "newtype application exceeds its declared arity",
                ));
            }
            if rendered_args.len() < type_params.len() {
                opaque_types.use_bindings();
                let witness = TypePath::owned(&context.names.type_lambda, name).reference();
                return render_facade_application(
                    &format!("{witness}<B>"),
                    type_params.iter().map(|parameter| parameter.kind()),
                    &rendered_args,
                    context.names,
                );
            }
            let transparent_payload = declaration.public_structural_payload();
            let nominal = transparent_payload.is_none()
                || transparent_payload.is_some_and(|payload| {
                    transparent_payload_is_recursive(name, payload, context.nominals)
                });
            let carrier = opaque_ts_type_name(&name.module_segments().join("/"), name.name());
            if nominal {
                opaque_types.use_bindings();
                opaque_types.insert(
                    carrier.clone(),
                    type_params
                        .iter()
                        .map(|param| param.kind().clone())
                        .collect(),
                    name,
                );
                let mut all = vec!["B".to_owned()];
                all.extend(rendered_args);
                return Ok(format!(
                    "{}<{}>",
                    TypePath::owned(&context.names.types, name).reference(),
                    all.join(", ")
                ));
            }
            if opaque_types.structural_stack.contains(&carrier) {
                opaque_types.use_bindings();
                opaque_types.insert_recursive_structural(name);
                let mut all = vec!["B".to_owned()];
                all.extend(rendered_args);
                return Ok(format!(
                    "{}<{}>",
                    TypePath::owned(&context.names.types, name).reference(),
                    all.join(", ")
                ));
            }
            let payload =
                transparent_payload.expect("a transparent declaration owns a prepared payload");
            let payload_presentation = context.transparent_payloads.get(name).ok_or_else(|| {
                internal_type_error(
                    "prepared transparent TypeScript nominal has no payload presentation layout",
                )
            })?;
            opaque_types.structural_stack.push(carrier.clone());
            let rendered_payload = render_newtype_payload(
                context,
                name,
                payload,
                &rendered_args,
                payload_presentation,
                opaque_types,
            );
            let popped = opaque_types.structural_stack.pop();
            debug_assert_eq!(popped.as_deref(), Some(carrier.as_str()));
            let rendered_payload = rendered_payload?;
            Ok(format!(
                "{{ {}: {rendered_payload} }}",
                ts_property_key(&host_name_core(name.name()))
            ))
        }
    }
}

fn render_newtype_payload(
    context: TsFacadeRenderContext<'_>,
    name: &QualifiedTypeName,
    payload: &BoundaryNewtypePayloadPlan,
    args: &[String],
    payload_execution: &BoundaryFacadeExecutionPlan,
    opaque_types: &mut OpaqueTsTypes,
) -> Result<String, EmitError> {
    if payload.declaration_binders().len() != args.len() {
        return Err(internal_type_error(
            "prepared newtype payload binder arity disagrees with its application",
        ));
    }
    let mut nested = context.scope.clone();
    for (binder, argument) in payload.declaration_binders().iter().zip(args) {
        nested.occupied.insert(argument.clone());
        nested.rendered.insert(*binder, argument.clone());
    }
    let live_package = context
        .alias_display
        .live_package()
        .filter(|_| opaque_types.active_retained_at.is_none());
    let projection = live_package
        .filter(|_| !opaque_types.source_aliases.is_empty())
        .map(|(package, _)| {
            opaque_types
                .alias_payloads
                .entry(name.clone())
                .or_insert_with(|| {
                    std::sync::Arc::new(project_live_nominal_payload_aliases(
                        package,
                        name,
                        payload,
                        |name| opaque_types.source_aliases.contains_key(name),
                    ))
                })
                .clone()
        });
    let payload_context = TsFacadeRenderContext {
        plan: payload.facade(),
        values: payload.value_plan(),
        execution: payload_execution,
        transparent_payloads: context.transparent_payloads,
        nominals: context.nominals,
        names: context.names,
        scope: context.scope,
        alias_display: match (projection.as_deref(), live_package) {
            (Some(aliases), Some((package, prepared))) => TsAliasDisplay::Occurrences {
                aliases,
                package,
                prepared,
            },
            _ => TsAliasDisplay::None,
        },
    }
    .with_scope(&nested);
    render_facade_use(payload_context, payload.payload_root(), opaque_types)
}

fn catalog_binder(index: usize, names: &TsNames) -> String {
    let preferred = format!("T{index}");
    if names.source_alias_names.contains(&preferred) {
        format!("__KioTypeArg{index}")
    } else {
        preferred
    }
}

fn render_facade_application<'a>(
    head: &str,
    domains: impl ExactSizeIterator<Item = &'a Kind>,
    args: &[String],
    names: &TsNames,
) -> Result<String, EmitError> {
    let arity = domains.len();
    if args.len() > arity {
        return Err(internal_type_error(
            "prepared type application exceeds constructor arity",
        ));
    }
    if args.is_empty() {
        return Ok(head.to_owned());
    }
    let arguments = args.join(", ");
    if args.len() == arity {
        return Ok(format!("{}<{head}, readonly [{arguments}]>", names.apply));
    }
    // The checked residual kind is already known. A public Bind over a generic
    // host witness still has error branches and cannot satisfy a kind bound.
    let remaining = domains
        .skip(args.len())
        .map(|kind| type_lambda_argument_constraint(kind, names))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "{}<{head}, readonly [{arguments}], readonly [{remaining}]>",
        names.partial_type_lambda
    ))
}

fn newtype_witness_name(names: &TsNames, name: &QualifiedTypeName) -> String {
    format!(
        "__{}NewtypeK_H{}",
        names.handle,
        js::encoded_newtype_identity(&name.module_segments().join("/"), name.name())
    )
}

// =========================================================================
// create factory
// =========================================================================

/// Render the validated `create<B>` declaration. A hostful package
/// takes `<Handle>Host<B>`, allowing `B` to infer from an annotation. A
/// hostless package takes no runtime argument but requires explicit `B` while
/// live roleless slots remain. With no slots, `B` defaults to the empty base
/// map; the root parameter stays present for removal stability. The factory
/// is also the JS module's named export.
fn render_create_package(
    prepared: &PreparedBoundaryCallableSites,
    brand: &Brand,
    names: &TsNames,
    out: &mut String,
) {
    let host_required = prepared.sites().any(|site| {
        site.execution().is_some()
            && matches!(
                site.site().owner(),
                BoundaryFacadeSiteOwner::HostFunction { .. }
            )
    });
    let bindings_required = prepared.host_bindings().any(|binding| {
        matches!(binding.binding(), BoundaryHostTypeBinding::Roleless)
            && matches!(binding.origin(), BoundaryHostBindingOrigin::Live)
    });
    let private = format!("__{}", brand.handle);
    let default = if bindings_required {
        "never"
    } else {
        names.host_types.as_str()
    };
    let valid_args = if host_required {
        format!("[host: {}<__KioBindings>]", brand.host_ty)
    } else {
        "[]".to_owned()
    };
    // The package handle itself may be named B; its factory binder must
    // remain outside the public brand mapping.
    out.push('\n');
    let instructions = match (host_required, bindings_required) {
        (true, true) => format!(
            "Define a type map B extending `{}`. Pass an object of type `{}<B>` to `create(host)`. The package keeps these functions.",
            names.host_types, brand.host_ty
        ),
        (true, false) => format!(
            "Supply the functions in `{}` on a nested object. Call `create(host)` to bind them to this package.",
            brand.host_ty
        ),
        (false, true) => format!(
            "Define a type map B extending `{}` and call `create<B>()`. No host functions are required.",
            names.host_types
        ),
        (false, false) => {
            "Call `create()` to get the package. No host functions are required.".to_owned()
        }
    };
    out.push_str(&super::super::doc::jsdoc(&instructions));
    out.push_str(&format!(
        "export function create<__KioBindings extends {} = {default}>(\n  ...args: [__KioBindings] extends [never]\n    ? [error: {}<\"host-type bindings must be selected\">]\n    : {private}Errors<__KioBindings> extends never\n      ? {valid_args}\n      : [error: {private}Errors<__KioBindings>]\n): {}<__KioBindings>;\n",
        names.host_types, names.type_error, brand.handle
    ));
}

// =========================================================================
