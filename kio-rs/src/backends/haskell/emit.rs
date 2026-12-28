//! Haskell backend — IR → Haskell package lowering.
//!
//! Consumes a `Package<Routed>` (post-recovery + post-resolution-lowering)
//! and produces a self-contained Haskell package as a [`HaskellPackage`].
//!
//! ## Body representation
//!
//! The native body ([`super::native`]) renders Routed IR at its Haskell
//! types: an abstract application `F[A]` becomes `f a`, parametric source
//! newtypes retain declaration-stable nominal heads, and host types remain
//! exact associated-family applications. Private universal carriers and
//! their conversions support the typed FFI skin ([`super::runtime`]).
//!
//! Kio's strict evaluation is preserved in Haskell's lazy host:
//!
//! - **Effect order** sequences through the monad. A host call is `m a`;
//!   the body sequences sub-expressions with `>>=` (a `do` block) so host
//!   effects fire in Kio's evaluation order, and the value is produced with
//!   `pure`.
//! - **Value strictness** forces bound values. A `let` / `Seq` binding's
//!   value is forced (`seq` / the private runtime helper / strict fields) so a
//!   bound Kio value is evaluated when the strict semantics says it is, not
//!   lazily on first use.
//!
//! ## Skin
//!
//! The prepared facade describes the public operations, and
//! [`super::skin::HaskellShapes`] renders their native types. Package
//! creation captures the context in a private record of host functions.
//! The public entry modules expose wrappers which accept the package handle.

mod public_types;
pub(super) mod rows;

use std::collections::BTreeMap;

use crate::ast::{Kind, Routed, Type, TypeParam};
use crate::backends::boundary_facade::{
    BoundaryFacadeSiteOwner, BoundaryFacadeSupportOrigin, PreparedBoundaryCallableSites,
};
use crate::backends::haskell::facade::{
    HaskellCallableHeadStage, HaskellFacadeCatalog, HaskellStructuralOccurrence,
};
use crate::pass::resolve::Package;

use super::naming::{
    BoundaryId, BoundaryStep, HaskellName, ItemId, ModuleItemId, NameClaims, PatternId,
    StructuralNames, SumPatternId,
};

/// An unrecoverable error during Haskell emit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitError {
    pub message: String,
}

impl EmitError {
    pub fn unsupported(message: impl Into<String>) -> Self {
        EmitError {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Emitted Haskell package, including its public and private modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaskellPackage {
    /// Owner-scoped host type modules, keyed by their dotted module names.
    pub owner_type_modules: Vec<(String, String)>,
    /// Owner-scoped host capability classes.
    pub owner_host_modules: Vec<(String, String)>,
    /// Private core module used by owner-scoped facades.
    pub core_module: (String, String),
    /// Root facade for the owner-class host contract.
    pub root_module: String,
    /// Public functions grouped by source module.
    pub public_modules: Vec<(String, String)>,
    /// Hidden support and nominal declaration modules.
    pub internal_modules: Vec<(String, String)>,
    /// Public nominal member modules.
    pub member_modules: Vec<(String, String)>,
    /// Public package-interface modules.
    pub interface_modules: Vec<(String, String)>,
    /// Cabal manifest filename and contents.
    pub cabal_manifest: (String, String),
}

/// Namespace-derived Haskell names and the allocated module paths.
pub(crate) struct HaskellNames {
    pub ns: String,
    module_paths: Option<super::path_plan::ModulePlan>,
    pub handle: String,
    pub host_ty: String,
    pub host_types_ty: String,
    pub factory: String,
    pub product_family: String,
    pub sum_family: String,
    pub structural_names: StructuralNames,
    pub runtime_names: super::naming::RuntimeNames,
    pub standard_names: super::naming::StandardNames,
}

impl HaskellNames {
    pub(crate) fn derive(ns: &str) -> HaskellNames {
        let stem = ns.rsplit('.').next().unwrap_or(ns);
        let structural_names = StructuralNames::new(ns);
        let host_ty = format!("{stem}Host");
        let host_types_ty = format!("{stem}HostTypes");
        let factory = format!("create{stem}");
        let product_family = structural_names.product_family().to_owned();
        let sum_family = structural_names.sum_family().to_owned();
        let runtime_names = super::naming::RuntimeNames::new(ns);
        let standard_names = super::naming::StandardNames::new(ns);
        HaskellNames {
            host_ty,
            host_types_ty,
            factory,
            product_family,
            sum_family,
            structural_names,
            runtime_names,
            standard_names,
            ns: ns.to_owned(),
            module_paths: None,
            handle: super::naming::PACKAGE_HANDLE.to_owned(),
        }
    }

    fn module_path(&self, role: &str, exact: &str, preferred: String) -> String {
        self.module_paths
            .as_ref()
            .and_then(|paths| paths.lookup(&super::path_plan::identity(role, exact)))
            .map_or(preferred, str::to_owned)
    }

    fn view_module(&self, site: &super::facade::HaskellFacadeSite, preferred: String) -> String {
        self.module_paths.as_ref().map_or(preferred, |paths| {
            paths
                .module(&super::path_plan::view_identity(site.id()))
                .to_owned()
        })
    }

    fn fixed_module(&self, role: &str, suffix: &str) -> String {
        self.module_path(role, "", format!("{}.{suffix}", self.ns))
    }

    fn owner_module(&self, role: &str, package: &str, owner: &str) -> String {
        let suffix = super::layout::owner_suffix(package, owner).join(".");
        let preferred = match role {
            "export" => format!("{}.{suffix}", self.ns),
            "host" => format!("{}.Host.{suffix}", self.ns),
            "host-types" => format!("{}.Host.Types.{suffix}", self.ns),
            "nominal" => format!("{}.Internal.Nominal.{suffix}", self.ns),
            _ => unreachable!("unknown Haskell owner module role"),
        };
        self.module_path(role, owner, preferred)
    }
}

/// Lower a typed (post-recovery) Kio package to a Haskell package whose
/// package module is `module <ns>`.
pub fn lower_package(package: &Package<Routed>, ns: &str) -> Result<HaskellPackage, EmitError> {
    lower_package_with_signature(package, ns, None)
}

/// Lower a typed Kio package while preserving the compatibility members
/// recovered from its signature changelog.
pub fn lower_package_with_signature(
    package: &Package<Routed>,
    ns: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
) -> Result<HaskellPackage, EmitError> {
    lower_package_with_history(package, ns, None, sig, &Default::default())
        .map(|(package, _)| package)
}

/// Return the package and the sorted list of modules it exposes. The source
/// layout and Cabal descriptor must agree even when history changes a name.
pub(crate) fn lower_package_with_history(
    package: &Package<Routed>,
    ns: &str,
    cabal_name: Option<&str>,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    history: &super::HaskellPublicHistory,
) -> Result<(HaskellPackage, Vec<String>), EmitError> {
    package.package_file().ok_or_else(|| {
        EmitError::unsupported(
            "Haskell emitter requires a package file (`<pkg>.pkg.kio`); a package without one has no package boundary to expose",
        )
    })?;

    let prepared =
        PreparedBoundaryCallableSites::collect(package, sig.map(|(_, replayed)| replayed))
            .unwrap_or_else(|error| {
                unreachable!(
                    "post-recovery Haskell emission and replay_sig_for_build-validated retained \
                     interfaces must produce a valid PreparedBoundaryCallableSites catalog: \
                     {error}"
                )
            });
    let owner_names = HaskellNames::derive(ns);
    let mut owner_shapes =
        super::skin::HaskellShapes::new_with_prepared(package, &owner_names, &prepared);
    let mut owner_facade = HaskellFacadeCatalog::new(&prepared, &owner_shapes);
    #[cfg(debug_assertions)]
    for site in prepared.sites() {
        let semantic = super::facade::plan_has_view_patterns(
            site.plan(),
            site.presentation().head_stages(),
            site.nominals(),
            &Default::default(),
            |name| {
                !owner_shapes.newtype_has_nominal_boundary_carrier(
                    &name.module_segments().join("/"),
                    name.name(),
                )
            },
        );
        debug_assert_eq!(semantic, owner_facade.has_view_patterns(site.site()));
    }
    let mut row_aliases = prepared
        .public_aliases(package, None)
        .map_err(|e| EmitError::unsupported(e.to_string()))?;
    row_aliases
        .retain(|_, alias| alias.row_fields(&prepared).is_some() || rows::is_sum(&alias.plan));
    let row_names =
        super::row_names::RowNames::new(&row_aliases, &prepared, &history.owner_items, |name| {
            owner_shapes.newtype_has_nominal_boundary_carrier(
                &name.module_segments().join("/"),
                name.name(),
            )
        })
        .map_err(EmitError::unsupported)?;
    owner_facade.realize_rows(&row_aliases, &owner_shapes);
    owner_facade.select_named_rows(package, &prepared, &row_aliases);
    let mut view_sites = Vec::new();
    for site in owner_facade.sites() {
        let ffi = render_ffi_site_views(site, &owner_facade, &owner_shapes)?;
        if ffi.has_pattern_synonyms {
            view_sites.push((site, ffi));
        }
    }
    let package_name = &package
        .package_file()
        .expect("the package boundary was checked above")
        .package_name;
    let mut host_owners = prepared
        .host_bindings()
        .map(|binding| binding.name().module_segments().join("/"))
        .collect::<std::collections::BTreeSet<_>>();
    host_owners.extend(
        owner_facade
            .sites()
            .filter(|&site| {
                matches!(
                    site.id().owner(),
                    BoundaryFacadeSiteOwner::HostFunction { .. }
                )
            })
            .map(|site| site.id().module_segments().join("/")),
    );
    let mut native = super::native::PreparedNative::collect(package, &owner_names, &prepared)?;
    let nominal_owners = native.nominal_owners();
    let public_nominal_owners = native.public_nominal_owners();
    let exposed_nominal_owners = native.exposed_nominal_owners();
    let mut public_owners = public_nominal_owners.clone();
    public_owners.extend(
        row_aliases
            .keys()
            .map(|key| key.module_segments().join("/")),
    );
    let mut member_owners = std::collections::BTreeSet::new();
    for site in owner_facade.sites().filter(|site| site.entry().is_live()) {
        let owner = site.id().module_segments().join("/");
        match site.id().owner() {
            BoundaryFacadeSiteOwner::ExportedFunction { .. } => {
                public_owners.insert(owner);
            }
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, .. }
            | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. } => {
                member_owners.insert((owner, newtype.clone()));
            }
            BoundaryFacadeSiteOwner::HostFunction { .. } => {}
        }
    }
    // Gather actual files before rendering references. Public identities are
    // allocated with their history before private file names are selected.
    use super::path_plan::{ModuleClaim, ModulePlan, identity as module_identity};
    let mut module_claims = Vec::new();
    let mut add_claim =
        |role: &str, exact: &str, preferred: String, source_module: bool, public_identity: bool| {
            module_claims.push(ModuleClaim {
                id: module_identity(role, exact),
                preferred,
                source_module,
                public_identity,
            });
        };
    add_claim("root", "", owner_names.ns.clone(), false, true);
    for (role, suffix) in [
        ("core", "Internal.Core"),
        ("internal-types", "Internal.Types"),
        ("interface", "Interface"),
    ] {
        add_claim(
            role,
            "",
            format!("{}.{suffix}", owner_names.ns),
            false,
            role == "interface",
        );
    }
    for owner in &public_owners {
        let suffix = super::layout::owner_suffix(package_name, owner).join(".");
        add_claim(
            "export",
            owner,
            format!("{}.{suffix}", owner_names.ns),
            true,
            true,
        );
    }
    for (owner, nominal) in &member_owners {
        let suffix = super::layout::owner_suffix(package_name, owner).join(".");
        let leaf = super::layout::type_module_segment(nominal);
        add_claim(
            "member",
            &format!("{owner}/{nominal}"),
            format!("{}.Types.{suffix}.{leaf}", owner_names.ns),
            false,
            true,
        );
    }
    for owner in &host_owners {
        let suffix = super::layout::owner_suffix(package_name, owner).join(".");
        add_claim(
            "host",
            owner,
            format!("{}.Host.{suffix}", owner_names.ns),
            false,
            true,
        );
        add_claim(
            "host-types",
            owner,
            format!("{}.Host.Types.{suffix}", owner_names.ns),
            false,
            true,
        );
    }
    for owner in &nominal_owners {
        let suffix = super::layout::owner_suffix(package_name, owner).join(".");
        add_claim(
            "nominal",
            owner,
            format!("{}.Internal.Nominal.{suffix}", owner_names.ns),
            false,
            exposed_nominal_owners.contains(owner),
        );
    }
    let view_role_root = format!("{}.Interface.Views", owner_names.ns);
    for (site, _) in &view_sites {
        module_claims.push(ModuleClaim {
            id: super::path_plan::view_identity(site.id()),
            preferred: view_module_name(&view_role_root, package_name, site.id()),
            source_module: false,
            public_identity: true,
        });
    }
    let module_plan =
        ModulePlan::new(module_claims, &history.modules).map_err(EmitError::unsupported)?;
    debug_assert_eq!(
        module_plan.module(&module_identity("root", "")),
        owner_names.ns
    );
    native.apply_module_paths(&module_plan, &row_names);
    owner_shapes.apply_module_paths(&module_plan, &row_names);
    let mut owner_types = owner_shapes.host_types().declarations_by_owner();
    let owner_types = host_owners
        .iter()
        .map(|owner| {
            (
                owner.clone(),
                owner_types.remove(owner.as_str()).unwrap_or_default(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let core_name = module_plan.module(&module_identity("core", "")).to_owned();
    let mut planned_names = HaskellNames::derive(ns);
    planned_names.module_paths = Some(module_plan);
    let names = &planned_names;
    let row_types = row_aliases
        .iter()
        .map(|(key, alias)| {
            let ty = rows::prepare(
                key,
                alias,
                &row_names,
                &prepared,
                &owner_facade,
                &owner_shapes,
            )?;
            Ok((key.clone(), ty))
        })
        .collect::<Result<BTreeMap<_, _>, EmitError>>()?;
    let named_uses = rows::applications(
        package,
        package_name,
        names,
        &owner_facade,
        &owner_shapes,
        &row_types,
        &prepared,
    )?;
    native.set_row_names(named_uses);

    let aliases = render_core_aliases(&owner_facade, &owner_shapes)?;
    let (core_hs, emitted_native) = render_core(
        package,
        &owner_shapes,
        &owner_facade,
        names,
        &native,
        &core_name,
        &aliases,
    )?;
    let public_types = public_types::PublicTypeNames::new(
        names,
        package_name,
        &emitted_native.type_decls,
        &public_owners,
        &owner_types,
        &row_types,
        aliases.exported_names,
    );
    let mut owner_rows = BTreeMap::<String, rows::OwnerRows>::new();
    for (key, row_type) in row_types {
        let owner = key.module_segments().join("/");
        let row = rows::render(
            &key,
            row_type,
            &owner_facade,
            &owner_shapes,
            &names.owner_module("export", package_name, &owner),
            native.row_names(),
            &public_types,
        )?;
        let target = owner_rows.entry(owner).or_default();
        target.imports.extend(row.imports);
        target.exports.extend(row.exports);
        target.body.push_str(&row.body);
    }
    let native = emitted_native;
    debug_assert_eq!(
        nominal_owners,
        native
            .type_decls
            .iter()
            .map(|declaration| declaration.owner.clone())
            .collect(),
        "pre-render nominal owners match emitted nominal modules"
    );
    debug_assert_eq!(
        public_nominal_owners,
        native
            .type_decls
            .iter()
            .filter(|declaration| declaration.is_public())
            .map(|declaration| declaration.owner.clone())
            .collect(),
        "pre-render public nominal owners match emitted owner modules"
    );
    let mut owner_methods: std::collections::BTreeMap<String, Vec<_>> =
        std::collections::BTreeMap::new();
    for method in &native.host_methods {
        owner_methods
            .entry(method.owner.clone())
            .or_default()
            .push(method);
    }
    let root_module = render_owner_root(
        names,
        package_name,
        &owner_types,
        &owner_methods,
        &native.public_functions,
    );
    let interface = render_package_interface(names, package_name, &owner_types);
    let mut public_functions: std::collections::BTreeMap<String, Vec<_>> =
        std::collections::BTreeMap::new();
    for function in &native.public_functions {
        public_functions
            .entry(function.owner.clone())
            .or_default()
            .push(function);
    }
    for nominal in &native.type_decls {
        if nominal.is_public() {
            public_functions.entry(nominal.owner.clone()).or_default();
        }
    }
    for owner in owner_rows.keys() {
        public_functions.entry(owner.clone()).or_default();
    }
    debug_assert_eq!(public_owners, public_functions.keys().cloned().collect());
    let mut view_docs = BTreeMap::new();
    let mut view_modules = Vec::new();
    for (site, ffi) in view_sites {
        let module = names.view_module(
            site,
            view_module_name(&view_role_root, package_name, site.id()),
        );
        if site.entry().is_live() {
            let owner = site.id().module_segments().join("/");
            let key = match site.id().owner() {
                BoundaryFacadeSiteOwner::HostFunction { name } => host_field_name(&owner, name),
                BoundaryFacadeSiteOwner::ExportedFunction { name } => {
                    export_wrapper_name(&owner, name)
                }
                BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
                | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                    export_newtype_wrapper_name(&owner, newtype, member)
                }
            };
            let mut note = format!("For flat patterns, use @import qualified {module} as View@.");
            if let Some((pattern, width)) = &ffi.result_pattern {
                note.push_str(&format!(
                    " Build or match the {width} result fields with @View.{pattern}@."
                ));
            }
            view_docs.insert(key, note);
        }
        view_modules.push((
            module.clone(),
            render_view_module(&module, names, ffi, site.entry().origin()),
        ));
    }
    let public_scope = PublicModuleScope {
        package_name,
        names,
        nominals: &native.type_decls,
        types: &public_types,
        rows: &owner_rows,
        view_docs: &view_docs,
    };
    let mut public_modules: Vec<_> = public_functions
        .into_iter()
        .map(|(owner, functions)| {
            let module = names.owner_module("export", package_name, &owner);
            let body = render_public_functions_module(
                &module,
                &owner,
                &public_scope,
                &functions,
                Some(&row_names),
            );
            (module, finalize_hs_file(body))
        })
        .collect();
    public_modules.extend(view_modules);
    let mut member_groups: std::collections::BTreeMap<(String, String), Vec<_>> =
        std::collections::BTreeMap::new();
    for member in &native.public_members {
        member_groups
            .entry((member.owner.clone(), member.nominal.clone()))
            .or_default()
            .push(member);
    }
    debug_assert_eq!(member_owners, member_groups.keys().cloned().collect());
    let member_modules: Vec<_> = member_groups
        .into_iter()
        .map(|((owner, nominal), members)| {
            let suffix = super::layout::owner_suffix(package_name, &owner).join(".");
            let leaf = super::layout::type_module_segment(&nominal);
            let module = names.module_path(
                "member",
                &format!("{owner}/{nominal}"),
                format!("{}.Types.{suffix}.{leaf}", names.ns),
            );
            let functions: Vec<_> = members
                .iter()
                .map(|member| super::native::NativePublicFunction {
                    owner: member.owner.clone(),
                    name: member.member.clone(),
                    core_name: member.core_name.clone(),
                    ty: member.ty.clone(),
                    doc: String::new(),
                })
                .collect();
            let references: Vec<_> = functions.iter().collect();
            let body =
                render_public_functions_module(&module, &owner, &public_scope, &references, None);
            (module, finalize_hs_file(body))
        })
        .collect();
    let owner_host_modules: Vec<_> = owner_types
        .iter()
        .map(|(owner, declarations)| {
            let module = names.owner_module("host", package_name, owner);
            let types_module = names.owner_module("host-types", package_name, owner);
            let has_live_types = declarations.iter().any(|declaration| {
                matches!(
                    declaration.origin,
                    crate::backends::boundary_facade::BoundaryHostBindingOrigin::Live
                )
            });
            let methods = owner_methods.get(owner).map_or(&[][..], Vec::as_slice);
            let body = render_owner_host_module(
                &module,
                &types_module,
                &public_scope,
                has_live_types,
                !declarations.is_empty(),
                methods,
            );
            (module, finalize_hs_file(body))
        })
        .collect();
    let mut internal_modules = render_internal_nominal_modules(
        package,
        package_name,
        names,
        &native.type_decls,
        owner_shapes.host_types(),
    );
    internal_modules.push(render_internal_types_module(
        package,
        &prepared,
        &owner_shapes,
        names,
        &interface,
    ));
    let owner_type_modules: Vec<_> = owner_types
        .into_iter()
        .map(|(owner, declarations)| {
            let module = names.owner_module("host-types", package_name, &owner);
            // An owner with methods but no associated families still exports Types.
            let origin = declarations
                .iter()
                .map(|ty| BoundaryFacadeSupportOrigin::from(ty.origin))
                .chain(
                    owner_methods
                        .get(&owner)
                        .into_iter()
                        .flatten()
                        .map(|method| method.origin),
                )
                .reduce(BoundaryFacadeSupportOrigin::join)
                .expect("each host owner has a method or a type");
            let body = super::runtime::render_owner_types_module(
                package,
                &prepared,
                &module,
                &declarations,
                origin,
                &names.standard_names,
            );
            (module, finalize_hs_file(body))
        })
        .collect();

    let cabal_name = cabal_name.map_or_else(
        || super::default_cabal_package_name(package_name),
        str::to_owned,
    );
    let mut exposed = vec![names.ns.clone()];
    exposed.extend(public_modules.iter().map(|(module, _)| module.clone()));
    exposed.extend(member_modules.iter().map(|(module, _)| module.clone()));
    exposed.push(names.fixed_module("interface", "Interface"));
    exposed.extend(owner_host_modules.iter().map(|(module, _)| module.clone()));
    exposed.extend(owner_type_modules.iter().map(|(module, _)| module.clone()));
    exposed.sort();
    let mut hidden = vec![core_name.clone()];
    hidden.extend(internal_modules.iter().map(|(module, _)| module.clone()));
    hidden.sort();
    let cabal = format!(
        "cabal-version: 2.4\nname: {cabal_name}\nversion: 0.0.0\nbuild-type: Simple\nlibrary\n  hs-source-dirs: .\n  exposed-modules: {}\n  other-modules: {}\n  build-depends: base, text\n  default-language: Haskell2010\n",
        exposed.join(", "),
        hidden.join(", ")
    );
    Ok((
        HaskellPackage {
            owner_type_modules,
            owner_host_modules,
            core_module: (core_name, finalize_hs_file(core_hs)),
            root_module: finalize_hs_file(root_module),
            public_modules,
            internal_modules,
            member_modules,
            interface_modules: vec![interface.module],
            cabal_manifest: (format!("{cabal_name}.cabal"), cabal),
        },
        exposed,
    ))
}

fn render_internal_types_module(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::HaskellShapes<'_>,
    names: &HaskellNames,
    interface: &PackageInterface,
) -> (String, String) {
    let module = names.fixed_module("internal-types", "Internal.Types");
    let body = super::runtime_declarations(
        package,
        prepared,
        &names.host_types_ty,
        shapes.host_types(),
        &names.runtime_names,
        &names.standard_names,
    );
    let mut out = String::from("-- Generated by Kio — do not edit by hand.\n");
    if interface.mentions_retired_type {
        out.push_str(RETIRED_REFERENCES);
    }
    for pragma in [
        "BangPatterns",
        "ConstraintKinds",
        "DataKinds",
        "ExplicitNamespaces",
        "FlexibleContexts",
        "FlexibleInstances",
        "KindSignatures",
        "PackageImports",
        "PolyKinds",
        "RankNTypes",
        "ScopedTypeVariables",
        "TypeApplications",
        "TypeFamilies",
        "TypeOperators",
        "UndecidableInstances",
        "UndecidableSuperClasses",
    ] {
        out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
    }
    out.push_str(&format!("module {module} where\n"));
    out.push_str(&interface.type_imports);
    let referenced = referenced_modules(&body);
    for (package, imported, alias) in names.standard_names.imports() {
        if referenced.contains(alias) {
            out.push_str(&format!(
                "import qualified \"{package}\" {imported} as {alias}\n"
            ));
        }
    }
    out.push('\n');
    out.push_str(&body);
    // Keep the instance and its associated equations with the class they
    // implement. Every importer of the class then sees the same instance.
    out.push_str(&interface.instance);
    (module, finalize_hs_file(out))
}

fn render_internal_nominal_modules(
    package: &Package<Routed>,
    package_name: &str,
    names: &HaskellNames,
    declarations: &[super::native::NativeNominal],
    host_types: &super::skin::HaskellHostTypes,
) -> Vec<(String, String)> {
    let associated = host_types
        .declarations_by_owner()
        .into_values()
        .flatten()
        .map(|decl| decl.assoc_name.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let mut owners: std::collections::BTreeMap<&str, Vec<&super::native::NativeNominal>> =
        std::collections::BTreeMap::new();
    for declaration in declarations {
        owners
            .entry(&declaration.owner)
            .or_default()
            .push(declaration);
    }
    owners
        .iter()
        .map(|(owner, declarations)| {
            let module = names.owner_module("nominal", package_name, owner);
            let body = declarations
                .iter()
                .map(|declaration| declaration.head.as_str())
                .collect::<String>();
            let mut out = String::from("-- Generated by Kio — do not edit by hand.\n");
            for pragma in [
                "DataKinds",
                "EmptyDataDecls",
                "ExplicitNamespaces",
                "ExistentialQuantification",
                "ImpredicativeTypes",
                "KindSignatures",
                "PackageImports",
                "PolyKinds",
                "RankNTypes",
                "TypeFamilies",
                "TypeOperators",
            ] {
                out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
            }
            out.push_str(&format!("module {module} where\n"));
            if body
                .lines()
                .filter(|line| !line.trim_start().starts_with("--"))
                .flat_map(|line| line.split(|c| !haskell_name_character(c)))
                .any(|name| associated.contains(name))
            {
                out.push_str(&format!(
                    "import {}\n",
                    names.fixed_module("internal-types", "Internal.Types")
                ));
            }
            let referenced = referenced_modules(&body);
            for dependency in transitive_source_imports(package, owner) {
                if owners.contains_key(dependency.as_str()) {
                    let target = names.owner_module("nominal", package_name, &dependency);
                    if referenced.contains(target.as_str()) {
                        out.push_str(&format!("import qualified {target}\n"));
                    }
                }
            }
            for (package, imported, alias) in names.standard_names.imports() {
                if referenced.contains(alias) {
                    out.push_str(&format!(
                        "import qualified \"{package}\" {imported} as {alias}\n"
                    ));
                }
            }
            out.push_str(&body);
            (module, finalize_hs_file(out))
        })
        .collect()
}

fn transitive_source_imports(
    package: &Package<Routed>,
    owner: &str,
) -> std::collections::BTreeSet<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut pending = vec![owner.to_owned()];
    while let Some(current) = pending.pop() {
        if let Some(entry) = package.module(&current) {
            for import in &entry.module.imports {
                let path = match &import.kind {
                    crate::ast::ImportKind::Selective { from, .. } => from,
                    crate::ast::ImportKind::Qualified { path, .. } => path,
                    crate::ast::ImportKind::Intrinsics | crate::ast::ImportKind::Comptime => {
                        continue;
                    }
                };
                let dependency = path
                    .segments
                    .iter()
                    .map(|segment| segment.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                if dependency != owner && seen.insert(dependency.clone()) {
                    pending.push(dependency);
                }
            }
        }
    }
    seen
}

struct PublicModuleScope<'a> {
    package_name: &'a str,
    names: &'a HaskellNames,
    nominals: &'a [super::native::NativeNominal],
    types: &'a public_types::PublicTypeNames<'a>,
    rows: &'a BTreeMap<String, rows::OwnerRows>,
    view_docs: &'a BTreeMap<String, String>,
}

impl PublicModuleScope<'_> {
    fn callable_doc(&self, out: &mut String, key: &str, authored: &str, indent: &str) {
        out.push_str(authored);
        if let Some(note) = self.view_docs.get(key) {
            if authored.is_empty() {
                crate::backends::doc::haddock(out, note, indent);
            } else {
                out.push_str(&format!("{indent}--\n{indent}-- {note}\n"));
            }
        }
    }
}

fn render_public_functions_module(
    module: &str,
    owner: &str,
    scope: &PublicModuleScope<'_>,
    functions: &[&super::native::NativePublicFunction],
    owner_names: Option<&super::row_names::RowNames>,
) -> String {
    let names = scope.names;
    let mut out = String::from("-- Generated by Kio — do not edit by hand.\n");
    for pragma in [
        "DataKinds",
        "ExplicitForAll",
        "FlexibleContexts",
        "ImpredicativeTypes",
        "KindSignatures",
        "PackageImports",
        "PolyKinds",
        "RankNTypes",
        "TypeFamilies",
        "TypeOperators",
    ] {
        out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
    }
    let row = owner_names.and_then(|_| scope.rows.get(owner));
    if row.is_some() {
        out.push_str("{-# LANGUAGE ExplicitNamespaces, GADTs, PatternSynonyms, ScopedTypeVariables, TypeApplications, ViewPatterns #-}\n");
    }
    let public_name = |source: &str| {
        owner_names.map_or_else(
            || super::layout::value_name(source),
            |names| names.function(owner, source).to_owned(),
        )
    };
    let mut exports = functions
        .iter()
        .map(|function| format!("{module}.{}", public_name(&function.name)))
        .collect::<Vec<_>>();
    let own_nominals: Vec<_> = scope
        .nominals
        .iter()
        .filter(|nominal| owner_names.is_some() && nominal.is_public() && nominal.owner == owner)
        .collect();
    exports.extend(
        own_nominals
            .iter()
            .map(|nominal| format!("OwnerTypes.{}", nominal.name)),
    );
    if let Some(row) = row {
        exports.extend(row.exports.iter().map(|name| {
            if let Some((role, name)) = name.split_once(' ') {
                format!("{role} {module}.{name}")
            } else {
                format!("{module}.{name}")
            }
        }));
    }
    let exports = exports.join(", ");
    out.push_str(&format!("module {module} ({exports}) where\n"));
    if !functions.is_empty() {
        out.push_str(&format!(
            "import qualified {} as Root\nimport qualified {} as Core\n",
            names.fixed_module("interface", "Interface"),
            names.fixed_module("core", "Internal.Core")
        ));
    }
    let mut types = scope.types.in_module(module);
    if let Some(row) = row {
        types.imports.extend(row.imports.iter().cloned());
    }
    let rendered_types: Vec<_> = functions
        .iter()
        .map(|f| types.render(&f.ty, true))
        .collect();
    if types.imports.contains(&names.standard_names.prelude) {
        out.push_str("import \"base\" Prelude\n");
    }
    if !own_nominals.is_empty() {
        let target = names.owner_module("nominal", scope.package_name, owner);
        let heads = own_nominals
            .iter()
            .map(|nominal| nominal.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "import qualified {target} as OwnerTypes ({heads})\n"
        ));
    }
    types.write_imports(&mut out);
    out.push('\n');
    if let Some(row) = row {
        out.push_str(&row.body);
    }
    for (function, ty) in functions.iter().zip(rendered_types) {
        let name = public_name(&function.name);
        out.push('\n');
        scope.callable_doc(&mut out, &function.core_name, &function.doc, "");
        out.push_str(&format!(
            "{name} :: {}\n{name} = Core.{}\n",
            ty, function.core_name
        ));
    }
    out
}

pub(super) fn haskell_name_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '\'' | '.')
}

// A retained signature can name another deprecated declaration. GHC
// reports that reference even if the client uses only the current API.
// Keep the notices on the declarations and limit the exemption to
// generated modules which need those references.
const RETIRED_REFERENCES: &str = "{-# OPTIONS_GHC -Wno-deprecations #-}\n";

struct PackageInterface {
    module: (String, String),
    mentions_retired_type: bool,
    type_imports: String,
    instance: String,
}

fn render_package_interface(
    names: &HaskellNames,
    package_name: &str,
    owner_types: &std::collections::BTreeMap<String, Vec<&super::skin::HaskellHostType>>,
) -> PackageInterface {
    use crate::backends::boundary_facade::BoundaryHostBindingOrigin;
    let interface = names.fixed_module("interface", "Interface");
    let mut imports = String::new();
    let mut constraints = Vec::new();
    let mut equations = String::new();
    let mut type_imports = String::new();
    let mut mentions_retired_type = false;
    for (index, (owner, declarations)) in owner_types.iter().enumerate() {
        if declarations.is_empty() {
            continue;
        }
        let target = names.owner_module("host-types", package_name, owner);
        let import = format!("import qualified {target} as T{index}\n");
        type_imports.push_str(&import);
        // Old hosts can still supply equations used by retained inputs.
        // Only live declarations make a class instance mandatory.
        if declarations
            .iter()
            .any(|d| matches!(d.origin, BoundaryHostBindingOrigin::Live))
        {
            imports.push_str(&import);
            constraints.push(format!("T{index}.Types h"));
        }
        for declaration in declarations {
            mentions_retired_type |= matches!(
                declaration.origin,
                BoundaryHostBindingOrigin::Retained { .. }
            );
            let name = super::layout::type_name(&declaration.source_name, &["Types", "Host"]);
            equations.push_str(&format!(
                "  type {} h = T{index}.{name} h\n",
                declaration.assoc_name
            ));
        }
    }
    let kind = &names.standard_names.data_kind;
    let (kind_import, public_constraint, instance_constraint) = if constraints.is_empty() {
        (
            format!("import qualified \"base\" Data.Kind as {kind} (Constraint)\n"),
            format!("(() :: {kind}.Constraint)"),
            String::new(),
        )
    } else {
        let constraint = super::runtime::balanced_constraint_tree(&constraints, 2);
        (
            String::new(),
            constraint.clone(),
            format!("{constraint} => "),
        )
    };
    if equations.is_empty() {
        equations.push_str("  -- No live host type equations.\n");
    }
    let pragmas = "{-# LANGUAGE ConstraintKinds #-}\n{-# LANGUAGE FlexibleContexts #-}\n{-# LANGUAGE FlexibleInstances #-}\n{-# LANGUAGE KindSignatures #-}\n{-# LANGUAGE TypeFamilies #-}\n{-# LANGUAGE UndecidableInstances #-}\n";
    let interface_body = format!(
        "-- Generated by Kio — do not edit by hand.\n{pragmas}{{-# LANGUAGE PackageImports #-}}\nmodule {interface} (Package, HostTypes, Product, Sum) where\n{kind_import}import qualified {} as Core\n{imports}\ntype Package h m = Core.{} h m\ntype HostTypes h = {public_constraint}\ntype Product xs = Core.{} xs\ntype Sum xs = Core.{} xs\n",
        names.fixed_module("core", "Internal.Core"),
        names.handle,
        names.product_family,
        names.sum_family
    );
    PackageInterface {
        module: (interface, interface_body),
        type_imports,
        mentions_retired_type,
        instance: format!(
            "\ninstance {instance_constraint}{} h where\n{equations}",
            names.host_types_ty
        ),
    }
}

fn render_owner_root(
    names: &HaskellNames,
    package_name: &str,
    owner_types: &std::collections::BTreeMap<String, Vec<&super::skin::HaskellHostType>>,
    owner_methods: &std::collections::BTreeMap<String, Vec<&super::native::NativeHostMethod>>,
    functions: &[super::native::NativePublicFunction],
) -> String {
    use crate::backends::boundary_facade::BoundaryHostBindingOrigin;
    let mut out = String::from("-- Generated by Kio — do not edit by hand.\n");
    for pragma in [
        "ConstraintKinds",
        "FlexibleContexts",
        "FlexibleInstances",
        "KindSignatures",
        "MultiParamTypeClasses",
        "TypeFamilies",
        "UndecidableInstances",
    ] {
        out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
    }
    out.push_str(&format!(
        "module {} (Package, HostTypes, create) where\n",
        names.ns
    ));
    out.push_str(&format!(
        "import qualified {} as Core\n",
        names.fixed_module("core", "Internal.Core")
    ));
    out.push_str(&format!(
        "import {} (Package, HostTypes)\n",
        names.fixed_module("interface", "Interface")
    ));
    let mut type_constraints = Vec::new();
    let mut host_constraints = Vec::new();
    let mut fields = Vec::new();
    let mut requirements = Vec::new();
    for (index, (owner, declarations)) in owner_types.iter().enumerate() {
        let capability = names.owner_module("host", package_name, owner);
        let live: Vec<_> = declarations
            .iter()
            .filter(|declaration| matches!(declaration.origin, BoundaryHostBindingOrigin::Live))
            .collect();
        if !live.is_empty() {
            out.push_str(&format!(
                "import qualified {} as T{index}\n",
                names.owner_module("host-types", package_name, owner)
            ));
            type_constraints.push(format!("T{index}.Types h"));
            requirements.push(format!(
                "Choose the associated types in an instance of @{capability}.Types h@."
            ));
        }
        if let Some(methods) = owner_methods.get(owner).filter(|methods| {
            methods
                .iter()
                .any(|method| method.origin == BoundaryFacadeSupportOrigin::Live)
        }) {
            out.push_str(&format!(
                "import qualified {} as H{index}\n",
                names.owner_module("host", package_name, owner)
            ));
            host_constraints.push(format!("H{index}.Host h m"));
            requirements.push(format!(
                "Implement the operations in an instance of @{capability}.Host h m@."
            ));
            for method in methods
                .iter()
                .filter(|method| method.origin == BoundaryFacadeSupportOrigin::Live)
            {
                let field = host_field_name(owner, &method.name);
                let name = super::layout::value_name(&method.name);
                fields.push(format!("Core.{field} = H{index}.{name} h"));
            }
        }
    }
    let mut create_constraints = vec!["Monad m".to_owned()];
    create_constraints.extend(type_constraints);
    create_constraints.extend(host_constraints);

    let mut docs = String::from("Create a package with your application's context value.");
    if requirements.is_empty() {
        docs.push_str(" No host instances are required. You can use @create ()@.");
    } else {
        for requirement in requirements {
            docs.push_str(&format!("\n\n* {requirement}"));
        }
    }
    let modules = functions
        .iter()
        .map(|function| {
            format!(
                "@{}@",
                names.owner_module("export", package_name, &function.owner)
            )
        })
        .collect::<std::collections::BTreeSet<_>>();
    if !modules.is_empty() {
        docs.push_str("\n\nPass the package as the first argument to functions in ");
        docs.push_str(&modules.into_iter().collect::<Vec<_>>().join(", "));
        docs.push('.');
    }
    out.push('\n');
    crate::backends::doc::haddock(&mut out, &docs, "");
    out.push_str(&format!(
        "create :: ({}) => h -> Package h m\n",
        super::runtime::balanced_constraint_tree(&create_constraints, 2)
    ));
    out.push_str(&format!(
        "create {} = Core.{} Core.{} {{ {} }}\n",
        if fields.is_empty() { "_" } else { "h" },
        names.factory,
        names.host_ty,
        fields.join(", ")
    ));
    out
}

fn render_owner_host_module(
    module: &str,
    types_module: &str,
    scope: &PublicModuleScope<'_>,
    has_live_types: bool,
    has_types: bool,
    methods: &[&super::native::NativeHostMethod],
) -> String {
    let mut out = String::from("-- Generated by Kio — do not edit by hand.\n");
    for pragma in [
        "ExplicitForAll",
        "FlexibleContexts",
        "ImpredicativeTypes",
        "KindSignatures",
        "MultiParamTypeClasses",
        "PackageImports",
        "PolyKinds",
        "RankNTypes",
        "TypeFamilies",
        "TypeOperators",
    ] {
        out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
    }
    let mut types = scope.types.in_module(module);
    let rendered_types: Vec<_> = methods
        .iter()
        .map(|m| types.render(&m.class_ty, false))
        .collect();
    if types.mentions_retired_type {
        out.push_str(RETIRED_REFERENCES);
    }
    let type_exports = if has_types {
        "OwnerTypes.Types(..)"
    } else {
        "OwnerTypes.Types"
    };
    let host = if methods.is_empty() { "" } else { ", Host(..)" };
    out.push_str(&format!("module {module} ({type_exports}{host}) where\n"));
    out.push_str(&format!("import qualified {types_module} as OwnerTypes\n"));
    if !methods.is_empty() {
        if methods
            .iter()
            .any(|method| method.origin != BoundaryFacadeSupportOrigin::Live)
        {
            // An explicit qualified import disables the implicit Prelude.
            out.push_str("import qualified \"base\" Prelude as P\n");
            if rendered_types
                .iter()
                .any(|ty| rows::uses_binder(ty, "Either"))
            {
                out.push_str("import \"base\" Prelude (Either)\n");
            }
        }
        types.write_imports(&mut out);
        let superclass = if has_live_types {
            "OwnerTypes.Types h => "
        } else {
            ""
        };
        out.push_str(&format!("\nclass {superclass}Host h m where\n"));
        for (method, ty) in methods.iter().zip(rendered_types) {
            let name = super::layout::value_name(&method.name);
            let key = host_field_name(&method.owner, &method.name);
            scope.callable_doc(&mut out, &key, &method.doc, "  ");
            out.push_str(&format!("  {name} :: {ty}\n"));
            if method.origin != BoundaryFacadeSupportOrigin::Live {
                out.push_str(&format!("  {name} = P.error \"removed host method\"\n"));
            }
        }
        let live: Vec<_> = methods
            .iter()
            .filter(|method| method.origin == BoundaryFacadeSupportOrigin::Live)
            .map(|method| super::layout::value_name(&method.name))
            .collect();
        if live.is_empty() {
            out.push_str("{-# DEPRECATED Host \"host class retained for removed methods\" #-}\n");
        } else {
            out.push_str(&format!("  {{-# MINIMAL {} #-}}\n", live.join(", ")));
        }
        for method in methods {
            let Some(version) = method.origin.removed_at_version() else {
                continue;
            };
            let name = super::layout::value_name(&method.name);
            out.push_str(&format!(
                "{{-# DEPRECATED {name} \"host method removed at signature v{version}\" #-}}\n"
            ));
        }
    }
    out
}

/// Normalize an emitted Haskell file: strip trailing blank lines, end with
/// exactly one newline.
fn finalize_hs_file(mut s: String) -> String {
    while s.ends_with('\n') {
        s.pop();
    }
    s.push('\n');
    s
}

/// Render the private core and return the native declarations used by owner modules.
fn render_core(
    package: &Package<Routed>,
    shapes: &super::skin::HaskellShapes<'_>,
    facade: &HaskellFacadeCatalog,
    names: &HaskellNames,
    prepared_native: &super::native::PreparedNative<'_>,
    module_name: &str,
    ffi: &FfiAliases,
) -> Result<(String, super::native::NativeRender), EmitError> {
    // Public facade modules import wrappers from this Cabal-hidden module.
    let mut export_list: Vec<String> = vec![
        format!("{}(..)", names.host_ty),
        format!("{}(..)", names.handle),
        names.factory.clone(),
        names.product_family.clone(),
        names.sum_family.clone(),
    ];
    let mut wrapper_names = Vec::new();
    for site in facade.sites().filter(|site| site.entry().is_live()) {
        let module = site.id().module_segments().join("/");
        match site.id().owner() {
            BoundaryFacadeSiteOwner::HostFunction { .. } => {}
            BoundaryFacadeSiteOwner::ExportedFunction { name } => {
                wrapper_names.push(export_wrapper_name(&module, name));
            }
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
            | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                wrapper_names.push(export_newtype_wrapper_name(&module, newtype, member));
            }
        }
    }
    wrapper_names.sort();
    export_list.extend(wrapper_names);

    // Core boundary synonyms give owner modules exact names for their shared types.
    for name in &ffi.exported_names {
        export_list.push(name.clone());
    }

    let mut shared_decls = shapes.render_shape_decls();
    shared_decls.push_str(&ffi.decls);
    shared_decls.push_str(&render_package_handle(names));
    shared_decls.push('\n');
    shared_decls.push_str(&render_create_package(names));
    shared_decls.push('\n');
    let mut decls = String::new();

    let native = prepared_native.render()?;
    decls.push_str(&native.host_record);
    decls.push('\n');
    decls.push_str(&shared_decls);
    for nominal in &native.type_decls {
        decls.push_str(&nominal.helpers);
    }
    decls.push_str(&native.module_fns);
    decls.push_str(&native.export_wrappers);
    decls.push('\n');

    let mut out = String::new();
    out.push_str("-- Generated by Kio — do not edit by hand.\n");
    out.push_str("{-# LANGUAGE RankNTypes #-}\n");
    out.push_str("{-# LANGUAGE BangPatterns #-}\n");
    out.push_str("{-# LANGUAGE ScopedTypeVariables #-}\n");
    out.push_str("{-# LANGUAGE FlexibleContexts #-}\n");
    out.push_str("{-# LANGUAGE FlexibleInstances #-}\n");
    out.push_str("{-# LANGUAGE UndecidableInstances #-}\n");
    out.push_str("{-# LANGUAGE UndecidableSuperClasses #-}\n");
    out.push_str("{-# LANGUAGE ConstraintKinds #-}\n");
    out.push_str("{-# LANGUAGE ExplicitNamespaces #-}\n");
    out.push_str("{-# LANGUAGE PackageImports #-}\n");
    out.push_str("{-# LANGUAGE KindSignatures #-}\n");
    out.push_str("{-# LANGUAGE PolyKinds #-}\n");
    out.push_str("{-# LANGUAGE TypeFamilies #-}\n");
    out.push_str("{-# LANGUAGE DataKinds #-}\n");
    out.push_str("{-# LANGUAGE TypeOperators #-}\n");
    if ffi.mentions_retired_type {
        out.push_str(RETIRED_REFERENCES);
    }
    for pragma in &native.extra_pragmas {
        out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
    }
    out.push_str(&format!("module {module_name}\n"));
    out.push_str("  ( ");
    out.push_str(&export_list.join("\n  , "));
    out.push_str("\n  ) where\n");
    // A qualified Prelude import for a structural sum disables the implicit one.
    out.push_str("import \"base\" Prelude\n");
    out.push_str(&format!(
        "import {}\n",
        names.fixed_module("internal-types", "Internal.Types")
    ));
    let package_name = &package
        .package_file()
        .expect("package boundary was checked")
        .package_name;
    let mut owners = std::collections::BTreeSet::new();
    let referenced = referenced_modules(&decls);
    for nominal in &native.type_decls {
        if owners.insert(&nominal.owner) {
            let target = names.owner_module("nominal", package_name, &nominal.owner);
            if referenced.contains(target.as_str()) {
                out.push_str(&format!("import qualified {target}\n"));
            }
        }
    }
    let imports = names
        .standard_names
        .imports()
        .into_iter()
        .filter(|(_, _, alias)| referenced.contains(alias))
        .collect::<Vec<_>>();
    if !imports.is_empty() {
        out.push('\n');
        for (package, module, alias) in imports {
            out.push_str(&format!(
                "import qualified \"{package}\" {module} as {alias}\n"
            ));
        }
    }
    out.push('\n');
    out.push_str(&decls);

    Ok((out, native))
}

pub(super) fn referenced_modules(declarations: &str) -> std::collections::BTreeSet<&str> {
    let mut modules = std::collections::BTreeSet::new();
    for line in declarations.lines() {
        let line = line.trim_start();
        if !line.contains('.')
            || line.starts_with("--")
            || line.starts_with("{ -- |")
            || line.starts_with(", -- |")
        {
            continue;
        }
        // A qualified identifier refers only to the full owner before
        // its final dot. Generated strings occupy one line.
        for code in crate::backends::emitted_text::outside_strings(line) {
            for name in code.split(|c| !haskell_name_character(c)) {
                let name = name.trim_start_matches('\'');
                if let Some((owner, _)) = name.rsplit_once('.') {
                    modules.insert(owner);
                }
            }
        }
    }
    modules
}

pub(super) fn render_documented_declarations(
    mut pieces: Vec<(String, Option<&crate::ast::DocComment>)>,
) -> String {
    pieces.sort_by(|(left, _), (right, _)| left.cmp(right));
    let mut out = String::new();
    for (body, doc) in pieces {
        out.push('\n');
        push_doc(&mut out, doc, "");
        out.push_str(&body);
    }
    out
}

pub(super) fn push_doc(out: &mut String, doc: Option<&crate::ast::DocComment>, indent: &str) {
    if let Some(doc) = doc {
        let body = crate::backends::doc::render(doc, crate::backends::doc::Dialect::Haddock);
        crate::backends::doc::haddock(out, &body, indent);
    }
}

pub(super) fn documented_field(doc: Option<&crate::ast::DocComment>, signature: &str) -> String {
    let mut out = String::new();
    push_doc(&mut out, doc, "");
    out.push_str(signature);
    out.replace('\n', "\n    ")
}

#[cfg(all(test, feature = "surface"))]
mod facade_tests {
    use std::path::{Path, PathBuf};

    use crate::ast::{Expr, HostFnParam, Item, Kind, Routed, SignatureParam, Type};
    use crate::backends::haskell::naming::{
        BoundaryId, BoundaryRoot, BoundaryStep, HaskellName, ItemId, ModuleItemId,
    };
    use crate::pass::full::FullPipeline;
    use crate::pass::resolve::{Package, PackageFileEntry};
    use crate::pipeline::Pipeline;

    use super::{HaskellNames, rank_n_pattern_shape};

    fn module_fn(module: &str, item: &str) -> String {
        HaskellName::ModuleFn(ModuleItemId::new(module, item)).render()
    }

    fn host_field(module: &str, item: &str) -> String {
        HaskellName::HostField(ModuleItemId::new(module, item)).render()
    }

    fn export_wrapper(module: &str, item: &str) -> String {
        HaskellName::ExportWrapper(ItemId::item(module, item)).render()
    }

    fn newtype_export_wrapper(module: &str, newtype: &str, member: &str) -> String {
        HaskellName::ExportWrapper(ItemId::newtype_member(module, newtype, member)).render()
    }

    fn export_boundary(module: &str, item: &str, root: BoundaryRoot) -> BoundaryId {
        BoundaryId::exp(ItemId::item(module, item), root)
    }

    fn member_export_boundary(
        module: &str,
        newtype: &str,
        member: &str,
        root: BoundaryRoot,
    ) -> BoundaryId {
        BoundaryId::exp(ItemId::newtype_member(module, newtype, member), root)
    }

    fn boundary_alias(boundary: &BoundaryId) -> String {
        HaskellName::BoundaryAlias(boundary.clone()).render()
    }

    fn standard_hs(template: &str) -> String {
        let names = crate::backends::haskell::naming::StandardNames::new("FallbackProbe");
        template
            .replace("%KIND%", &names.data_kind)
            .replace("%VOID%", &names.data_void)
    }

    fn visible_parenthesized_type_application<'a>(line: &'a str, marker: &str) -> &'a str {
        let rest = line
            .split_once(marker)
            .unwrap_or_else(|| panic!("missing `{marker}` in `{line}`"))
            .1;
        assert!(
            rest.starts_with('('),
            "unparenthesized type application: {line}"
        );
        let mut depth = 0usize;
        for (index, ch) in rest.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth = depth
                        .checked_sub(1)
                        .unwrap_or_else(|| panic!("unbalanced type application: {line}"));
                    if depth == 0 {
                        return &rest[..=index];
                    }
                }
                _ => {}
            }
        }
        panic!("unterminated type application: {line}")
    }

    fn routed_package(source: &str) -> Package<Routed> {
        routed_package_files(&[("api.kio", source)])
    }

    fn routed_package_files(sources: &[(&str, &str)]) -> Package<Routed> {
        routed_package_files_with_bridge(sources, "**;")
    }

    fn routed_package_files_with_bridge(
        sources: &[(&str, &str)],
        bridge_items: &str,
    ) -> Package<Routed> {
        crate::pass::route::route_package(&recovered_package_files_with_bridge(
            sources,
            bridge_items,
        ))
    }

    fn recovered_package_files_with_bridge(
        sources: &[(&str, &str)],
        bridge_items: &str,
    ) -> Package<crate::ast::Enriched> {
        let source = format!("pkg fallback_probe; bridge {{ {bridge_items} }}");
        let package_file = crate::pass::parser::parse_package_file(&source, None)
            .expect("parse fallback-probe package file");
        let parsed = sources
            .iter()
            .map(|(path, source)| {
                (
                    PathBuf::from(path),
                    crate::pass::parser::parse(source)
                        .unwrap_or_else(|error| panic!("parse `{path}`: {error:?}")),
                )
            })
            .collect();
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("fallback_probe.pkg.kio"),
            package_name: "fallback_probe".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check in-body resolution");
        let prime = FullPipeline::typecheck(&package).expect("typecheck package");
        crate::pass::structural_recovery::recover_package(&prime)
    }

    fn module<'a>(modules: &'a [(String, String)], name: &str) -> &'a str {
        &modules
            .iter()
            .find(|(module, _)| module == name)
            .unwrap_or_else(|| panic!("missing emitted module {name}"))
            .1
    }

    fn header(source: &str) -> &str {
        source
            .lines()
            .find(|line| line.starts_with("module "))
            .expect("module header")
    }

    fn signature<'a>(source: &'a str, name: &str) -> &'a str {
        let prefix = format!("{name} ::");
        source
            .lines()
            .find(|line| line.trim_start().starts_with(&prefix))
            .unwrap_or_else(|| panic!("missing {name} signature:\n{source}"))
    }

    fn render(source: &str) -> Result<String, super::EmitError> {
        render_files(&[("api.kio", source)])
    }

    fn render_files(sources: &[(&str, &str)]) -> Result<String, super::EmitError> {
        let package = routed_package_files_with_bridge(sources, "**;");
        render_package(&package)
    }

    fn render_package(package: &Package<Routed>) -> Result<String, super::EmitError> {
        super::lower_package(package, "FallbackProbe").map(|emitted| emitted.core_module.1)
    }

    #[test]
    fn boolean_pure_inline_operands_use_native_operators() {
        let emitted = render(
            "mod api; import __intrinsics__; host type Bool role(bool); pub fn conjunction(left: Bool, right: Bool) -> Bool { __and__[Bool](left, .() { right }) } pub fn disjunction(left: Bool, right: Bool) -> Bool { __or__[Bool](left, .() { right }) }",
        ).expect("emit pure native Boolean operations");
        for (name, operator) in [("conjunction", " && "), ("disjunction", " || ")] {
            let declaration = format!("{} _pkg", module_fn("api", name));
            let body = emitted
                .lines()
                .find(|line| line.starts_with(&declaration) && line.contains(" = "))
                .expect("the Boolean subject has an emitted body");
            assert!(body.contains(operator), "{body}");
        }
    }

    #[test]
    fn standard_import_alias_survives_a_data_text_facade_and_preserves_literals() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host type String role(str); pub fn collision_text() -> String { \"Data.Text.Text\" }",
            )],
            "api;",
        );
        let emitted = super::lower_package(&package, "Data.Text").expect("emit text package");
        let standard_names = crate::backends::haskell::naming::StandardNames::new("Data.Text");
        let runtime = module(&emitted.internal_modules, "Data.Text.Internal.Types");
        let core = &emitted.core_module.1;

        assert!(
            header(&emitted.root_module).starts_with("module Data.Text ("),
            "{}",
            emitted.root_module
        );
        assert!(
            runtime.contains(&format!(
                "import qualified \"text\" Data.Text as {}",
                standard_names.data_text
            )),
            "{runtime}"
        );
        assert!(
            runtime.contains(&format!("{}.Text", standard_names.data_text)),
            "{runtime}"
        );
        assert!(!runtime.contains("Data.Text.Text"), "{runtime}");
        assert!(
            core.contains(&format!(
                "{}.fromString \"Data.Text.Text\"",
                standard_names.data_string
            )),
            "{core}"
        );
        assert!(
            !core
                .replace("\"Data.Text.Text\"", "")
                .contains("Data.Text.Text"),
            "{core}"
        );
    }

    #[test]
    fn native_docs_cover_declaration_renderers() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api;
/// HOSTTYPEDOC
host type Value;
/// HOSTFNDOC
host fn effect() -> .;
/// OPAQUEDOC
pub type { Token: . { pub mk; get; }; };
/// EXPORTDOC
pub fn call() -> . { effect() }
/// PRIVATEDOC
fn hidden() -> . { () }",
            )],
            "api;",
        );
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit documented package");
        for (source, marker) in [
            (
                module(
                    &emitted.owner_type_modules,
                    "FallbackProbe.Host.Types.Modules.Api",
                ),
                "HOSTTYPEDOC",
            ),
            (
                module(
                    &emitted.owner_host_modules,
                    "FallbackProbe.Host.Modules.Api",
                ),
                "HOSTFNDOC",
            ),
            (
                module(
                    &emitted.internal_modules,
                    "FallbackProbe.Internal.Nominal.Modules.Api",
                ),
                "OPAQUEDOC",
            ),
            (
                module(&emitted.public_modules, "FallbackProbe.Modules.Api"),
                "EXPORTDOC",
            ),
        ] {
            assert!(source.contains(&format!("-- | {marker}")), "{source}");
            assert!(!source.contains("PRIVATEDOC"), "{source}");
        }
        assert!(!emitted.core_module.1.contains("PRIVATEDOC"));
        let uses_alias = |text: &str| super::referenced_modules(text).contains("Alias");
        assert!(!uses_alias("-- | Alias.value\nf = ()"));
        assert!(!uses_alias(
            "  { -- | Alias.value\n    field :: ()\n  , -- | Alias.other\n    other :: ()\n  }"
        ));
        assert!(uses_alias("-- | prose\nf = Alias.value"));
        assert!(!uses_alias(r#"f = "\"Alias.value\"""#));
        assert!(uses_alias(r#"f = ("\\", Alias.value)"#));
        assert!(uses_alias("f = 'Alias.Text"));
        assert!(!uses_alias("f = Other.Alias.Text"));
    }

    #[test]
    fn nominal_imports_distinguish_a_child_module_from_its_parent() {
        let package = routed_package_files(&[
            (
                "store.kio",
                "mod store; pub type { Tag[A]: A { pub mk; pub get; }; };",
            ),
            (
                "store/child.kio",
                "mod store/child; pub type { Token[A]: A { pub mk; pub get; }; };",
            ),
            (
                "api.kio",
                "mod api; import store as s; import store/child as c; pub type { Holder[A]: c.Token[A] { pub mk; pub get; }; }; pub fn touch[A](value: s.Tag[A]) -> s.Tag[A] { value }",
            ),
        ]);
        let emitted = super::lower_package(&package, "Demo").expect("emit nested owners");
        let api = module(
            &emitted.internal_modules,
            "Demo.Internal.Nominal.Modules.Api",
        );
        let parent = "import qualified Demo.Internal.Nominal.Modules.Store";
        let child = format!("{parent}.Child");
        assert!(api.lines().any(|line| line == child), "{api}");
        assert!(!api.lines().any(|line| line == parent), "{api}");
    }

    #[test]
    fn host_type_modules_keep_same_leaf_types_in_their_source_owners() {
        let package = routed_package_files_with_bridge(
            &[
                ("left.kio", "mod left; host type Text;"),
                ("right.kio", "mod right; host type Text;"),
                ("empty.kio", "mod empty; host fn tick() -> .;"),
            ],
            "left; right; empty;",
        );
        let emitted = super::lower_package(&package, "Example").expect("emit owner types");
        for owner in ["Left", "Right"] {
            let module = format!("Example.Host.Types.Modules.{owner}");
            let (_, body) = emitted
                .owner_type_modules
                .iter()
                .find(|(name, _)| name == &module)
                .expect("the owner has its own host type module");
            assert!(body.contains("class "));
            assert!(body.contains("type Text (h ::"), "{body}");
            assert!(
                body.contains(&format!(
                    "missing Haskell host type binding for `{}/Text`",
                    owner.to_ascii_lowercase()
                )),
                "{body}"
            );
        }
        assert!(
            emitted
                .owner_type_modules
                .iter()
                .any(|(name, _)| name == "Example.Host.Types.Modules.Empty")
        );
    }

    #[test]
    fn owner_host_checks_leave_family_names_to_the_provider() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host type Required_types; host type Required_types_; host type Supplied; host type Text; host type Missing_text;",
            )],
            "api;",
        );
        let emitted = super::lower_package(&package, "Example").expect("emit host types");
        let types = module(
            &emitted.owner_type_modules,
            "Example.Host.Types.Modules.Api",
        );
        for name in [
            "RequiredTypes",
            "RequiredTypes'",
            "Supplied",
            "Text",
            "MissingText",
        ] {
            assert!(types.contains(&format!("type {name} (h ::")), "{types}");
        }
        assert!(
            types.contains("class RequiredTypes'' h => Types "),
            "{types}"
        );
        assert!(types.contains("class Supplied' (actual :: k)"), "{types}");
        assert!(types.contains("type Text h = MissingText' h"), "{types}");
        assert!(
            types.contains("type MissingText h = MissingMissingText h"),
            "{types}"
        );
        assert!(types.contains("missing Haskell host type binding for `api/Text`"));
    }

    #[test]
    fn owner_host_type_named_string_does_not_capture_prelude() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host type String role(str); fn dummy() -> . { () }",
            )],
            "api;",
        );
        let emitted = super::lower_package(&package, "Example").expect("emit host type");
        let (_, types) = emitted
            .owner_type_modules
            .iter()
            .find(|(name, _)| name == "Example.Host.Types.Modules.Api")
            .expect("owner types");
        assert!(types.contains("LANGUAGE NoImplicitPrelude"), "{types}");
        assert!(types.contains("type String (h ::"), "{types}");
    }

    #[test]
    fn only_modules_naming_a_retired_type_suppress_deprecations() {
        let package = routed_package_files_with_bridge(
            &[
                ("api.kio", "mod api; pub fn test() { () }"),
                ("types.kio", "mod types; pub fn keep() { () }"),
            ],
            "api; types;",
        );
        let signature = crate::pass::parser::parse_signature_file(
            r#"sig fallback_probe v(3);
v(1) {
  breaking { add {
    mod types { host type Legacy; host fn direct(value: Legacy); };
    mod api { import types { type Legacy }; host fn old(f: . -> (Legacy & Legacy)); };
  }; };
  nonbreaking { add { mod types { pub fn keep(); }; mod api { pub fn test(); }; }; };
}
v(2) {
  nonbreaking { remove { api.old; types.direct; types.Legacy; }; };
}"#,
            None,
        )
        .unwrap();
        let replayed = crate::sig::replay(&signature).unwrap();
        let emitted =
            super::lower_package_with_signature(&package, "Example", Some(&(2, replayed))).unwrap();
        let indirect = module(&emitted.owner_host_modules, "Example.Host.Modules.Api");
        assert!(
            indirect.contains("old ::") && indirect.contains("CallbackResult"),
            "{indirect}"
        );
        let direct = module(&emitted.owner_host_modules, "Example.Host.Modules.Types");
        assert!(direct.contains("OwnerTypes.Legacy"), "{direct}");
        assert!(direct.contains(super::RETIRED_REFERENCES), "{direct}");
        assert!(emitted.core_module.1.contains(super::RETIRED_REFERENCES));
        assert!(
            module(&emitted.internal_modules, "Example.Internal.Types")
                .contains(super::RETIRED_REFERENCES)
        );
        assert!(!indirect.contains(super::RETIRED_REFERENCES), "{indirect}");
        for (name, source) in emitted
            .owner_type_modules
            .iter()
            .chain(&emitted.interface_modules)
            .chain(&emitted.public_modules)
        {
            assert!(!source.contains(super::RETIRED_REFERENCES), "{name}");
        }
    }

    #[test]
    fn retained_host_method_keeps_source_grouping_as_a_default() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host type Str role(str); fn dummy() -> . { () }",
            )],
            "api;",
        );
        let signature = crate::pass::parser::parse_signature_file(
            r#"sig fallback_probe v(3);
v(1) { breaking { add { mod api { host type Str role(str); host fn old(pair: Str & Str) -> .; } } } }
v(2) { nonbreaking { remove { api.old; } } }
"#,
            None,
        ).expect("parse retained host signature");
        let replayed = crate::sig::replay(&signature).expect("replay retained host signature");
        let emitted =
            super::lower_package_with_signature(&package, "Example", Some(&(2, replayed)))
                .expect("emit retained host method");
        let (_, host) = emitted
            .owner_host_modules
            .iter()
            .find(|(name, _)| name == "Example.Host.Modules.Api")
            .expect("owner host module");
        assert!(
            host.contains("old :: h -> (OwnerTypes.Str h, OwnerTypes.Str h) -> m ()"),
            "{host}"
        );
        assert!(host.contains("old = P.error"), "{host}");
        assert!(host.contains("DEPRECATED old"), "{host}");
        assert!(
            !emitted.root_module.contains("H0.Host h m"),
            "{}",
            emitted.root_module
        );
    }

    #[test]
    fn public_sum_alias_qualifies_either_only_in_the_owner_that_shadows_it() {
        let package = routed_package_files_with_bridge(
            &[
                (
                    "plain.kio",
                    "mod plain; pub type { L: .; R: . } pub type Selection = L | R;",
                ),
                (
                    "shadow.kio",
                    "mod shadow; pub type { L: .; R: . } pub type Either = L & R; pub type Selection = L | R;",
                ),
            ],
            "plain; shadow;",
        );
        let emitted = super::lower_package(&package, "Example").expect("emit public sum aliases");
        for (owner, either) in [
            ("Plain", "Either"),
            ("Shadow", "Example.KioStandardPrelude.Either"),
        ] {
            let owner = module(&emitted.public_modules, &format!("Example.Modules.{owner}"));
            let alias = owner
                .lines()
                .find(|line| line.starts_with("type Selection "))
                .expect("Selection synonym");
            assert!(alias.contains(&format!(" = {either} ")), "{alias}");
        }
    }

    #[test]
    fn public_facade_qualifies_exports_that_shadow_prelude_names() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; pub type { Bool[A]: A { pub mk; pub get; }; }; pub fn id[A](x: A) -> A { x }",
            )],
            "api;",
        );
        let emitted = super::lower_package(&package, "Example").expect("emit public facade");
        let (_, facade) = emitted
            .public_modules
            .iter()
            .find(|(name, _)| name == "Example.Modules.Api")
            .expect("source owner facade");
        assert!(facade.contains("Example.Modules.Api.id"), "{facade}");
        assert!(facade.contains("OwnerTypes.Bool"), "{facade}");
    }

    #[test]
    fn retained_host_method_keeps_its_frozen_nominal_head() {
        let package = routed_package_files_with_bridge(
            &[("api.kio", "mod api; pub fn main() -> . { () }")],
            "api;",
        );
        let signature = crate::pass::parser::parse_signature_file(
            r#"sig fallback_probe v(3);

v(1) {
  breaking {
    add {
      mod api {
        host fn old(value: Token[.]);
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
      api.old;
    };
  };
}
"#,
            None,
        )
        .expect("parse retained nominal signature");
        let replayed = crate::sig::replay(&signature).expect("replay retained nominal signature");
        let emitted =
            super::lower_package_with_signature(&package, "Example", Some(&(2, replayed)))
                .expect("emit frozen nominal");
        let (_, host) = emitted
            .owner_host_modules
            .iter()
            .find(|(name, _)| name == "Example.Host.Modules.Api")
            .expect("retained owner class");
        assert!(host.contains("Example.Modules.Api.Token"), "{host}");
        assert!(!host.contains("__Opaque"), "{host}");
        let (_, owner) = emitted
            .public_modules
            .iter()
            .find(|(name, _)| name == "Example.Modules.Api")
            .expect("retained owner facade");
        assert!(owner.contains("OwnerTypes.Token"), "{owner}");
        assert!(
            !emitted
                .member_modules
                .iter()
                .any(|(name, _)| name.ends_with(".Token"))
        );
    }

    #[test]
    fn native_docs_do_not_choose_declaration_order() {
        let source =
            "mod api;\n/// ZZZ\npub fn alpha() -> . { () }\n/// AAA\npub fn zeta() -> . { () }";
        let package = routed_package_files_with_bridge(&[("api.kio", source)], "api;");
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit documented package");
        let native = module(&emitted.public_modules, "FallbackProbe.Modules.Api");
        assert!(native.find("-- | ZZZ").unwrap() < native.find("-- | AAA").unwrap());
        let plain = super::render_documented_declarations(vec![
            ("zeta :: ()\n".to_owned(), None),
            ("alpha :: ()\n".to_owned(), None),
        ]);
        assert_eq!(plain, "\nalpha :: ()\n\nzeta :: ()\n");
    }

    #[test]
    fn public_callable_facades_retain_monad_specialization_unfoldings() {
        let native = render(
            "mod api; host fn tick() -> .; pub fn direct() -> . { () } pub fn effectful() -> . { tick() } pub type { Box[A]: A { pub mk; pub get; }; };",
        )
        .expect("native facade unfoldings");
        for wrapper in [
            super::export_wrapper_name("api", "direct"),
            super::export_wrapper_name("api", "effectful"),
            super::export_newtype_wrapper_name("api", "Box", "mk"),
            super::export_newtype_wrapper_name("api", "Box", "get"),
        ] {
            assert!(native.contains(&format!("{{-# INLINABLE {wrapper} #-}}\n{wrapper} ::")));
        }
        assert_eq!(native.matches("{-# INLINABLE ").count(), 4);
        assert!(!native.contains("{-# INLINE "));
    }

    #[test]
    fn live_host_type_provenance_suppresses_a_retained_deprecation_pragma() {
        let package = routed_package_files_with_bridge(
            &[("api.kio", "mod api; host type Restored;")],
            "api;",
        );
        let signature = crate::pass::parser::parse_signature_file(
            r#"sig fallback_probe v(3);
v(1) {
  breaking {
    add {
      mod api {
        host type Legacy;
        host type Restored;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.Legacy;
        api.Restored;

    }
  }
}
"#,
            None,
        )
        .expect("parse Haskell retained-host-type signature");
        let replayed =
            crate::sig::replay(&signature).expect("replay Haskell retained-host-type signature");
        let emitted =
            super::lower_package_with_signature(&package, "FallbackProbe", Some(&(2, replayed)))
                .expect("emit Haskell retained host types");
        let types = module(
            &emitted.owner_type_modules,
            "FallbackProbe.Host.Types.Modules.Api",
        );
        assert!(types.contains("{-# DEPRECATED type Legacy \""), "{types}");
        assert!(
            !types.contains("{-# DEPRECATED type Restored \""),
            "{types}"
        );
        assert!(
            types.contains("type Restored h = MissingRestored h"),
            "{types}"
        );
        assert!(types.contains("type Legacy h = RetiredLegacy h"), "{types}");
        for emitted_module in [&emitted.root_module, &emitted.core_module.1] {
            assert!(!emitted_module.contains("import qualified FallbackProbe.Runtime"));
            assert!(!emitted_module.contains("import FallbackProbe.Runtime"));
        }
        assert!(!emitted.cabal_manifest.1.contains("FallbackProbe.Runtime"));
    }

    fn inject_unknown_newtype_constructor(package: &mut Package<Routed>) {
        for entry in package.modules_mut() {
            for item in &mut entry.module.items {
                let Item::FnDef(function) = item else {
                    continue;
                };
                if function.name != "native_error" {
                    continue;
                }
                let value = function.body.clone();
                let meta = value.meta().clone();
                function.body = crate::ast::Expr::LowNewtypeCtor {
                    occurrence: Default::default(),
                    newtype: "MissingNativeErrorType".to_owned(),
                    member: "make".to_owned(),
                    type_args: Vec::new(),
                    payload: Box::new(value),
                    meta,
                    ext: (),
                };
                return;
            }
        }
        panic!("native-error fixture has a private `native_error` function");
    }

    #[test]
    fn native_emitter_errors_propagate() {
        let mut package = routed_package("mod api; fn native_error() -> . { () }");
        inject_unknown_newtype_constructor(&mut package);
        let error = render_package(&package).expect_err("native emitter errors propagate");
        assert_eq!(
            error.message,
            "Haskell native body: unknown newtype carrier `api.MissingNativeErrorType`"
        );
    }

    #[test]
    fn projected_rank_n_callees_are_annotated_before_every_visible_type_argument() {
        let package = routed_package(
            "mod api; import __intrinsics__; host type Cell; pub fn specialize_projected(polymorphic: [A] A) -> Cell { let source = __pair__[[A] A][ .]( polymorphic, ()); __fst__[[A] A][ .]( source)[Cell] } pub fn apply_projected(polymorphic: [A] A -> A, value: Cell) -> Cell { let source = __pair__[[A] A -> A][ .]( polymorphic, ()); __fst__[[A] A -> A][ .]( source)[Cell]( value) }",
        );
        let definition = |name: &str| {
            package
                .module("api")
                .expect("api module")
                .module
                .items
                .iter()
                .find_map(|item| match item {
                    Item::FnDef(function) if function.name == name => Some(function),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing projected-application function `{name}`"))
        };
        let specialize_body = &definition("specialize_projected").body;
        assert!(
            matches!(
                specialize_body,
                Expr::Let { value, body, .. }
                    if matches!(value.as_ref(), Expr::EnrichedTuple { .. })
                        && matches!(
                            body.as_ref(),
                            Expr::LowTypeApplication { callee, .. }
                                if matches!(callee.as_ref(), Expr::EnrichedProject { .. })
                        )
            ),
            "unexpected `specialize_projected` body shape: {specialize_body:#?}"
        );
        assert!(matches!(
            &definition("apply_projected").body,
            Expr::Let { value, body, .. }
                if matches!(value.as_ref(), Expr::EnrichedTuple { .. })
                    && matches!(
                        body.as_ref(),
                        Expr::LowIndirectCall {
                            callee,
                            type_args,
                            args,
                            ..
                        } if type_args.len() == 1
                            && args.len() == 1
                            && matches!(callee.as_ref(), Expr::EnrichedProject { .. })
                    )
        ));

        let emitted = render_package(&package).expect("render projected rank-N type application");
        for (function, expected_type) in [
            (
                "specialize_projected",
                standard_hs(":: (forall (t_a :: %KIND%.Type). m t_a)"),
            ),
            (
                "apply_projected",
                standard_hs(":: (forall (t_a :: %KIND%.Type). m (t_a -> m t_a))"),
            ),
        ] {
            let name = module_fn("api", function);
            let equation = emitted
                .lines()
                .find(|line| line.starts_with(&format!("{name} _pkg")))
                .unwrap_or_else(|| panic!("missing `{function}` module equation"));
            let projection = equation.find("case (k_source) of").unwrap_or_else(|| {
                panic!("fixture did not emit a raw tuple projection: {equation}")
            });
            let annotation = projection
                + equation[projection..]
                    .find(&expected_type)
                    .unwrap_or_else(|| {
                        panic!("rank-N projected callee lacks its exact type: {equation}")
                    });
            let visible_argument = annotation
                + equation[annotation..].find(" @").unwrap_or_else(|| {
                    panic!("type annotation does not precede application: {equation}")
                });
            assert!(projection < annotation, "{equation}");
            assert!(annotation < visible_argument, "{equation}");
        }
    }

    #[test]
    fn projected_rank_n_boundary_values_are_annotated_before_visible_type_arguments() {
        let emitted = render(
            "mod api; pub type { Pair: . & . { pub mk; pub get; }; }; pub type { Tuple: . & . { pub mk; pub get; }; }; pub type { Choice: ([B] B -> B) | . { pub mk; pub get; }; }; pub type { Shadow[Pair]: Pair & ([A] A -> A) & Tuple & Choice { pub mk; pub get; }; }; pub fn keep[Pair](value: Pair & ([A] A -> A) & Tuple & Choice) -> Pair & ([A] A -> A) & Tuple & Choice { value }",
        )
        .expect("render projected rank-N boundary value");
        let name = newtype_export_wrapper("api", "Shadow", "get");
        let signature = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{name} ::")))
            .expect("projector export signature");
        let returned = member_export_boundary("api", "Shadow", "get", BoundaryRoot::Ret);
        let returned_alias = boundary_alias(&returned);
        assert!(
            signature.contains(&returned_alias),
            "rank-N public signature lost its stable boundary alias: {signature}"
        );

        let equation = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{name} _pkg")))
            .expect("projector export equation");
        let projection = equation
            .find("case (__hp0) of")
            .unwrap_or_else(|| panic!("fixture did not emit a product projection: {equation}"));
        let annotation = projection
            + equation[projection..]
                .find(":: (forall")
                .unwrap_or_else(|| panic!("projected boundary operand is unannotated: {equation}"));
        let visible_argument = annotation
            + equation[annotation..].find(" @").unwrap_or_else(|| {
                panic!("source annotation does not precede type application: {equation}")
            });

        assert!(projection < annotation, "{equation}");
        assert!(annotation < visible_argument, "{equation}");
        let concrete = visible_parenthesized_type_application(equation, "= kioPure @");
        assert!(
            concrete.starts_with("(t_pair, (forall"),
            "a scoped type parameter was expanded as the same-named newtype: {concrete}"
        );
        assert!(
            concrete.contains("((), ())"),
            "transparent product path did not expand inside the concrete lift type: {concrete}"
        );
        assert!(
            concrete.contains("Either (forall"),
            "transparent sum path did not expand inside the concrete lift type: {concrete}"
        );
        assert!(
            !concrete.contains(&returned_alias),
            "the local lift kept the stable family alias opaque: {concrete}"
        );

        let keep = export_wrapper("api", "keep");
        let keep_equation = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{keep} _pkg")))
            .expect("ordinary export equation");
        let keep_concrete = visible_parenthesized_type_application(keep_equation, "kioPure @");
        assert!(
            keep_concrete.starts_with("(t_pair, (forall"),
            "ordinary exported result did not use the shared concrete lift: {keep_equation}"
        );

        let choice = newtype_export_wrapper("api", "Choice", "get");
        let choice_equation = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{choice} _pkg")))
            .expect("transparent newtype projector equation");
        let choice_concrete =
            visible_parenthesized_type_application(choice_equation, "= kioPure @");
        assert!(
            choice_concrete.starts_with("(FallbackProbe.KioStandardPrelude.Either (forall"),
            "transparent newtype wrapper did not use the shared concrete lift: {choice_equation}"
        );

        let constructor = newtype_export_wrapper("api", "Shadow", "mk");
        let constructor_equation = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{constructor} _pkg")))
            .expect("constructor export equation");
        let inward_annotation = constructor_equation.find(":: (forall").unwrap_or_else(|| {
            panic!("constructor's inward rank-N operand is unannotated: {constructor_equation}")
        });
        let inward_application = inward_annotation
            + constructor_equation[inward_annotation..]
                .find(" @")
                .unwrap_or_else(|| {
                    panic!(
                        "constructor's inward annotation does not precede type application: {constructor_equation}"
                    )
                });
        assert!(
            inward_annotation < inward_application,
            "{constructor_equation}"
        );
    }

    #[test]
    fn generic_sum_boundaries_demand_payloads_and_convert_callable_slots() {
        let emitted = render(
            "mod api; host fn choose[A][B](step: . -> (A | B)) -> A | B; pub fn roundtrip[A][B](step: . -> (A | B)) -> A | B { choose[A][ B]( step) } host fn thunks(value: (. -> .) | .) -> (. -> .) | .; pub fn converted(value: (. -> .) | .) -> (. -> .) | . { thunks(value) }",
        )
        .expect("render generic and callable sum boundaries");
        let equation = |name: &str| {
            let prefix = format!("{} _pkg", module_fn("api", name));
            emitted
                .lines()
                .find(|line| line.starts_with(&prefix))
                .expect("module equation")
        };
        let unchanged = equation("roundtrip");
        assert!(unchanged.contains("host__api__choose"), "{unchanged}");
        assert!(unchanged.contains("case"), "{unchanged}");
        assert!(unchanged.contains("`seq`"), "{unchanged}");
        assert_eq!(
            unchanged.matches("host__api__choose").count(),
            1,
            "{unchanged}"
        );
        let converted = equation("converted");
        assert!(converted.contains("case"), "{converted}");
        assert!(converted.contains("__hfd"), "{converted}");
    }

    #[test]
    fn rank_n_prepared_callback_and_host_value_returns_use_exact_lifts() {
        let emitted = render(
            "mod api; host fn host_return(value: .) -> ([A] A -> A) & .; pub fn keep_callback(value: (. -> (([A] A -> A) & .))) -> (. -> (([A] A -> A) & .)) { value } pub fn host_value() -> (. -> (([A] A -> A) & .)) { host_return }",
        )
        .expect("render rank-N prepared callbacks and host-function value");

        let callback = export_wrapper("api", "keep_callback");
        let callback_signature = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{callback} ::")))
            .expect("prepared callback export signature");
        let input_callback_ret = export_boundary("api", "keep_callback", BoundaryRoot::Arg(0))
            .nested(BoundaryStep::CallbackRet);
        let output_callback_ret = export_boundary("api", "keep_callback", BoundaryRoot::Ret)
            .nested(BoundaryStep::CallbackRet);
        for boundary in [&input_callback_ret, &output_callback_ret] {
            let alias = boundary_alias(boundary);
            assert!(
                callback_signature.contains(&alias),
                "prepared callback signature lost `{alias}`: {callback_signature}"
            );
        }
        let callback_equation = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{callback} _pkg")))
            .expect("prepared callback export equation");
        let concrete = standard_hs("(forall (t_a :: %KIND%.Type). m (t_a -> m t_a), ())");
        let (inward, outward) = callback_equation
            .split_once(" $ \\__ea0 -> ")
            .expect("converted callback passed to the export");
        for (leg, marker) in [
            (inward, ">>= \\__hfr0 -> kioPure @"),
            (outward, "kioBind @"),
            (outward, "__hfr0 $ kioPure @"),
        ] {
            assert_eq!(
                visible_parenthesized_type_application(leg, marker),
                concrete,
                "prepared callback bind or lift lost its type: {leg}"
            );
        }

        let host_value = module_fn("api", "host_value");
        let host_value_equation = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{host_value} _pkg")))
            .expect("host-function-value module equation");
        let host = host_field("api", "host_return");
        let host_signature = emitted
            .lines()
            .find(|line| line.contains(&format!("{host} ::")))
            .expect("host-function signature");
        let host_return = boundary_alias(&BoundaryId::env("api", "host_return", BoundaryRoot::Ret));
        assert!(
            host_signature.contains(&host_return),
            "host-function signature lost `{host_return}`: {host_signature}"
        );
        let host_marker = format!("({host} (pkgHost _pkg)) >>= \\__hfr -> kioPure @");
        let host_lift = visible_parenthesized_type_application(host_value_equation, &host_marker);
        assert_eq!(host_lift, concrete, "host-function-value return lift");
    }

    #[test]
    fn canonical_newtype_path_is_not_replayed_as_a_source_alias() {
        let package = routed_package_files(&[
            (
                "actual.kio",
                "mod actual; pub type { Box[A]: A { pub mk; pub get; }; };",
            ),
            (
                "wrong.kio",
                "mod wrong; pub type { Box[A]: A & A { pub mk; pub get; }; };",
            ),
            (
                "caller.kio",
                "mod caller; import actual as a; import wrong as actual; fn keep[A](x: a.Box[A]) -> a.Box[A] { x }",
            ),
        ]);
        let caller = &package.module("caller").expect("caller module").module;
        let keep = caller
            .items
            .iter()
            .find_map(|item| match item {
                Item::FnDef(definition) if definition.name == "keep" => Some(definition),
                _ => None,
            })
            .expect("keep function");
        let parameter = keep
            .sig
            .params
            .iter()
            .find_map(|param| match param {
                SignatureParam::Value(param) => param.ty.as_ref(),
                SignatureParam::Type(_) => None,
            })
            .expect("keep value parameter");
        let assert_actual_box = |ty: &Type<Routed>| {
            let Type::Path { segments, args, .. } = ty else {
                panic!("expected canonical newtype path, got {ty:?}")
            };
            assert_eq!(
                segments
                    .iter()
                    .map(crate::ast::PathSegment::as_str)
                    .collect::<Vec<_>>(),
                ["actual", "Box"]
            );
            assert_eq!(args.len(), 1);
        };
        assert_actual_box(parameter);
        assert_actual_box(&keep.ret);

        let resolution = crate::backends::haskell::skin::NewtypeResolution::build(&package);
        assert_eq!(
            resolution.key_of(parameter, Some("caller")).as_deref(),
            Some("actual.Box")
        );
        assert_eq!(
            resolution.key_of(&keep.ret, Some("caller")).as_deref(),
            Some("actual.Box")
        );
    }

    #[test]
    fn public_foralls_stage_only_when_the_polymorphism_is_first_class() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host fn direct[A](value: A) -> A; host fn nested(callback: [A] A -> A) -> .;",
            )],
            "api;",
        );
        let emitted = render_package(&package).expect("render Haskell");
        let direct = emitted
            .lines()
            .find(|line| line.contains(&host_field("api", "direct")))
            .expect("direct host field");
        assert!(
            direct.contains(&standard_hs(":: forall (t_a :: %KIND%.Type). t_a -> m t_a")),
            "{direct}"
        );
        let nested = emitted
            .lines()
            .find(|line| line.contains(&host_field("api", "nested")))
            .expect("nested host field");
        assert!(
            nested.contains(&standard_hs(
                ":: (forall (t_a :: %KIND%.Type). m (t_a -> m t_a)) -> m ()"
            )),
            "{nested}"
        );
    }

    #[test]
    fn generic_host_calls_check_demand_under_the_declared_schema() {
        let emitted = render(
            "mod api; host fn invoke[A](step: A -> A, value: A) -> A; host fn keep[*F][A](value: F[A]) -> F[A]; host fn obtain[A](_value: A) -> [B] B -> B; host fn observe() -> .; pub fn anonymous() { invoke[.]( .(value) { value }, observe()) } pub fn opaque[*G][T](value: G[T]) -> G[T] { keep[G][ T]( value) } pub fn returned() -> [B] B -> B { obtain[.]( ()) }",
        )
        .expect("generic host-call schemas");
        let equation = |name: &str| {
            let prefix = format!("{} _pkg", module_fn("api", name));
            emitted
                .lines()
                .find(|line| line.starts_with(&prefix))
                .expect("module equation")
        };
        let anonymous = equation("anonymous");
        let signature = anonymous.find(":: forall").expect("local schema signature");
        let schema = anonymous[..signature]
            .rfind("let {")
            .expect("local whole-call schema");
        assert!(anonymous[..schema].contains("kioEval"), "{anonymous}");
        assert!(
            anonymous[..schema].contains("host__api__observe"),
            "{anonymous}"
        );
        assert_eq!(
            anonymous.matches("host__api__observe").count(),
            1,
            "{anonymous}"
        );
        assert_eq!(
            anonymous.matches("host__api__invoke").count(),
            1,
            "{anonymous}"
        );
        assert!(
            anonymous[schema..].contains(&standard_hs(
                ":: forall (t_a :: %KIND%.Type). (t_a -> m t_a) -> t_a -> m t_a"
            )),
            "{anonymous}"
        );
        assert!(
            anonymous[schema..].contains("(pkgHost _pkg) @t_a"),
            "{anonymous}"
        );
        let opaque = equation("opaque");
        assert!(opaque.contains(&standard_hs(
            ":: forall (t_f :: %KIND%.Type -> %KIND%.Type) (t_a :: %KIND%.Type). (t_f t_a) -> m (t_f t_a)"
        )), "{opaque}");
        assert!(opaque.contains("(pkgHost _pkg) @t_f @t_a"), "{opaque}");
        assert!(opaque.contains("@t_g @t_t"), "{opaque}");
        let returned = equation("returned");
        assert!(returned.contains(&standard_hs(
            ":: forall (t_a :: %KIND%.Type). t_a -> m (forall (t_b :: %KIND%.Type). m (t_b -> m t_b))"
        )), "{returned}");
    }

    #[test]
    fn local_host_schema_keeps_the_callers_type_arguments_outside_its_scope() {
        let emitted = render(
            "mod api; host fn relay[A][A2](item: A, extra: A2) -> A; pub fn keep[A](item: A) -> A { relay[A][.](item, ()) }",
        )
        .expect("generic host call with a same-named caller type");
        let prefix = format!("{} _pkg", module_fn("api", "keep"));
        let body = emitted
            .lines()
            .find(|line| line.starts_with(&prefix))
            .expect("module equation");
        let (declaration, call) = body.rsplit_once(" } in ").expect("local helper call");
        assert!(declaration.contains("@schema_t_a @t_a2"), "{body}");
        assert!(call.contains(" @t_a @() "), "{body}");
    }

    #[test]
    fn public_host_fields_preserve_source_parameters() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; pub type Unit_alias = .; host fn product[A][B](pair: A & B) -> .; host fn split[A][B](left: A, right: B) -> .; host fn direct_unit() -> .; host fn substituted_unit(value: Unit_alias) -> .;",
            )],
            "api;",
        );
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit owner host class");
        let host = module(
            &emitted.owner_host_modules,
            "FallbackProbe.Host.Modules.Api",
        );
        let field = |name: &str| signature(host, name);

        let product = field("product");
        let split = field("split");
        assert!(
            product.contains(&standard_hs(
                ":: forall (t_a :: %KIND%.Type) (t_b :: %KIND%.Type). h -> (t_a, t_b) -> m ()"
            )),
            "{product}"
        );
        assert!(
            split.contains(&standard_hs(
                ":: forall (t_a :: %KIND%.Type) (t_b :: %KIND%.Type). h -> t_a -> t_b -> m ()"
            )),
            "{split}"
        );

        let direct = field("directUnit");
        let alias = field("substitutedUnit");
        assert!(direct.contains(":: h -> m ()"), "{direct}");
        // Transparent aliases are canonicalized before facade planning, so a
        // declaration written through a Unit alias is nullary too. The
        // distinct substituted-Unit rule applies when an existing semantic
        // slot is later instantiated with Unit; the shared planner pins that
        // occurrence and the nested callback adapter consumes its layout.
        assert!(alias.contains(":: h -> m ()"), "{alias}");
    }

    #[test]
    fn discarded_values_keep_exact_rank_n_types_and_strictness() {
        let mut package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host fn observe() -> .; type { Receiver: [A][B] A -> A { mk; get }; }; fn identity[A][B](value: A) -> A { value } fn factory() -> Receiver { observe(); Receiver.mk(identity) } fn pure_discard(value: Receiver) -> . { let unused = Receiver.get(value); () } fn effectful_discard() -> . { let unused = Receiver.get(factory()); observe() } fn ordinary_discard() -> . { observe(); () } pub fn run() { pure_discard(factory()); effectful_discard(); ordinary_discard() }",
            )],
            "**;",
        );
        let mut replaced = 0;
        for entry in package.modules_mut() {
            for item in &mut entry.module.items {
                let Item::FnDef(function) = item else {
                    continue;
                };
                if !matches!(function.name.as_str(), "pure_discard" | "effectful_discard") {
                    continue;
                }
                let Expr::Let {
                    value, body, meta, ..
                } = &function.body
                else {
                    panic!("discard fixture begins with its unused binding")
                };
                function.body = Expr::Seq {
                    occurrence: Default::default(),
                    value: value.clone(),
                    body: body.clone(),
                    meta: meta.clone(),
                };
                replaced += 1;
            }
        }
        assert_eq!(replaced, 2);
        let emitted = render_package(&package).expect("render discarded values");
        let equation = |name: &str| {
            let prefix = format!("{} _pkg", module_fn("api", name));
            emitted
                .lines()
                .find(|line| line.starts_with(&prefix))
                .expect("module equation")
        };
        let pure = equation("pure_discard");
        assert!(pure.contains("seq @(forall"), "{pure}");
        assert!(!pure.contains("kioBind"), "{pure}");
        let effectful = equation("effectful_discard");
        assert!(effectful.contains("kioBind @(forall"), "{effectful}");
        assert!(effectful.contains("seq @(forall"), "{effectful}");
        assert!(!effectful.contains(" >> "), "{effectful}");
        let ordinary = equation("ordinary_discard");
        assert!(ordinary.contains(" >>= "), "{ordinary}");
        assert!(ordinary.contains(" `seq` "), "{ordinary}");
        assert!(!ordinary.contains("kioBind"), "{ordinary}");
    }

    #[test]
    fn native_rank_n_sum_injections_keep_typed_constructors_and_demand() {
        let emitted = render(
            "mod api; import __intrinsics__; host type I32 role(i32); host fn produce() -> [A] I32; pub type Stage = [A] I32; pub fn left(value: [A] I32) -> ([A] I32) | . { __left__[[A] I32][ .]( value) } pub fn right(value: [A] I32) -> . | ([A] I32) { __right__[.][ [A] I32]( value) } pub fn effectful() -> . | ([A] I32) { __right__[.][ [A] I32]( produce()) } pub fn alias(value: Stage) -> . | Stage { __right__[.][ Stage]( value) } pub fn nested(value: . & Stage) -> . | (. & Stage) { __right__[.][ . & Stage]( value) }",
        )
        .expect("render native rank-N sum injections");
        for (name, constructor, effectful) in [
            ("left", "Left @(forall", false),
            ("right", "Right @() @(forall", false),
            ("effectful", "Right @() @(forall", true),
            ("alias", "Right @() @(forall", false),
            ("nested", "Right @() @(", false),
        ] {
            let prefix = format!("{} _pkg", module_fn("api", name));
            let body = emitted
                .lines()
                .find(|line| line.starts_with(&prefix))
                .expect("module equation");
            assert!(body.contains(constructor), "{body}");
            assert!(body.contains("seq @("), "{body}");
            assert!(body.contains("forall"), "{body}");
            assert_eq!(body.contains("kioBind @(forall"), effectful, "{body}");
        }
    }

    #[test]
    fn effectful_residual_module_call_uses_rank_n_lift() {
        let emitted = render(
            "mod api; fn delay[X](value: X)[A] -> X { value } pub fn caller() -> . { let source = delay(.[B](left: B, _right: B) -> B { left }); () }",
        )
        .expect("render Haskell");
        let caller = module_fn("api", "caller");
        let body = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{caller} _pkg =")))
            .expect("caller body");

        assert!(
            body.contains(&standard_hs(
                "kioPure @(forall (t_a :: %KIND%.Type). m (forall (t_b :: %KIND%.Type). m ((t_b, t_b) -> m t_b)))"
            )),
            "{body}"
        );
    }

    #[test]
    fn strict_pure_residual_argument_keeps_the_inner_forall_annotation() {
        let emitted = render(
            "mod api; fn staged[A](_left: A)[B][C](_middle: B, right: C) -> C { right } pub fn run() -> [B][C] (B & C) -> C { staged(()) }",
        )
        .expect("render strict residual argument");
        let caller = module_fn("api", "run");
        let body = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{caller} _pkg =")))
            .expect("caller body");
        let residual = body
            .split_once(" `seq` ")
            .expect("supplied argument is demanded before returning the residual")
            .1;
        assert!(residual.starts_with("(((\\ @t_b ->"), "{body}");
        let expected = standard_hs(
            ":: (forall (t_b :: %KIND%.Type). m (forall (t_c :: %KIND%.Type). m ((t_b, t_c) -> m t_c)))",
        );
        assert!(residual.contains(&expected), "{body}");
    }

    #[test]
    fn nested_subproducts_select_one_path_without_repeated_cases() {
        let mut ty = "T".to_owned();
        let mut body = "row".to_owned();
        for _ in 0..19 {
            ty = format!("({ty} & T)");
            body = format!("__fst__({body})");
        }
        let emitted = render(&format!(
            "mod api; import __intrinsics__; pub pure fn first[T](row: {ty}) -> T {{ {body} }}"
        ))
        .expect("render left-nested projections");
        let first = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{} _pkg", module_fn("api", "first"))))
            .expect("first body");
        assert_eq!(first.matches("case ").count(), 1, "{first}");
        assert_eq!(first.matches(", _)").count(), 19, "{first}");
    }

    #[test]
    fn wide_result_projects_each_pair_once() {
        let width = 20;
        let product = std::iter::repeat_n("T", width)
            .collect::<Vec<_>>()
            .join(" & ");
        let source = format!(
            "mod api; pub type Wide[T] = {product}; pub fn keep[T](row: Wide[T]) -> Wide[T] {{ row }}"
        );
        let emitted = render(&source).expect("render wide result");
        let equation = emitted
            .lines()
            .find(|line| line.starts_with("export__api__keep _pkg"))
            .expect("missing keep export");
        assert_eq!(equation.matches("(_, __sel) -> __sel").count(), width - 1);
        assert_eq!(equation.matches("(__sel, _) -> __sel").count(), width - 1);
        assert_eq!(equation.matches(" `seq` ").count(), 2 * width);
    }

    #[test]
    fn groups_of_projections_reuse_tails_without_skipping_argument_demand() {
        let source = "mod api; import __intrinsics__;
            host type N;
            host fn observe(a: N, b: N, c: N) -> N;
            pure fn first(a: N, _b: N, _c: N) -> N { a }
            pub pure fn direct(p: N & N & N) -> N {
                first(__fst__(p), __fst__(__snd__(p)), __snd__(__snd__(p)))
            }
            pub fn indirect(p: N & N & N) -> N {
                .(a: N, _b: N, _c: N) { a }(__fst__(p), __fst__(__snd__(p)), __snd__(__snd__(p)))
            }
            pub fn send(p: N & N & N) -> N {
                observe(__fst__(p), __fst__(__snd__(p)), __snd__(__snd__(p)))
            }
            fn via(a: N, b: N, c: N) -> N { observe(a, b, c) }
            pub fn relay(p: N & N & N) -> N {
                via(__fst__(p), __fst__(__snd__(p)), __snd__(__snd__(p)))
            }";
        // Optimization combines the recovered binary selectors into a
        // single group before routing, as in a regular package build.
        let recovered = recovered_package_files_with_bridge(&[("api.kio", source)], "**;");
        let routed =
            crate::pass::route::route_package(&crate::pass::optimize::optimize_package(recovered));
        let emitted = render_package(&routed).expect("emit product users");
        for name in ["direct", "indirect", "send", "relay"] {
            let start = format!("{} _pkg k_p =", module_fn("api", name));
            let line = emitted
                .lines()
                .find(|line| line.starts_with(&start))
                .expect("consumer");
            let demand = if name == "direct" {
                "`seq`"
            } else {
                "kioEval (case ("
            };
            assert_eq!(line.matches(demand).count(), 3, "{line}");
            assert_eq!(line.matches("case (k_p)").count(), 2, "{line}");
            let mut remaining = line;
            for path in [
                "case (k_p) of { (__sel, _) -> __sel }",
                "case (__p0_tail1) of { (__sel, _) -> __sel }",
                "case (__p0_tail1) of { (_, __sel) -> __sel }",
            ] {
                remaining = remaining
                    .split_once(path)
                    .unwrap_or_else(|| panic!("{line}"))
                    .1;
            }
        }
    }

    #[test]
    fn native_wide_closure_projects_from_one_linear_binder_pattern() {
        const WIDTH: usize = 16;
        let params = (0..WIDTH)
            .map(|index| format!("p{index}: I32"))
            .collect::<Vec<_>>()
            .join(", ");
        let args = (0..WIDTH)
            .map(|index| format!("p{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let product = std::iter::repeat_n("I32", WIDTH)
            .collect::<Vec<_>>()
            .join(" & ");
        let source = format!(
            "mod api; host type I32 role(i32); fn consume({params}) -> I32 {{ p0 }} pub fn make() -> ({product}) -> I32 {{ .({params}) {{ consume({args}) }} }}"
        );

        let emitted = render(&source).expect("render wide native Haskell closure");
        let make = emitted
            .lines()
            .find(|line| line.starts_with(&format!("{} _pkg =", module_fn("api", "make"))))
            .expect("native make body");

        assert_eq!(make.matches("case").count(), 0, "{make}");
        assert_eq!(make.matches("@(~(__p").count(), 1, "{make}");
        assert!(
            (0..WIDTH).all(|index| make.contains(&format!("__p{index}"))),
            "{make}"
        );
        assert!(make.len() < 4_000, "wide closure grew nonlinearly: {make}");
    }

    #[test]
    fn native_signature_observes_ordered_type_binder_scope() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; host type T role(str); pub fn ordered(value: T)[T](later: T) -> T { later }",
            )],
            "api;",
        );
        let emitted = render_package(&package).expect("render Haskell");
        let after_comment = emitted
            .split_once("-- Module fn `ordered`")
            .map(|(_, suffix)| suffix)
            .expect("ordered native function comment");
        let signature = after_comment
            .lines()
            .nth(1)
            .expect("ordered native function signature");
        let later_binder = standard_hs("forall (t_t :: %KIND%.Type).");
        let Some((before_later_binder, after_later_binder)) = signature.split_once(&later_binder)
        else {
            panic!("later T binder must remain at its declared boundary: {signature}")
        };

        assert!(
            before_later_binder.contains("HostType_") && !before_later_binder.contains(" t_t"),
            "the earlier T parameter must remain the exact host type: {signature}"
        );
        assert!(
            after_later_binder.contains("t_t -> t_t"),
            "the later parameter and return must use the later T binder: {signature}"
        );
    }

    #[test]
    fn recursive_newtype_classification_preserves_parametric_carrier_arguments() {
        let package = routed_package(
            "mod api; pub type { Const[A]: . { pub mk; pub get; }; }; pub rec type { Finite: Const[Finite] { pub mk; pub get; }; }; pub type { Id[A]: A { pub mk; pub get; }; }; pub rec type { Recursive: Id[.] & Id[Recursive] { pub mk; pub get; }; };",
        );
        let resolution = crate::backends::haskell::skin::NewtypeResolution::build(&package);
        let declaration = |name: &str| {
            package
                .module("api")
                .and_then(|entry| {
                    entry.module.items.iter().find_map(|item| match item {
                        Item::Newtype(declaration) if declaration.name == name => Some(declaration),
                        _ => None,
                    })
                })
                .unwrap_or_else(|| panic!("missing api.{name}"))
        };
        let is_recursive = |name| {
            crate::backends::haskell::skin::newtype_is_recursive_with_atomic_newtypes(
                declaration(name),
                "api",
                &package,
                &resolution,
                |_, _| false,
            )
        };

        // `Const` is a parametric abstract Haskell carrier, so its phantom
        // argument remains in the host type even though it is absent from the
        // value payload. `Finite` therefore needs a nominal anchor too.
        assert!(is_recursive("Finite"));
        assert!(is_recursive("Recursive"));
    }

    #[test]
    fn public_opaque_newtypes_export_abstract_declaration_stable_carriers() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; type { Hidden_payload: . { mk; get; }; }; pub type { Opaque_a: Hidden_payload { mk; get; }; }; pub type { Opaque_b: Hidden_payload { mk; get; }; }; pub type { Constructor_only[A]: A { pub mk; get; }; }; pub type { Projector_only[A]: A { mk; pub get; }; }; pub type { Existential <U>: U { mk; pub get; }; }; pub type { Transparent_both: . { pub mk; pub get; }; }; rec { pub type { Outer: Hidden { pub mk; pub get; }; }; pub type { Hidden: Outer { mk; get; }; }; } rec { pub type { Constructor_outer: Constructor_hidden { pub mk; pub get; }; }; pub type { Constructor_hidden: Constructor_outer { pub mk; get; }; }; } rec { pub type { Projector_outer: Projector_hidden { pub mk; pub get; }; }; pub type { Projector_hidden: Projector_outer { mk; pub get; }; }; } pub rec type { Direct_recursive: . | Direct_recursive { pub mk; pub get; }; }; pub fn keep_a(value: Opaque_a) -> Opaque_a { value } pub fn keep_b(value: Opaque_b) -> Opaque_b { value } host fn echo_outer(value: Outer) -> Outer; host fn echo_constructor_outer(value: Constructor_outer) -> Constructor_outer; host fn echo_projector_outer(value: Projector_outer) -> Projector_outer; host fn echo_direct(value: Direct_recursive) -> Direct_recursive;",
            )],
            "api;",
        );
        let emitted = super::lower_package(&package, "FallbackProbe").expect("emit Haskell");
        let owner = module(&emitted.public_modules, "FallbackProbe.Modules.Api");
        let owner_header = header(owner);
        let nominals = module(
            &emitted.internal_modules,
            "FallbackProbe.Internal.Nominal.Modules.Api",
        );
        for carrier in [
            "OpaqueA",
            "OpaqueB",
            "ConstructorOnly",
            "ProjectorOnly",
            "Hidden",
            "ConstructorHidden",
            "ProjectorHidden",
            "DirectRecursive",
            "Existential",
        ] {
            assert!(
                owner_header.contains(&format!("OwnerTypes.{carrier}")),
                "{owner_header}"
            );
            assert!(
                !owner_header.contains(&format!("{carrier}(..)")),
                "{owner_header}"
            );
            let declaration = if carrier == "Existential" {
                "data"
            } else {
                "newtype"
            };
            assert!(
                nominals.contains(&format!("\n{declaration} {carrier} ")),
                "{nominals}"
            );
        }
        let ctor = header(module(
            &emitted.member_modules,
            "FallbackProbe.Types.Modules.Api.Constructor_only",
        ));
        assert!(ctor.contains(".Constructor_only.mk"), "{ctor}");
        assert!(!ctor.contains(".Constructor_only.get"), "{ctor}");
        let projector = header(module(
            &emitted.member_modules,
            "FallbackProbe.Types.Modules.Api.Projector_only",
        ));
        assert!(projector.contains(".Projector_only.get"), "{projector}");
        assert!(!projector.contains(".Projector_only.mk"), "{projector}");
        for transparent in [
            "Outer",
            "ConstructorOuter",
            "ProjectorOuter",
            "TransparentBoth",
        ] {
            assert!(
                !nominals.contains(&format!("\nnewtype {transparent} ")),
                "{nominals}"
            );
        }
        let host = module(
            &emitted.owner_host_modules,
            "FallbackProbe.Host.Modules.Api",
        );
        for (method, carrier) in [
            ("echoOuter", "Hidden"),
            ("echoConstructorOuter", "ConstructorHidden"),
            ("echoProjectorOuter", "ProjectorHidden"),
            ("echoDirect", "DirectRecursive"),
        ] {
            let method = signature(host, method);
            assert_eq!(
                method
                    .matches(&format!("FallbackProbe.Modules.Api.{carrier} h m"))
                    .count(),
                2,
                "{method}"
            );
        }
    }

    #[test]
    fn same_leaf_public_newtypes_keep_exact_carrier_identities() {
        let package = routed_package_files_with_bridge(
            &[
                (
                    "left.kio",
                    "mod left; pub type { Token: . { mk; get; }; }; host fn round_token(value: Token) -> Token;",
                ),
                (
                    "right.kio",
                    "mod right; pub type { Token: . { mk; get; }; }; host fn round_token(value: Token) -> Token;",
                ),
            ],
            "left; right;",
        );
        let emitted = super::lower_package(&package, "FallbackProbe").expect("emit Haskell");
        for owner in ["Left", "Right"] {
            let public_path = format!("FallbackProbe.Modules.{owner}");
            let nominal_path = format!("FallbackProbe.Internal.Nominal.Modules.{owner}");
            let facade = module(&emitted.public_modules, &public_path);
            assert!(header(facade).contains("(OwnerTypes.Token)"), "{facade}");
            assert!(
                facade.contains(&format!(
                    "import qualified {nominal_path} as OwnerTypes (Token)"
                )),
                "{facade}"
            );
            let nominal = module(&emitted.internal_modules, &nominal_path);
            assert!(nominal.contains("\nnewtype Token "), "{nominal}");
            let host_path = format!("FallbackProbe.Host.Modules.{owner}");
            let host = module(&emitted.owner_host_modules, &host_path);
            let roundtrip = signature(host, "roundToken");
            assert_eq!(
                roundtrip
                    .matches(&format!("{public_path}.Token h m"))
                    .count(),
                2,
                "{roundtrip}"
            );
        }
    }

    #[test]
    fn unbridged_public_signatures_do_not_export_native_carrier_heads() {
        let package = routed_package_files_with_bridge(
            &[
                ("api.kio", "mod api; pub fn keep(value: .) -> . { value }"),
                (
                    "hidden.kio",
                    "mod hidden; pub type { Secret[A]: A { mk; get; }; }; pub fn keep_secret[A](value: Secret[A]) -> Secret[A] { value }",
                ),
            ],
            "api;",
        );
        let emitted = super::lower_package(&package, "FallbackProbe").expect("emit Haskell");
        let nominal = module(
            &emitted.internal_modules,
            "FallbackProbe.Internal.Nominal.Modules.Hidden",
        );
        assert!(nominal.contains("\nnewtype Secret "), "{nominal}");
        let core = &emitted.core_module.1;
        assert!(
            !core.contains("FallbackProbe.Internal.Nominal.Modules.Hidden"),
            "{core}"
        );
        let cabal_modules = |field: &str| {
            emitted
                .cabal_manifest
                .1
                .lines()
                .filter_map(|line| line.trim_start().strip_prefix(field))
                .flat_map(|line| line.split(','))
                .map(str::trim)
                .collect::<std::collections::BTreeSet<_>>()
        };
        let private = std::iter::once(&emitted.core_module)
            .chain(&emitted.internal_modules)
            .map(|(name, _)| name.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        let exposed = cabal_modules("exposed-modules:");
        assert_eq!(cabal_modules("other-modules:"), private);
        assert!(exposed.contains("FallbackProbe"), "{exposed:?}");
        assert!(exposed.is_disjoint(&private), "{exposed:?}");
        assert!(
            exposed.iter().all(|name| !name.contains(".Hidden")),
            "{exposed:?}"
        );
        for (name, source) in &emitted.public_modules {
            assert!(
                !header(source).contains("Secret"),
                "{name}: {}",
                header(source)
            );
        }
    }

    #[test]
    fn unbridged_public_values_do_not_enter_the_facade() {
        let package = routed_package_files_with_bridge(
            &[
                (
                    "api.kio",
                    "mod api; import hidden as other; pub fn keep(value: . & .) -> . & . { other.hidden_pair(value) } pub fn delayed() -> . -> (. -> .) { .() { other.hidden_identity } }",
                ),
                (
                    "hidden.kio",
                    "mod hidden; pub fn hidden_pair(value: . & .) -> . & . { value } pub fn hidden_identity(value: .) -> . { value } pub fn unused(value: .) -> . { value } pub type { Hidden_pair: . & . { pub mk; pub get; }; };",
                ),
            ],
            "api;",
        );
        let emitted = super::lower_package(&package, "FallbackProbe").expect("emit Haskell");
        let visible = module(&emitted.public_modules, "FallbackProbe.Modules.Api");
        assert!(
            header(visible).contains("FallbackProbe.Modules.Api.keep"),
            "{visible}"
        );
        let core = &emitted.core_module.1;
        for hidden in [
            export_wrapper("hidden", "hidden_pair"),
            export_wrapper("hidden", "hidden_identity"),
            super::export_newtype_wrapper_name("hidden", "Hidden_pair", "mk"),
            super::export_newtype_wrapper_name("hidden", "Hidden_pair", "get"),
            boundary_alias(&export_boundary(
                "hidden",
                "hidden_pair",
                BoundaryRoot::Arg(0),
            )),
            boundary_alias(&export_boundary("hidden", "hidden_pair", BoundaryRoot::Ret)),
            boundary_alias(&member_export_boundary(
                "hidden",
                "Hidden_pair",
                "mk",
                BoundaryRoot::Arg(0),
            )),
            boundary_alias(&member_export_boundary(
                "hidden",
                "Hidden_pair",
                "get",
                BoundaryRoot::Ret,
            )),
        ] {
            assert!(
                !core.contains(&hidden),
                "unbridged facade declaration `{hidden}` was emitted"
            );
        }
        for (name, _) in emitted.public_modules.iter().chain(&emitted.member_modules) {
            assert!(!name.contains(".Hidden"), "{name}");
        }
        let has_equation = |name| {
            let prefix = format!("{} _pkg ", module_fn("hidden", name));
            core.lines()
                .any(|line| line.starts_with(&prefix) && line.contains(" = "))
        };
        assert!(has_equation("hidden_pair"), "{core}");
        assert!(has_equation("hidden_identity"), "{core}");
        assert!(!has_equation("unused"), "{core}");
    }

    #[test]
    fn nested_closure_type_binder_survives_newtype_result_reconstruction() {
        let output = render(
            "mod api; type { T: . { mk; get; }; }; pub type { Box[A]: A { pub mk; pub get; }; }; pub fn box_value() -> [T] T -> Box[T] { .[T](value) { Box.mk[T]( value) } }",
        )
        .expect("render nested polymorphic closure");
        let box_value = module_fn("api", "box_value");
        let body = output
            .lines()
            .find(|line| line.starts_with(&format!("{box_value} _pkg =")))
            .expect("box_value native body");

        assert!(!body.contains(":: m"), "{body}");
    }

    #[test]
    fn adding_an_unrelated_same_leaf_alias_cannot_change_a_path_kind() {
        let baseline = routed_package("mod api;");
        let extended = routed_package_files(&[
            ("api.kio", "mod api;"),
            ("decoy.kio", "mod decoy; pub type Shared[*F][A] = F[A];"),
        ]);
        let names = HaskellNames::derive("FallbackProbe");
        let span = crate::span::Span::new(0, 0);
        let ty = Type::synth_path(
            vec!["Shared".to_owned()],
            vec![
                Type::synth_path(vec!["Left".to_owned()], Vec::new(), span),
                Type::synth_path(vec!["Right".to_owned()], Vec::new(), span),
            ],
            span,
        );
        let expected = Some(Kind::arrow_chain(2));

        for package in [&baseline, &extended] {
            let shapes = crate::backends::haskell::skin::HaskellShapes::new(package, &names);
            assert_eq!(shapes.path_kind_scoped_in(&ty, &[], Some("api")), expected);
        }
    }

    #[test]
    fn opaque_application_arguments_keep_canonical_callable_domains() {
        let output = render(
            "mod api; host type N; host type Box[A]; pub fn boxed(value: Box[. -> N]) -> Box[. -> N] { value } pub fn abstract_box[*F](value: F[. -> N]) -> F[. -> N] { value } pub fn direct(value: . -> N) -> . -> N { value } pub fn compound(value: Box[(. -> N) & ([A] A -> A)]) -> Box[(. -> N) & ([A] A -> A)] { value } pub fn visible(value: (. -> N) & ([A] A -> A)) -> (. -> N) & ([A] A -> A) { value }",
        )
        .expect("render opaque native callable arguments");
        let line = |prefix: &str| {
            output
                .lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("missing {prefix}: {output}"))
        };
        for name in ["boxed", "abstractBox"] {
            let signature = line(&format!("export__api__{name} ::"));
            let head = if name == "boxed" {
                "HostType__api__Box h"
            } else {
                "t_f"
            };
            assert!(
                signature.contains(&format!("{head} (() -> m (HostType__api__N h))")),
                "{signature}"
            );
        }
        let direct = line("export__api__direct ::");
        assert!(!direct.contains("() -> m"), "{direct}");
        let nested = line("type Export_api__compound_Arg0_App0 ");
        assert!(nested.contains("() -> m"), "{nested}");
        let visible = line("type Export_api__visible_Result ");
        assert!(!visible.contains("() -> m"), "{visible}");
    }

    #[test]
    fn sum_boundary_conversion_retains_exact_polymorphic_arms() {
        let output = render(
            "mod api; host type N; pub fn direct_choice(value: (. -> N) | ([A] A -> A)) -> (. -> N) | ([A] A -> A) { value } pub fn ordinary(value: N | .) -> N | . { value }",
        )
        .expect("render polymorphic sum conversion");
        let direct = output
            .lines()
            .find(|line| line.starts_with("export__api__directChoice _pkg"))
            .expect("direct sum wrapper");
        assert_eq!(direct.matches("either @").count(), 2, "{direct}");
        assert!(
            direct.contains("either @(m (HostType__api__N h)) @(FallbackProbe.KioStandardPrelude.Either (() -> m"),
            "{direct}"
        );
        assert!(
            direct.contains("either @(() -> m (HostType__api__N h)) @(FallbackProbe.KioStandardPrelude.Either (m"),
            "{direct}"
        );
        assert_eq!(direct.matches("Left @").count(), 2, "{direct}");
        assert_eq!(direct.matches("Right @").count(), 2, "{direct}");
        assert_eq!(direct.matches("(arg0)").count(), 1, "{direct}");
        assert!(!direct.contains("case "), "{direct}");

        let ordinary = output
            .lines()
            .find(|line| line.starts_with("export__api__ordinary _pkg"))
            .expect("ordinary sum wrapper");
        assert_eq!(ordinary.matches("(arg0)").count(), 1, "{ordinary}");
        assert_eq!(ordinary.matches("case ").count(), 2, "{ordinary}");
        assert_eq!(ordinary.matches("`seq`").count(), 4, "{ordinary}");
        assert_eq!(
            ordinary.matches(&module_fn("api", "ordinary")).count(),
            1,
            "{ordinary}"
        );
    }

    #[test]
    fn sum_boundary_conversion_covers_nested_arms_and_callback_legs() {
        let output = render(
            "mod api; host type N; host fn echo(value: (. -> N) | ([A] A -> A)) -> (. -> N) | ([A] A -> A); pub fn via_host(value: (. -> N) | ([A] A -> A)) -> (. -> N) | ([A] A -> A) { echo(value) } pub fn three(value: (. -> N) | . | ([A] A -> A)) -> (. -> N) | . | ([A] A -> A) { value } pub fn callback(value: (. -> N) | ([A] A -> A), apply: ((. -> N) | ([A] A -> A)) -> ((. -> N) | ([A] A -> A))) -> (. -> N) | ([A] A -> A) { apply(value) } pub fn nested[A](value: ((. -> A) | ([B] B -> B)) & N) -> ((. -> A) | ([B] B -> B)) & N { value }",
        )
        .expect("render nested and callback sum conversion");
        let wrapper = |name: &str| {
            output
                .lines()
                .find(|line| line.starts_with(&format!("export__api__{name} _pkg")))
                .unwrap_or_else(|| panic!("missing wrapper {name}: {output}"))
        };
        assert_eq!(wrapper("three").matches("either @").count(), 4);
        assert_eq!(wrapper("three").matches("(arg0)").count(), 1);
        assert_eq!(wrapper("callback").matches("either @").count(), 4);
        assert_eq!(wrapper("nested").matches("either @").count(), 2);
        assert!(wrapper("nested").contains("either @(m t_a)"));
        let host_body = output
            .lines()
            .find(|line| line.contains("__api__viaHost _pkg k_value ="))
            .expect("native host-calling body");
        assert_eq!(host_body.matches("either @").count(), 2, "{host_body}");
    }

    #[test]
    fn wide_polymorphic_sum_conversion_does_not_duplicate_arm_adapters() {
        let mut small_size = None;
        for arity in [4, 16, 32] {
            let mut arms = vec![". -> N"; arity - 1];
            arms.push("[A] A -> A");
            let sum = arms
                .iter()
                .map(|arm| format!("({arm})"))
                .collect::<Vec<_>>()
                .join(" | ");
            let output = render(&format!(
                "mod api; host type N; pub fn wide(value: {sum}) -> {sum} {{ value }}"
            ))
            .expect("render wide polymorphic boundary sum");
            let wrapper = output
                .lines()
                .find(|line| line.starts_with("export__api__wide _pkg"))
                .expect("wide wrapper");
            assert_eq!(wrapper.matches("either @").count(), 2 * (arity - 1));
            assert_eq!(wrapper.matches("Left @").count(), 2 * (arity - 1));
            assert_eq!(wrapper.matches("Right @").count(), 2 * (arity - 1));
            assert_eq!(wrapper.matches("\\ @t_a ->").count(), 2);
            assert_eq!(wrapper.matches("(arg0)").count(), 1);
            if let Some(bytes) = small_size {
                // Explicit tail type arguments repeat type text quadratically;
                // arm converters and constructor/eliminator nodes stay linear.
                assert!(wrapper.len() <= bytes * (arity / 4).pow(2));
            } else {
                small_size = Some(wrapper.len());
            }
        }
    }

    #[test]
    fn rank_n_pattern_normalization_preserves_source_type_equalities() {
        let package = routed_package(
            "mod api; host fn repeated[A](value: A & A & ([B] B -> B)) -> .; host fn outer_result[A](value: A & ([B] B -> A)) -> .;",
        );
        let names = HaskellNames::derive("FallbackProbe");
        let shapes = crate::backends::haskell::skin::HaskellShapes::new(&package, &names);

        let shape = |name: &str| {
            let declaration = package
                .modules()
                .flat_map(|(_, entry)| &entry.module.items)
                .find_map(|item| match item {
                    Item::HostFn(declaration) if declaration.name == name => Some(declaration),
                    _ => None,
                })
                .expect("host function declaration");
            let scope = declaration
                .params
                .iter()
                .filter_map(|param| match param {
                    HostFnParam::Type(param) => Some(param.clone()),
                    HostFnParam::Value(_) => None,
                })
                .collect::<Vec<_>>();
            let value = declaration
                .params
                .iter()
                .find_map(|param| match param {
                    HostFnParam::Value(param) => Some(&param.ty),
                    HostFnParam::Type(_) => None,
                })
                .expect("host function value parameter");
            let slots = Type::right_spine_product(value);
            rank_n_pattern_shape(&slots, &scope, Some("api"), &shapes, false)
                .expect("normalize rank-N pattern shape")
                .expect("test shape contains a rank-N slot")
        };

        let repeated = shape("repeated");
        assert_eq!(repeated.slots[0], repeated.slots[1]);

        let outer_result = shape("outer_result");
        assert!(
            outer_result.slots[1].contains(&outer_result.slots[0]),
            "{:?}",
            outer_result.slots
        );
    }

    #[test]
    fn rank_n_patterns_keep_canonical_domains_only_inside_opaque_arguments() {
        let package = routed_package(
            "mod api; host type N; host type Box[A]; host fn nested(value: Box[(. -> N) & ([A] A -> A)]) -> .;",
        );
        let names = HaskellNames::derive("FallbackProbe");
        let shapes = crate::backends::haskell::skin::HaskellShapes::new(&package, &names);
        let declaration = package
            .modules()
            .flat_map(|(_, entry)| &entry.module.items)
            .find_map(|item| match item {
                Item::HostFn(declaration) => Some(declaration),
                _ => None,
            })
            .expect("nested host function");
        let ty = declaration
            .params
            .iter()
            .find_map(|param| match param {
                HostFnParam::Value(param) => Some(&param.ty),
                _ => None,
            })
            .expect("host value parameter");
        let Type::Path { args, .. } = ty else {
            panic!("host Box application")
        };
        let slots = Type::right_spine_product(&args[0]);
        let native = rank_n_pattern_shape(&slots, &[], Some("api"), &shapes, true)
            .expect("opaque argument pattern")
            .expect("rank-N slot");
        let direct = rank_n_pattern_shape(&slots, &[], Some("api"), &shapes, false)
            .expect("direct boundary pattern")
            .expect("rank-N slot");
        assert!(native.slots[0].contains("() ->"), "{:?}", native.slots);
        assert!(!direct.slots[0].contains("() ->"), "{:?}", direct.slots);
        let nested = rank_n_pattern_shape(&[ty], &[], Some("api"), &shapes, false)
            .expect("nested opaque application")
            .expect("rank-N argument");
        assert!(nested.slots[0].contains("() ->"), "{:?}", nested.slots);
        let Type::Product { left, right, meta } = &args[0] else {
            panic!("compound argument")
        };
        let sum = Type::Sum {
            left: left.clone(),
            right: right.clone(),
            meta: meta.clone(),
        };
        for canonical in [false, true] {
            let shape = rank_n_pattern_shape(&[&sum], &[], Some("api"), &shapes, canonical)
                .expect("sum context")
                .expect("rank-N arm");
            assert_eq!(
                shape.slots[0].contains("() ->"),
                canonical,
                "{:?}",
                shape.slots
            );
        }
    }

    #[test]
    fn rank_n_pattern_normalization_expands_exact_boundary_representations() {
        let package = routed_package_files(&[
            (
                "api.kio",
                "mod api; pub type Id = [A] (A) -> A; pub type { Wrapped_id: [A] (A) -> A { pub mk; pub get; }; }; host fn alias_product(value: Id & ([A] (A) -> A)) -> .; host fn alias_sum(value: Id | ([A] (A) -> A)) -> .; host fn newtype_product(value: Wrapped_id & ([A] (A) -> A)) -> .; host fn newtype_sum(value: Wrapped_id | ([A] (A) -> A)) -> .;",
            ),
            (
                "decoy.kio",
                "mod decoy; type Id = .; type { Wrapped_id: . { mk; get; }; };",
            ),
        ]);
        let names = HaskellNames::derive("FallbackProbe");
        let shapes = crate::backends::haskell::skin::HaskellShapes::new(&package, &names);

        for function_name in [
            "alias_product",
            "alias_sum",
            "newtype_product",
            "newtype_sum",
        ] {
            let function = package
                .module("api")
                .expect("api module")
                .module
                .items
                .iter()
                .find_map(|item| match item {
                    Item::HostFn(function) if function.name == function_name => Some(function),
                    _ => None,
                })
                .expect("host function");
            let value = function
                .params
                .iter()
                .find_map(|param| match param {
                    HostFnParam::Value(param) => Some(&param.ty),
                    HostFnParam::Type(_) => None,
                })
                .expect("host function value parameter");
            let slots = if function_name.ends_with("product") {
                Type::right_spine_product(value)
            } else {
                Type::right_spine_sum(value)
            };
            let rendered = slots
                .iter()
                .map(|slot| {
                    let normalized =
                        super::normalize_rank_n_boundary_type(slot, &[], Some("api"), &shapes)
                            .expect("normalize exact boundary representation");
                    super::RankNPatternRenderer::new(&[], Some("api"), &shapes)
                        .render(&normalized, false)
                        .expect("render normalized boundary representation")
                })
                .collect::<Vec<_>>();
            assert_eq!(rendered[0], rendered[1], "{function_name}");
            assert_eq!(
                rendered[0],
                standard_hs("forall (rq0 :: %KIND%.Type). rp0 (rq0 -> rp0 rq0)"),
                "{function_name}"
            );
            rank_n_pattern_shape(&slots, &[], Some("api"), &shapes, false)
                .expect("normalize rank-N boundary shape")
                .expect("expanded alias or newtype contains forall");
        }
    }

    #[test]
    fn source_type_binders_do_not_collide_with_fixed_haskell_binders() {
        fn tokens(text: &str) -> Vec<&str> {
            text.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '\''))
                .filter(|token| !token.is_empty())
                .collect()
        }

        fn count_token(text: &str, expected: &str) -> usize {
            tokens(text)
                .into_iter()
                .filter(|token| *token == expected)
                .count()
        }

        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; pub type { Carrier[H][M]: H & M { pub mk; pub get; }; }; pub type { Packed[R] <Rp0>: R & Rp0 { mk; pub get; }; }; pub fn rank[Rq0](value: Rq0 & ([X] X -> X)) -> Rq0 & ([X] X -> X) { value }",
            )],
            "**;",
        );
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit binder-collision package");
        let nominals = module(
            &emitted.internal_modules,
            "FallbackProbe.Internal.Nominal.Modules.Api",
        );
        let carrier_decl = nominals
            .lines()
            .find(|line| line.starts_with("newtype Carrier "))
            .expect("generic carrier declaration");
        let (carrier_head, carrier_body) = carrier_decl
            .split_once(" = ")
            .expect("carrier declaration has a body");
        for fixed in ["h", "m"] {
            assert!(tokens(carrier_head).contains(&fixed), "{carrier_decl}");
        }
        for source in ["t_h", "t_m"] {
            assert!(tokens(carrier_head).contains(&source), "{carrier_decl}");
            assert!(tokens(carrier_body).contains(&source), "{carrier_decl}");
        }

        let existential_decl = nominals
            .lines()
            .find(|line| line.starts_with("data Packed "))
            .expect("existential carrier declaration");
        let (existential_head, existential_body) = existential_decl
            .split_once(" = ")
            .expect("existential declaration has a body");
        for fixed in ["h", "m"] {
            assert!(
                tokens(existential_head).contains(&fixed),
                "{existential_decl}"
            );
        }
        assert!(
            tokens(existential_head).contains(&"t_r"),
            "{existential_decl}"
        );
        assert!(
            tokens(existential_body).contains(&"t_r"),
            "{existential_decl}"
        );
        assert_eq!(
            count_token(existential_body, "t_rp0"),
            2,
            "the existential source binder must be declared and referenced unchanged: {existential_decl}"
        );
        let member = module(
            &emitted.member_modules,
            "FallbackProbe.Types.Modules.Api.Packed",
        );
        let projector_sig = signature(member, "get");
        assert!(
            projector_sig.contains("FallbackProbe.Modules.Api.Packed"),
            "{projector_sig}"
        );
        for binder in ["h", "m", "r", "t_r", "t_rp0"] {
            assert!(tokens(projector_sig).contains(&binder), "{projector_sig}");
        }
        assert!(count_token(projector_sig, "r") >= 2, "{projector_sig}");
        assert!(count_token(projector_sig, "t_r") >= 2, "{projector_sig}");
        assert!(count_token(projector_sig, "t_rp0") >= 2, "{projector_sig}");

        let names = HaskellNames::derive("FallbackProbe");
        let prepared =
            crate::backends::boundary_facade::PreparedBoundaryCallableSites::collect_live(&package)
                .expect("prepare binder-collision facade");
        let shapes = crate::backends::haskell::skin::HaskellShapes::new_with_prepared(
            &package, &names, &prepared,
        );
        let function = package
            .module("api")
            .expect("api module")
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::FnDef(function) if function.name == "rank" => Some(function),
                _ => None,
            })
            .expect("rank function");
        let scope = function
            .sig
            .params
            .iter()
            .filter_map(|param| match param {
                SignatureParam::Type(param) => Some(param.clone()),
                SignatureParam::Value(_) => None,
            })
            .collect::<Vec<_>>();
        let value = function
            .sig
            .params
            .iter()
            .find_map(|param| match param {
                SignatureParam::Value(param) => param.ty.as_ref(),
                SignatureParam::Type(_) => None,
            })
            .expect("rank value parameter type");
        let slots = Type::right_spine_product(value);
        let shape = rank_n_pattern_shape(&slots, &scope, Some("api"), &shapes, false)
            .expect("normalize rank-N product")
            .expect("rank product has a rank-N slot");
        assert_eq!(
            shape
                .binders
                .iter()
                .map(|binder| binder.name.as_str())
                .collect::<Vec<_>>(),
            ["rp0", "rp1"]
        );
        assert_eq!(shape.slots[0], "rp0");
        assert!(
            tokens(&shape.slots[1]).contains(&"rq0"),
            "{:?}",
            shape.slots
        );
        assert!(
            count_token(&shape.slots[1], "rq0") >= 3,
            "{:?}",
            shape.slots
        );

        let public = module(&emitted.public_modules, "FallbackProbe.Modules.Api");
        let wrapper_sig = signature(public, "rank");
        for binder in ["h", "m", "t_rq0"] {
            assert!(tokens(wrapper_sig).contains(&binder), "{wrapper_sig}");
        }
        assert!(count_token(wrapper_sig, "t_rq0") >= 2, "{wrapper_sig}");

        let view = module(
            &emitted.public_modules,
            "FallbackProbe.Interface.Views.Exports.Modules.Api.Rank",
        );
        let pattern_sig = signature(view, "pattern Result");
        for generated in ["rp0", "rp1", "rq0"] {
            assert!(tokens(pattern_sig).contains(&generated), "{pattern_sig}");
        }
    }

    #[test]
    fn scoped_higher_kinded_application_is_always_boundary_identity() {
        let package = routed_package_files(&[
            (
                "api.kio",
                "mod api; type { F[A]: A { mk; get; }; }; host fn keep[*F][A][B](value: F[A & B]) -> F[A & B];",
            ),
            ("decoy.kio", "mod decoy; type F[A] = A;"),
        ]);
        let names = HaskellNames::derive("FallbackProbe");
        let shapes = crate::backends::haskell::skin::HaskellShapes::new(&package, &names);
        let function = package
            .module("api")
            .expect("api module")
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::HostFn(function) if function.name == "keep" => Some(function),
                _ => None,
            })
            .expect("host function");
        let scope = function
            .params
            .iter()
            .filter_map(|param| match param {
                HostFnParam::Type(param) => Some(param.clone()),
                HostFnParam::Value(_) => None,
            })
            .collect::<Vec<_>>();
        let value = function
            .params
            .iter()
            .find_map(|param| match param {
                HostFnParam::Value(param) => Some(&param.ty),
                HostFnParam::Type(_) => None,
            })
            .expect("host function value parameter");

        assert!(shapes.is_passthrough_scoped_in(value, &scope, Some("api")));
        let rendered = shapes
            .boundary_haskell_type_scoped_in(value, &scope, Some("api"))
            .expect("render scoped HKT");
        assert_eq!(
            rendered, "t_f (t_a, t_b)",
            "scoped constructor was reinterpreted"
        );
    }

    #[test]
    fn native_renderer_publishes_the_structural_facade() {
        const PUBLIC_FACADE: &str = "\
            host fn exchange(value: (. & .) | .) -> (. & .) | .; \
            pub fn roundtrip(value: (. & .) | .) -> (. & .) | . { exchange(value) } \
            pub type { Pair: . & . { \
                pub mk; pub get; \
            }; };";

        let native_source = format!("mod api; {PUBLIC_FACADE}");
        let native_package =
            routed_package_files_with_bridge(&[("api.kio", &native_source)], "api;");
        let names = HaskellNames::derive("FallbackProbe");
        let native = render_package(&native_package).expect("native structural facade");
        let native_body = module_fn("api", "roundtrip");
        let native_signature = native
            .lines()
            .find(|line| line.starts_with(&format!("{native_body} ::")))
            .expect("native module-function signature");
        assert!(
            !native_signature.contains(&names.runtime_names.opaque),
            "{native_signature}"
        );

        for name in [
            host_field("api", "exchange"),
            export_wrapper("api", "roundtrip"),
            super::export_newtype_wrapper_name("api", "Pair", "mk"),
            super::export_newtype_wrapper_name("api", "Pair", "get"),
        ] {
            let signature = |output: &str| {
                let needle = format!("{name} ::");
                output
                    .lines()
                    .find_map(|line| line.find(&needle).map(|start| &line[start..]))
                    .unwrap_or_else(|| panic!("missing `{name}` signature"))
                    .to_owned()
            };
            assert!(!signature(&native).contains(&names.runtime_names.opaque));
        }
    }

    #[test]
    fn native_renderer_resolves_scoped_module_function_import() {
        let package = routed_package_files(&[
            (
                "api/internal.kio",
                "mod api/internal; pub(api) fn message() -> . { () }",
            ),
            (
                "api/main.kio",
                "mod api/main; import api/internal {fn message} pub fn run() -> . { message() }",
            ),
        ]);
        let rendered = render_package(&package).expect("native scoped import");
        let caller = module_fn("api/main", "run");
        let equation = rendered
            .lines()
            .find(|line| line.starts_with(&format!("{caller} _pkg")))
            .expect("the importing function's equation");
        let provider = module_fn("api/internal", "message");
        let importer = module_fn("api/main", "message");
        assert!(equation.contains(&provider), "{equation}");
        assert!(!equation.contains(&importer), "{equation}");
    }

    #[test]
    fn unrelated_declaration_cannot_rename_structural_facade_entries() {
        let render_view = |source: &str| {
            let package = routed_package_files_with_bridge(&[("api.kio", source)], "api;");
            let emitted = super::lower_package(&package, "FallbackProbe").expect("emit facade");
            module(
                &emitted.public_modules,
                "FallbackProbe.Interface.Views.Host.Modules.Api.Exchange",
            )
            .to_owned()
        };
        let boundary = "host fn exchange(value: . & .) -> . & .;";
        let with_unrelated = "host fn exchange(value: . & .) -> . & .; \
            type { Other[A]: A { mk; get; }; };";
        assert_eq!(
            render_view(&format!("mod api; {boundary}")),
            render_view(&format!("mod api; {with_unrelated}")),
        );
    }

    #[test]
    fn bottom_boundary_is_void_in_native_facade() {
        let native_source = "mod api; import __intrinsics__; host fn stop(value: .) -> !; host fn discard(value: !) -> .; host fn inspect(value: . & !) -> .; pub type { Never: ! { pub mk; pub get; }; }; pub fn stop_public(value: .) -> ! { stop(value) } pub fn discard_public(value: !) -> . { discard(value) } pub fn absurd_public(value: !) -> . { __absurd__[.]( value) }";
        let native_package =
            routed_package_files_with_bridge(&[("api.kio", native_source)], "api;");
        let native = render_package(&native_package).expect("native Bottom boundary");

        assert!(
            native.contains(&standard_hs(
                "import qualified \"base\" Data.Void as %VOID%\n"
            )),
            "{native}"
        );
        assert!(
            native.contains(&standard_hs(&format!(
                "{} :: m %VOID%.Void",
                host_field("api", "stop")
            ))),
            "{native}"
        );
        assert!(
            native.contains(&standard_hs(&format!(
                "{} :: %VOID%.Void -> m ()",
                host_field("api", "discard")
            ))),
            "{native}"
        );
        assert!(native.contains(&standard_hs("%VOID%.absurd")), "{native}");
        assert!(!native.contains("kio: bottom boundary reached"), "{native}");

        let without_bottom_package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; pub fn public_unit(value: .) -> . { value }",
            )],
            "api;",
        );
        let without_bottom = render_package(&without_bottom_package).expect("unit-only facade");
        assert!(without_bottom.contains(&standard_hs(
            "import qualified \"base\" Data.Void as %VOID%"
        )));
    }

    #[test]
    fn user_comptime_named_types_keep_lexical_identity() {
        let package = routed_package_files_with_bridge(
            &[(
                "api.kio",
                "mod api; pub type { Comptime_bool[A]: A { mk; get; }; }; pub type { Comptime_str: . { pub mk; pub get; }; }; pub fn keep_bool[A](value: Comptime_bool[A]) -> Comptime_bool[A] { value } pub fn keep_str(value: Comptime_str) -> Comptime_str { value } pub fn keep_binder[Comptime_bool](value: Comptime_bool) -> Comptime_bool { value }",
            )],
            "api;",
        );
        let emitted = super::lower_package(&package, "FallbackProbe").expect("emit Haskell");
        let nominal = module(
            &emitted.internal_modules,
            "FallbackProbe.Internal.Nominal.Modules.Api",
        );
        assert!(nominal.contains("\nnewtype ComptimeBool "), "{nominal}");
        let public = module(&emitted.public_modules, "FallbackProbe.Modules.Api");
        let generic = signature(public, "keepBool");
        assert!(
            generic.contains(&standard_hs("(t_a :: %KIND%.Type).")),
            "{generic}"
        );
        assert_eq!(
            generic.matches("OwnerTypes.ComptimeBool h m t_a").count(),
            2,
            "{generic}"
        );
        let transparent = signature(public, "keepStr");
        assert!(
            transparent.ends_with("Root.Package h m -> () -> m ()"),
            "{transparent}"
        );
        let binder = signature(public, "keepBinder");
        assert!(
            binder.contains(&standard_hs("(t_comptimeBoolN2 :: %KIND%.Type).")),
            "{binder}"
        );
        assert!(
            binder.ends_with("Root.Package h m -> t_comptimeBoolN2 -> m t_comptimeBoolN2"),
            "{binder}"
        );
    }

    #[test]
    fn native_emitter_errors_propagate_for_public_nominals() {
        for (surface, declaration) in [
            ("opaque", "pub type { Secret: . { mk; get; }; };"),
            (
                "constructor-only",
                "pub type { Input: . { pub mk; get; }; };",
            ),
            (
                "projector-only",
                "pub type { Output: . { mk; pub get; }; };",
            ),
        ] {
            // An invalid routed owner pins native emitter-error ownership.
            let source = format!("mod api; {declaration} fn native_error() -> . {{ () }}");
            let mut package = routed_package_files_with_bridge(&[("api.kio", &source)], "**;");
            inject_unknown_newtype_constructor(&mut package);
            let error = render_package(&package).expect_err("native emitter errors propagate");
            assert_eq!(
                error.message,
                "Haskell native body: unknown newtype carrier `api.MissingNativeErrorType`",
                "{surface}"
            );
        }
    }

    #[test]
    fn recursive_comptime_payload_keeps_its_structural_boundary() {
        let package = routed_package(
            "mod api; import __comptime__; pub rec type { Type_list: . | (__Type__ & Type_list) { pub mk; pub get; }; };",
        );
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit structural boundary");
        let output = &emitted.core_module.1;

        let constructor = member_export_boundary("api", "Type_list", "mk", BoundaryRoot::Arg(0));
        let projector = member_export_boundary("api", "Type_list", "get", BoundaryRoot::Ret);
        let constructor_alias = boundary_alias(&constructor);
        let projector_alias = boundary_alias(&projector);
        let constructor_product = constructor.nested(BoundaryStep::Slot(1));
        let projector_product = projector.nested(BoundaryStep::Slot(1));
        let constructor_product_alias = boundary_alias(&constructor_product);
        let projector_product_alias = boundary_alias(&projector_product);

        assert!(
            output.contains(&standard_hs(&format!(
                "type {constructor_alias} (h :: %KIND%.Type) (m :: %KIND%.Type -> %KIND%.Type) = FallbackProbeSum '[(), ({constructor_product_alias} h m)]"
            ))),
            "{output}"
        );
        assert!(
            output.contains(&standard_hs(&format!(
                "type {projector_alias} (h :: %KIND%.Type) (m :: %KIND%.Type -> %KIND%.Type) = FallbackProbeSum '[(), ({projector_product_alias} h m)]"
            ))),
            "{output}"
        );
        for product_alias in [&constructor_product_alias, &projector_product_alias] {
            assert!(
                output.contains(&standard_hs(&format!(
                    "type {product_alias} (h :: %KIND%.Type) (m :: %KIND%.Type -> %KIND%.Type) = FallbackProbeProduct '[%VOID%.Void,"
                ))),
                "{output}"
            );
        }
        let view = module(
            &emitted.public_modules,
            "FallbackProbe.Interface.Views.Members.Modules.Api.Type_list.Mk",
        );
        assert!(view.contains("pattern First __x = Left __x"), "{view}");
        assert!(view.contains("pattern Second __x = Right (__x)"), "{view}");
        assert!(view.contains("pattern Input'Field2 {"), "{view}");
    }

    #[test]
    fn transparent_newtype_payload_keeps_its_prepared_structural_boundaries() {
        let output = render(
            "mod api; pub type { Wrapped: . & (. | .) { pub mk; pub get; }; }; host fn nested(value: . & Wrapped) -> .;",
        )
        .expect("transparent nested payload has an exact Haskell facade");

        let root = BoundaryId::env("api", "nested", BoundaryRoot::Arg(1));
        let nested_sum = root.nested(BoundaryStep::Slot(1));
        let root_alias = boundary_alias(&root);
        let nested_sum_alias = boundary_alias(&nested_sum);

        assert!(
            output.contains(&standard_hs(&format!(
                "type {root_alias} (h :: %KIND%.Type) (m :: %KIND%.Type -> %KIND%.Type) = FallbackProbeProduct '[(), ({nested_sum_alias} h m)]"
            ))),
            "{output}"
        );
        assert!(
            output.contains(&standard_hs(&format!(
                "type {nested_sum_alias} (h :: %KIND%.Type) (m :: %KIND%.Type -> %KIND%.Type) = FallbackProbeSum '[(), ()]"
            ))),
            "{output}"
        );
        assert!(
            !output.contains(&standard_hs(&format!(
                "type {root_alias} (h :: %KIND%.Type) (m :: %KIND%.Type -> %KIND%.Type) = FallbackProbeProduct '[(), (FallbackProbeSum '[(), ()])]"
            ))),
            "the transparent payload Sum was inlined across its prepared boundary:\n{output}"
        );
    }

    #[test]
    fn native_host_record_resolves_bare_newtypes_in_the_declaring_module() {
        let sources = [
            (
                "left.kio",
                "mod left; pub type { Same: . { mk; get; }; }; pub host fn round(value: Same) -> Same; pub fn round_public(value: Same) -> Same { round(value) }",
            ),
            (
                "right.kio",
                "mod right; pub type { Same: (. & .) { mk; get; }; };",
            ),
            (
                "caller.kio",
                "mod caller; import left as l; import left {fn round} pub type { Same: (. & .) { mk; get; }; }; pub fn call(value: l.Same) -> l.Same { round(value) }",
            ),
        ];
        let package = routed_package_files_with_bridge(&sources, "caller; left; right;");
        let emitted = super::lower_package(&package, "FallbackProbe").expect("emit host contracts");
        let host = module(
            &emitted.owner_host_modules,
            "FallbackProbe.Host.Modules.Left",
        );
        let method = signature(host, "round");
        assert_eq!(
            method
                .matches("FallbackProbe.Modules.Left.Same h m")
                .count(),
            2,
            "{method}"
        );
        assert!(!method.contains("FallbackProbe.Modules.Right"), "{method}");
        assert!(!method.contains("FallbackProbe.Modules.Caller"), "{method}");
    }

    #[test]
    fn rank_n_structural_export_keeps_parameterized_boundary_aliases() {
        let output = render(
            "mod api; pub fn keep(value: [A] (A & .) -> (A & .)) -> [A] (A & .) -> (A & .) { value }",
        )
        .expect("render rank-N structural export");
        let wrapper = export_wrapper("api", "keep");
        let signature = output
            .lines()
            .find(|line| line.starts_with(&format!("{wrapper} ::")))
            .expect("export signature");

        let callback_arg = export_boundary("api", "keep", BoundaryRoot::Arg(0))
            .nested(BoundaryStep::CallbackArg(0));
        let input_callback_ret =
            export_boundary("api", "keep", BoundaryRoot::Arg(0)).nested(BoundaryStep::CallbackRet);
        let output_callback_ret =
            export_boundary("api", "keep", BoundaryRoot::Ret).nested(BoundaryStep::CallbackRet);

        assert!(!signature.contains(&boundary_alias(&callback_arg)));
        assert!(signature.contains(&boundary_alias(&input_callback_ret)));
        assert!(signature.contains(&boundary_alias(&output_callback_ret)));
    }

    #[test]
    fn sum_patterns_use_the_assigned_three_step_keys() {
        let package = routed_package(
            "mod api; pub type { Same: . { mk; get; }; }; pub fn keep(value: Same | Same | .) -> Same | Same | . { value }",
        );
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit repeated sum slots");
        let view = module(
            &emitted.public_modules,
            "FallbackProbe.Interface.Views.Exports.Modules.Api.Keep",
        );
        for (pattern, arm) in [
            ("Input'IsSame", "Left __x"),
            ("Input'IsAt'api'Same", "Right (Left __x)"),
            ("Input'Third", "Right (Right (__x))"),
        ] {
            assert!(
                view.contains(&format!("pattern {pattern} __x = {arm}")),
                "{view}"
            );
        }
        assert!(
            view.contains("{-# COMPLETE Input'IsSame, Input'IsAt'api'Same, Input'Third #-}"),
            "{view}"
        );
    }

    #[test]
    fn polymorphic_function_newtype_uses_the_shared_nominal_head() {
        let package = routed_package_files(&[
            (
                "types.kio",
                "mod types; pub type { Box[A]: A { mk; get; }; }; pub type { Functor[*F]: [A][B] ((A -> B) & F[A]) -> F[B] { mk; get; }; };",
            ),
            (
                "api.kio",
                "mod api; import types {type Box; type Functor} pub fn keep(value: Functor[Box]) -> Functor[Box] { value }",
            ),
        ]);
        let emitted =
            super::lower_package(&package, "FallbackProbe").expect("emit polymorphic newtype");
        let facade = module(&emitted.public_modules, "FallbackProbe.Modules.Api");
        let callable = signature(facade, "keep");
        assert_eq!(
            callable
                .matches("FallbackProbe.Modules.Types.Functor")
                .count(),
            2,
            "{callable}"
        );
        assert_eq!(
            callable.matches("FallbackProbe.Modules.Types.Box").count(),
            2,
            "{callable}"
        );
        let owner = module(&emitted.public_modules, "FallbackProbe.Modules.Types");
        assert!(header(owner).contains("OwnerTypes.Functor"), "{owner}");
        assert!(!header(owner).contains("Functor(..)"), "{owner}");
        assert!(
            !emitted
                .public_modules
                .iter()
                .any(|(name, _)| name.ends_with("Views.Exports.Modules.Api.Keep"))
        );
    }

    #[test]
    fn polymorphic_function_newtype_members_preserve_product_parameters() {
        let output =
            render("mod api; pub type { Pick_first: [A] (A & A) -> A { pub mk; pub get; }; };")
                .expect("render polymorphic function newtype members");
        let grouped = standard_hs("forall (t_a :: %KIND%.Type). m ((t_a, t_a) -> m t_a)");

        for wrapper in [
            newtype_export_wrapper("api", "Pick_first", "mk"),
            newtype_export_wrapper("api", "Pick_first", "get"),
        ] {
            let signature = output
                .lines()
                .find(|line| line.starts_with(&format!("{wrapper} ::")))
                .unwrap_or_else(|| panic!("missing `{wrapper}` signature"));
            assert_eq!(signature.matches(&grouped).count(), 2, "{signature}");
        }
    }
}

/// Render the `<Handle> h m` handle: owns the host record for the package's
/// lifetime. Module fns and exports are reached as top-level functions
/// taking the package.
fn render_package_handle(names: &HaskellNames) -> String {
    let (handle, host_ty) = (&names.handle, &names.host_ty);
    let kind = &names.standard_names.data_kind;
    format!(
        "newtype {handle} (h :: {kind}.Type) (m :: {kind}.Type -> {kind}.Type) = {handle}\n\
         \x20 {{ pkgHost :: {host_ty} h m\n\
         \x20 }}\n"
    )
}

/// Wrap the captured host functions in the private package handle.
fn render_create_package(names: &HaskellNames) -> String {
    let (handle, host_ty, factory, host_types) = (
        &names.handle,
        &names.host_ty,
        &names.factory,
        &names.host_types_ty,
    );
    format!(
        "-- {factory} instantiates the package against a host record.
{factory} :: forall h m. ({host_types} h, Monad m) => {host_ty} h m -> {handle} h m
{factory} h = {handle} {{ pkgHost = h }}
"
    )
}

/// The injective Haskell value name for module fn `leaf` in `module_key`.
pub(super) fn module_fn_name(module_key: &str, leaf: &str) -> String {
    HaskellName::ModuleFn(ModuleItemId::new(module_key, leaf)).render()
}

/// The injective Haskell `Host` record field for a source host function.
pub(super) fn host_field_name(module_path: &str, leaf: &str) -> String {
    HaskellName::HostField(ModuleItemId::new(module_path, leaf)).render()
}

pub(super) fn export_wrapper_name(module_key: &str, leaf: &str) -> String {
    HaskellName::ExportWrapper(ItemId::item(module_key, leaf)).render()
}

pub(super) fn export_newtype_wrapper_name(module_key: &str, newtype: &str, member: &str) -> String {
    HaskellName::ExportWrapper(ItemId::newtype_member(module_key, newtype, member)).render()
}

/// Parenthesize a Haskell type when it appears as a function-argument
/// position (`a -> b` needs parens there, an atom does not).
fn fn_arg_paren(ty: &str) -> String {
    ty_arg_paren(ty)
}

/// Parenthesize a Haskell type for an application/argument position: wrap
/// if it contains a top-level space or arrow and is not already
/// parenthesized.
fn ty_arg_paren(ty: &str) -> String {
    let t = ty.trim();
    if needs_type_parens(t) {
        format!("({t})")
    } else {
        t.to_owned()
    }
}

/// True when a rendered Haskell type needs parentheses in an argument
/// position — it has a top-level space (application or arrow) and is not
/// already a single parenthesized / bracketed group.
fn needs_type_parens(t: &str) -> bool {
    if !t.contains(' ') {
        return false;
    }
    // Already a single wrapped group?
    if (t.starts_with('(') && balanced_wrap(t, '(', ')'))
        || (t.starts_with('[') && balanced_wrap(t, '[', ']'))
    {
        return false;
    }
    true
}

/// True when `t` is a single balanced wrap by `open`/`close` (the outer
/// pair encloses everything).
fn balanced_wrap(t: &str, open: char, close: char) -> bool {
    if !t.starts_with(open) || !t.ends_with(close) {
        return false;
    }
    let mut depth = 0i32;
    for (i, c) in t.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 && i + close.len_utf8() != t.len() {
                return false;
            }
        }
    }
    depth == 0
}

// =========================================================================
// FFI boundary aliases and flat structural patterns.
// =========================================================================

/// The rendered FFI boundary aliases plus the names to add to the module
/// export list.
struct FfiAliases {
    mentions_retired_type: bool,
    has_sum_patterns: bool,
    result_pattern: Option<(String, usize)>,
    /// The `type` / `pattern` synonym declarations.
    decls: String,
    /// The export-list entries (a bare type-synonym name, or a
    /// `pattern <Name>` entry for a pattern synonym).
    exported_names: Vec<String>,
    /// A view module is published only when it contains a pattern.
    has_pattern_synonyms: bool,
}

/// Emit private structural synonyms referenced by core and the owner modules.
fn render_core_aliases(
    facade: &HaskellFacadeCatalog,
    shapes: &super::skin::HaskellShapes<'_>,
) -> Result<FfiAliases, EmitError> {
    let mut acc = AliasAcc::default();
    for site in facade.sites() {
        let entry = site.entry();
        acc.retained_site = !entry.is_live();
        let module_path = site.id().module_segments().join("/");
        let module = Some(module_path.as_str());
        let mut scope = Vec::new();
        for stage in entry.stages() {
            match stage {
                HaskellCallableHeadStage::Type(param) => {
                    scope = super::skin::extend_type_scope(&scope, param);
                }
                HaskellCallableHeadStage::Value {
                    slots,
                    grouped_domains,
                    ..
                } => {
                    for slot in slots.iter().chain(grouped_domains) {
                        emit_ffi_slot_aliases(
                            slot.boundary(),
                            slot.ty(),
                            &scope,
                            module,
                            shapes,
                            facade,
                            &mut acc,
                        )?;
                    }
                }
            }
        }
        emit_ffi_slot_aliases(
            entry.returned().boundary(),
            entry.returned().ty(),
            &scope,
            module,
            shapes,
            facade,
            &mut acc,
        )?;
    }

    Ok(acc.finish())
}

/// Render one declaration's views from the same exact prepared slots as Core.
fn render_ffi_site_views(
    site: &super::facade::HaskellFacadeSite,
    facade: &HaskellFacadeCatalog,
    shapes: &super::skin::HaskellShapes<'_>,
) -> Result<FfiAliases, EmitError> {
    let mut acc = AliasAcc {
        view: Some(super::views::ViewNames::for_site(site, facade)),
        ..AliasAcc::default()
    };
    let module_path = site.id().module_segments().join("/");
    let mut scope = Vec::new();
    for stage in site.entry().stages() {
        match stage {
            HaskellCallableHeadStage::Type(param) => {
                scope = super::skin::extend_type_scope(&scope, param);
            }
            HaskellCallableHeadStage::Value {
                slots,
                grouped_domains,
                ..
            } => {
                for slot in slots.iter().chain(grouped_domains) {
                    emit_ffi_slot_aliases(
                        slot.boundary(),
                        slot.ty(),
                        &scope,
                        Some(&module_path),
                        shapes,
                        facade,
                        &mut acc,
                    )?;
                }
            }
        }
    }
    let returned = site.entry().returned();
    emit_ffi_slot_aliases(
        returned.boundary(),
        returned.ty(),
        &scope,
        Some(&module_path),
        shapes,
        facade,
        &mut acc,
    )?;
    Ok(acc.finish())
}

/// The role root is supplied by the package's public-name allocation.
pub(super) fn view_module_name(
    role_root: &str,
    package_name: &str,
    site: &crate::backends::boundary_facade::BoundaryFacadeSiteId,
) -> String {
    let owner = site.module_segments().join("/");
    let suffix = super::layout::owner_suffix(package_name, &owner).join(".");
    match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name } => format!(
            "{role_root}.Host.{suffix}.{}",
            super::layout::module_segment(name)
        ),
        BoundaryFacadeSiteOwner::ExportedFunction { name } => format!(
            "{role_root}.Exports.{suffix}.{}",
            super::layout::module_segment(name)
        ),
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
        | BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => format!(
            "{role_root}.Members.{suffix}.{}.{}",
            super::layout::type_module_segment(newtype),
            super::layout::module_segment(member)
        ),
    }
}

fn render_view_module(
    module: &str,
    names: &HaskellNames,
    ffi: FfiAliases,
    origin: BoundaryFacadeSupportOrigin,
) -> String {
    let mut out = String::from("-- Generated by Kio — do not edit by hand.\n");
    for pragma in [
        "DataKinds",
        "ExplicitForAll",
        "ExplicitNamespaces",
        "GADTs",
        "ImpredicativeTypes",
        "KindSignatures",
        "PackageImports",
        "PatternSynonyms",
        "PolyKinds",
        "RankNTypes",
        "ScopedTypeVariables",
        "TypeApplications",
        "TypeFamilies",
        "TypeOperators",
        "ViewPatterns",
    ] {
        out.push_str(&format!("{{-# LANGUAGE {pragma} #-}}\n"));
    }
    let notice = origin
        .removed_at_version()
        .map_or_else(String::new, |version| {
            format!(" {{-# DEPRECATED \"views for method removed at signature v{version}\" #-}}")
        });
    out.push_str(&format!(
        "module {module}{notice}\n  ( {}\n  ) where\n",
        ffi.exported_names.join("\n  , ")
    ));
    out.push_str(&format!(
        "import qualified {} as Core\n",
        names.fixed_module("core", "Internal.Core")
    ));
    let referenced = referenced_modules(&ffi.decls);
    if ffi.has_sum_patterns && referenced.contains(names.standard_names.prelude.as_str()) {
        out.push_str("import \"base\" Prelude\n");
    }
    for (package, name, alias) in names.standard_names.imports() {
        if referenced.contains(alias) {
            out.push_str(&format!(
                "import qualified \"{package}\" {name} as {alias}\n"
            ));
        }
    }
    out.push('\n');
    out.push_str(&ffi.decls);
    finalize_hs_file(out)
}

/// Accumulator for the alias walk. Claims are keyed by typed semantic
/// identity; rendered strings never decide whether two declarations dedupe.
#[derive(Default)]
struct AliasAcc {
    retained_site: bool,
    mentions_retired_type: bool,
    has_sum_patterns: bool,
    result_pattern: Option<(String, usize)>,
    decls: String,
    exported_names: Vec<String>,
    claims: NameClaims,
    has_pattern_synonyms: bool,
    /// Optional declaration-local presentation; typed identities stay the same.
    view: Option<super::views::ViewNames>,
}

impl AliasAcc {
    fn finish(self) -> FfiAliases {
        FfiAliases {
            mentions_retired_type: self.mentions_retired_type,
            has_sum_patterns: self.has_sum_patterns,
            result_pattern: self.result_pattern,
            decls: self.decls,
            exported_names: self.exported_names,
            has_pattern_synonyms: self.has_pattern_synonyms,
        }
    }
}

/// Emit the alias(es) for one boundary slot of stable identity `boundary`
/// carrying type `ty`. See [`render_core_aliases`] for the per-shape rules.
fn emit_ffi_slot_aliases(
    boundary: &BoundaryId,
    ty: &Type<Routed>,
    scope: &[crate::ast::TypeParam],
    module: Option<&str>,
    shapes: &super::skin::HaskellShapes<'_>,
    facade: &HaskellFacadeCatalog,
    acc: &mut AliasAcc,
) -> Result<(), EmitError> {
    if let Type::Path { args, .. } = ty {
        for (index, arg) in args.iter().enumerate() {
            emit_ffi_slot_aliases(
                &boundary.nested(BoundaryStep::App(
                    index.try_into().expect("type argument index fits u32"),
                )),
                arg,
                scope,
                module,
                shapes,
                facade,
                acc,
            )?;
        }
    }
    if let Type::Path { segments, .. } = ty
        && let [name] = segments.as_slice()
        && scope.iter().any(|param| param.name == name.as_str())
    {
        return Ok(());
    }
    if let Type::Forall { param, body, .. } = ty {
        let nested = super::skin::extend_type_scope(scope, param);
        return emit_ffi_slot_aliases(boundary, body, &nested, module, shapes, facade, acc);
    }
    if shapes.is_passthrough_scoped_in(ty, scope, module) {
        return Ok(());
    }
    if matches!(ty, Type::Path { .. })
        && let Some((body, owner)) = shapes.boundary_path_expansion_in(ty, scope, module)
    {
        return emit_ffi_slot_aliases(boundary, &body, scope, Some(&owner), shapes, facade, acc);
    }
    match ty {
        Type::Product { .. } => {
            let occurrence = facade
                .structural_occurrence(
                    boundary,
                    crate::backends::boundary_facade::FacadeKind::Product,
                )
                .expect("a prepared Haskell product carries its exact occurrence");
            let source_owned = acc.view.is_some()
                && facade.row_uses.contains_key(boundary)
                && rows::has_owner_pattern(occurrence, boundary, scope, module, shapes)?;
            if !source_owned {
                emit_compound_type_alias(
                    boundary, ty, occurrence, scope, module, shapes, facade, acc,
                )?;
            }
            // Callback-domain slots are the same already-visited semantic
            // callback arguments, not a second recursive shape traversal.
            if !matches!(
                boundary.tail.last(),
                Some(BoundaryStep::CallbackDomain | BoundaryStep::HeadDomain)
            ) {
                for slot in occurrence.slots() {
                    emit_ffi_slot_aliases(
                        slot.boundary(),
                        slot.ty(),
                        scope,
                        module,
                        shapes,
                        facade,
                        acc,
                    )?;
                }
            }
            let Some(view) = acc.view.as_ref().filter(|_| !source_owned) else {
                return Ok(());
            };
            let keys = occurrence.keys();
            let pattern_id = PatternId::Product(boundary.clone());
            let pattern_name = HaskellName::ProductPattern(boundary.clone());
            let pat = view.site(boundary);
            if boundary.root == super::naming::BoundaryRoot::Ret && boundary.tail.is_empty() {
                acc.result_pattern = Some((pat.clone(), keys.len()));
            }
            let selectors = keys
                .iter()
                .enumerate()
                .map(|(index, key)| HaskellName::ProductSelector {
                    boundary: boundary.clone(),
                    key: key.clone(),
                    index: index.try_into().expect("product selector index fits u32"),
                })
                .collect::<Vec<_>>();
            let rendered_selectors = keys
                .iter()
                .map(|key| view.selector(boundary, key))
                .collect::<Vec<_>>();
            let product_slots = occurrence
                .slots()
                .iter()
                .map(|slot| slot.ty())
                .collect::<Vec<_>>();
            let (decl, helpers) = if let Some(shape) = rank_n_pattern_shape(
                &product_slots,
                scope,
                module,
                shapes,
                boundary
                    .tail
                    .iter()
                    .any(|step| matches!(step, BoundaryStep::App(_))),
            )? {
                render_rank_n_product_pattern(
                    &pattern_id,
                    &pat,
                    &rendered_selectors,
                    &shape,
                    shapes.structural_names(),
                    shapes.standard_names(),
                )
            } else {
                (
                    ordinary_product_pattern(&pat, &rendered_selectors),
                    Vec::new(),
                )
            };
            let complete = format!("{{-# COMPLETE {pat} #-}}\n");
            let payload = format!("{decl}{complete}");
            if acc.claims.claim(pattern_name, &pat, &payload) {
                for (selector, rendered) in selectors.into_iter().zip(&rendered_selectors) {
                    assert!(acc.claims.claim(selector, rendered, &payload));
                }
                for helper in helpers {
                    let rendered = shapes.structural_names().render(&helper);
                    assert!(acc.claims.claim(helper, &rendered, &payload));
                }
                acc.decls.push_str(&payload);
                acc.exported_names.push(format!("pattern {pat}"));
                acc.exported_names.extend(rendered_selectors);
                acc.has_pattern_synonyms = true;
            }
        }
        Type::Sum { .. } => {
            let occurrence = facade
                .structural_occurrence(boundary, crate::backends::boundary_facade::FacadeKind::Sum)
                .expect("a prepared Haskell sum carries its exact occurrence");
            emit_compound_type_alias(boundary, ty, occurrence, scope, module, shapes, facade, acc)?;
            for slot in occurrence.slots() {
                emit_ffi_slot_aliases(
                    slot.boundary(),
                    slot.ty(),
                    scope,
                    module,
                    shapes,
                    facade,
                    acc,
                )?;
            }
            let Some(view) = acc.view.as_ref() else {
                return Ok(());
            };
            let keys = occurrence.keys();
            let sum_slots = occurrence
                .slots()
                .iter()
                .map(|slot| slot.ty())
                .collect::<Vec<_>>();
            let rank_n_shape = rank_n_pattern_shape(
                &sum_slots,
                scope,
                module,
                shapes,
                boundary
                    .tail
                    .iter()
                    .any(|step| matches!(step, BoundaryStep::App(_))),
            )?;
            let mut complete = Vec::with_capacity(keys.len());
            for (k, key) in keys.iter().enumerate() {
                let pattern = SumPatternId {
                    boundary: boundary.clone(),
                    key: key.clone(),
                    index: k.try_into().expect("sum arm index fits u32"),
                };
                let pattern_name = HaskellName::SumPattern(pattern.clone());
                let pat = view.sum_pattern(boundary, key);
                let (decl, helpers) = if let Some(shape) = &rank_n_shape {
                    render_rank_n_sum_pattern(
                        &pattern,
                        &pat,
                        k,
                        shape,
                        shapes.structural_names(),
                        shapes.standard_names(),
                    )
                } else {
                    let (variables, forall) = inferred_pattern_variables(keys.len());
                    let raw = raw_sum_type(&variables, shapes.standard_names());
                    (
                        format!(
                            "pattern {pat} :: {forall}{} -> {raw}\npattern {pat} __x = {}\n",
                            variables[k],
                            nested_sum_pattern(k, keys.len(), "__x"),
                        ),
                        Vec::new(),
                    )
                };
                if acc.claims.claim(pattern_name, &pat, &decl) {
                    for helper in helpers {
                        let rendered = shapes.structural_names().render(&helper);
                        assert!(acc.claims.claim(helper, &rendered, &decl));
                    }
                    acc.decls.push_str(&decl);
                    acc.exported_names.push(format!("pattern {pat}"));
                    acc.has_pattern_synonyms = true;
                }
                complete.push(pat);
            }
            if !complete.is_empty() {
                acc.has_sum_patterns = true;
                acc.decls
                    .push_str(&format!("{{-# COMPLETE {} #-}}\n", complete.join(", ")));
            }
        }
        Type::Function {
            param,
            ret,
            abi_arity,
            ..
        } => {
            let layout = facade.function_layout(boundary).unwrap_or_else(|| {
                unreachable!(
                    "an exact Haskell function alias has no prepared execution layout: {boundary:?}"
                )
            });
            assert_eq!(
                layout.facade_slot_count(),
                *abi_arity,
                "the realized Haskell function type preserves every prepared facade slot"
            );
            for (j, p) in Type::right_spine_take(param, *abi_arity).iter().enumerate() {
                emit_ffi_slot_aliases(
                    &boundary.nested(BoundaryStep::CallbackArg(
                        j.try_into().expect("callback argument index fits u32"),
                    )),
                    p,
                    scope,
                    module,
                    shapes,
                    facade,
                    acc,
                )?;
            }
            let domain = boundary.nested(BoundaryStep::CallbackDomain);
            if facade
                .structural_occurrence(
                    &domain,
                    crate::backends::boundary_facade::FacadeKind::Product,
                )
                .is_some()
            {
                emit_ffi_slot_aliases(&domain, param, scope, module, shapes, facade, acc)?;
            }
            emit_ffi_slot_aliases(
                &boundary.nested(BoundaryStep::CallbackRet),
                ret,
                scope,
                module,
                shapes,
                facade,
                acc,
            )?;
        }
        Type::Forall { .. } => unreachable!("forall handled before the passthrough check"),
        Type::Path { .. } => {}
        _ => {}
    }
    Ok(())
}

/// Emit the stable alias for a compound slot, deduped by alias name, and add
/// the bare alias name to the export list.
#[allow(clippy::too_many_arguments)]
fn emit_compound_type_alias(
    boundary: &BoundaryId,
    ty: &Type<Routed>,
    occurrence: &HaskellStructuralOccurrence,
    scope: &[crate::ast::TypeParam],
    module: Option<&str>,
    shapes: &super::skin::HaskellShapes<'_>,
    facade: &HaskellFacadeCatalog,
    acc: &mut AliasAcc,
) -> Result<(), EmitError> {
    let name = HaskellName::BoundaryAlias(boundary.clone());
    let core_alias = shapes.structural_names().render(&name);
    let alias = acc
        .view
        .as_ref()
        .map_or_else(|| core_alias.clone(), |view| view.site(boundary));
    let binders = shapes.scoped_binders(ty, scope);
    let binder_decls = binders
        .iter()
        .map(|param| {
            format!(
                " {}",
                super::skin::kinded_haskell_binder(param, shapes.standard_names())
            )
        })
        .collect::<String>();
    let family = match occurrence.kind() {
        crate::backends::boundary_facade::FacadeKind::Product => {
            shapes.structural_names().product_family()
        }
        crate::backends::boundary_facade::FacadeKind::Sum => shapes.structural_names().sum_family(),
    };
    let slots = occurrence
        .slots()
        .iter()
        .map(|slot| {
            shapes
                .boundary_alias_haskell_type_in(facade, slot.boundary(), slot.ty(), scope, module)
                .map(|ty| ty_arg_paren(&ty))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let structural = format!("{family} '[{}]", slots.join(", "));
    let kind = &shapes.standard_names().data_kind;
    let value = if acc.view.is_some() {
        let args = binders
            .iter()
            .map(|param| format!(" {}", super::skin::haskell_type_var(&param.name)))
            .collect::<String>();
        format!("Core.{core_alias} h m{args}")
    } else {
        structural
    };
    let declaration = format!(
        "type {alias} (h :: {kind}.Type) (m :: {kind}.Type -> {kind}.Type){binder_decls} = {value}\n"
    );
    if acc.claims.claim(name, &alias, &declaration) {
        if acc.retained_site && !acc.mentions_retired_type {
            acc.mentions_retired_type = shapes.mentions_retired_type(ty);
        }
        acc.decls.push_str(&declaration);
        acc.exported_names.push(alias);
    }
    Ok(())
}

// GHC infers one independent field type per slot. Retain its inferred
// binder visibility so a signature adds no visible type applications.
fn inferred_pattern_variables(width: usize) -> (Vec<String>, String) {
    let variables = (1..=width).map(|i| format!("a{i}")).collect::<Vec<_>>();
    let binders = variables
        .iter()
        .map(|var| format!("{{{var}}}"))
        .collect::<Vec<_>>()
        .join(" ");
    (variables, format!("forall {binders}. "))
}

fn ordinary_product_pattern(name: &str, fields: &[String]) -> String {
    let (variables, forall) = inferred_pattern_variables(fields.len());
    format!(
        "pattern {name} :: {forall}{} -> {}\npattern {name} {{ {} }} = {}\n",
        variables.join(" -> "),
        raw_product_type(&variables),
        fields.join(", "),
        nested_product_pattern(fields)
    )
}

fn nested_product_pattern(fields: &[String]) -> String {
    match fields {
        [] => "()".to_owned(),
        [only] => only.clone(),
        [head, rest @ ..] => format!("({head}, {})", nested_product_pattern(rest)),
    }
}

fn nested_sum_pattern(index: usize, arity: usize, payload: &str) -> String {
    let mut pattern = if index + 1 == arity {
        payload.to_owned()
    } else {
        format!("Left {payload}")
    };
    for _ in 0..index {
        pattern = format!("Right ({pattern})");
    }
    pattern
}

pub(super) fn type_contains_forall(ty: &Type<Routed>) -> bool {
    type_contains(ty, &|node| matches!(node, Type::Forall { .. }))
}

pub(super) fn type_contains(ty: &Type<Routed>, predicate: &impl Fn(&Type<Routed>) -> bool) -> bool {
    if predicate(ty) {
        return true;
    }
    match ty {
        Type::Forall { body, .. } => type_contains(body, predicate),
        Type::Path { args, .. } => args.iter().any(|arg| type_contains(arg, predicate)),
        Type::Function { param, ret, .. }
        | Type::Product {
            left: param,
            right: ret,
            ..
        }
        | Type::Sum {
            left: param,
            right: ret,
            ..
        } => type_contains(param, predicate) || type_contains(ret, predicate),
        Type::Unit { .. } | Type::Bottom { .. } => false,
        Type::Infer { ext, .. } => match *ext {},
        Type::Goal { ext, .. } => match *ext {},
    }
}

fn normalize_rank_n_boundary_type(
    ty: &Type<Routed>,
    scope: &[TypeParam],
    module: Option<&str>,
    shapes: &super::skin::HaskellShapes<'_>,
) -> Result<Type<Routed>, EmitError> {
    match ty {
        Type::Path {
            segments,
            args,
            meta,
        } => {
            let normalized_args = args
                .iter()
                .map(|arg| normalize_rank_n_boundary_type(arg, scope, module, shapes))
                .collect::<Result<Vec<_>, _>>()?;
            let normalized = Type::Path {
                segments: segments.clone(),
                args: normalized_args,
                meta: meta.clone(),
            };
            let scoped = matches!(segments.as_slice(), [name]
                if scope.iter().rev().any(|param| param.name == name.as_str()));
            if !scoped
                && let Some((body, owner)) =
                    shapes.boundary_path_expansion_in(&normalized, scope, module)
            {
                return normalize_rank_n_boundary_type(&body, scope, Some(&owner), shapes);
            }
            Ok(normalized)
        }
        Type::Unit { meta } => Ok(Type::Unit { meta: meta.clone() }),
        Type::Bottom { meta } => Ok(Type::Bottom { meta: meta.clone() }),
        Type::Function {
            param,
            ret,
            meta,
            abi_arity,
            caps,
        } => Ok(Type::Function {
            param: Box::new(normalize_rank_n_boundary_type(
                param, scope, module, shapes,
            )?),
            ret: Box::new(normalize_rank_n_boundary_type(ret, scope, module, shapes)?),
            meta: meta.clone(),
            abi_arity: *abi_arity,
            caps: caps.clone(),
        }),
        Type::Product { left, right, meta } => Ok(Type::Product {
            left: Box::new(normalize_rank_n_boundary_type(left, scope, module, shapes)?),
            right: Box::new(normalize_rank_n_boundary_type(
                right, scope, module, shapes,
            )?),
            meta: meta.clone(),
        }),
        Type::Sum { left, right, meta } => Ok(Type::Sum {
            left: Box::new(normalize_rank_n_boundary_type(left, scope, module, shapes)?),
            right: Box::new(normalize_rank_n_boundary_type(
                right, scope, module, shapes,
            )?),
            meta: meta.clone(),
        }),
        Type::Forall { param, body, meta } => {
            let nested = super::skin::extend_type_scope(scope, param);
            Ok(Type::Forall {
                param: param.clone(),
                body: Box::new(normalize_rank_n_boundary_type(
                    body, &nested, module, shapes,
                )?),
                meta: meta.clone(),
            })
        }
        Type::Infer { ext, .. } => match *ext {},
        Type::Goal { ext, .. } => match *ext {},
    }
}

struct RankNPatternBinder {
    name: String,
    kind: Kind,
}

struct RankNPatternShape {
    slots: Vec<String>,
    binders: Vec<RankNPatternBinder>,
}

struct RankNPatternRenderer<'a, 'p> {
    scope: &'a [TypeParam],
    module: Option<&'a str>,
    shapes: &'a super::skin::HaskellShapes<'p>,
    local_binders: Vec<(String, String)>,
    representation_heads: BTreeMap<String, usize>,
    binders: Vec<RankNPatternBinder>,
    forall_depth: usize,
}

impl<'a, 'p> RankNPatternRenderer<'a, 'p> {
    fn new(
        scope: &'a [TypeParam],
        module: Option<&'a str>,
        shapes: &'a super::skin::HaskellShapes<'p>,
    ) -> Self {
        Self {
            scope,
            module,
            shapes,
            local_binders: Vec::new(),
            representation_heads: BTreeMap::new(),
            binders: Vec::new(),
            forall_depth: 0,
        }
    }

    fn representation_head(&mut self, key: String, kind: Kind) -> Result<String, EmitError> {
        if let Some(index) = self.representation_heads.get(&key).copied() {
            let binder = &self.binders[index];
            if binder.kind != kind {
                return Err(EmitError::unsupported(format!(
                    "Haskell boundary pattern head `{key}` was observed at incompatible kinds {} and {kind}",
                    binder.kind
                )));
            }
            return Ok(binder.name.clone());
        }
        let name = format!("rp{}", self.binders.len());
        let index = self.binders.len();
        self.binders.push(RankNPatternBinder {
            name: name.clone(),
            kind,
        });
        self.representation_heads.insert(key, index);
        Ok(name)
    }

    fn render(&mut self, ty: &Type<Routed>, canonical: bool) -> Result<String, EmitError> {
        match ty {
            Type::Path { segments, args, .. } => {
                let local = if let [name] = segments.as_slice() {
                    self.local_binders
                        .iter()
                        .rev()
                        .find(|(source, _)| source == name.as_str())
                        .map(|(_, rendered)| rendered.clone())
                } else {
                    None
                };
                let mut rendered = if let Some(local) = local {
                    local
                } else {
                    let (key, kind) = if let [name] = segments.as_slice()
                        && self
                            .scope
                            .iter()
                            .rev()
                            .any(|param| param.name == name.as_str())
                    {
                        (
                            format!("scope:{}", name.as_str()),
                            self.shapes
                                .path_kind_scoped_in(ty, self.scope, self.module)
                                .unwrap_or_else(|| Kind::arrow_chain(args.len())),
                        )
                    } else if let Some(binding) = self.shapes.host_types().resolve(ty, self.module)
                    {
                        (
                            format!("host:{}\0{}", binding.module_path, binding.source_name),
                            self.shapes
                                .path_kind_scoped_in(ty, self.scope, self.module)
                                .unwrap_or_else(|| Kind::arrow_chain(args.len())),
                        )
                    } else if let Some(key) = self.shapes.resolution().key_of(ty, self.module) {
                        (
                            format!("newtype:{key}"),
                            self.shapes
                                .path_kind_scoped_in(ty, self.scope, self.module)
                                .unwrap_or_else(|| Kind::arrow_chain(args.len())),
                        )
                    } else {
                        let path = segments
                            .iter()
                            .map(|segment| segment.as_str())
                            .collect::<Vec<_>>()
                            .join("/");
                        let scoped_path = if segments.len() == 1 {
                            format!("{}:{path}", self.module.unwrap_or("<moduleless>"))
                        } else {
                            path
                        };
                        (
                            format!("path:{scoped_path}"),
                            self.shapes
                                .path_kind_scoped_in(ty, self.scope, self.module)
                                .unwrap_or_else(|| Kind::arrow_chain(args.len())),
                        )
                    };
                    self.representation_head(key, kind)?
                };
                for arg in args {
                    let arg = self.render(arg, true)?;
                    rendered.push(' ');
                    rendered.push_str(&ty_arg_paren(&arg));
                }
                Ok(rendered)
            }
            Type::Unit { .. } => Ok("()".to_owned()),
            Type::Bottom { .. } => Ok(format!("{}.Void", self.shapes.standard_names().data_void)),
            Type::Function {
                param,
                ret,
                abi_arity,
                ..
            } => {
                let effect = self.representation_head(
                    "effect".to_owned(),
                    Kind::Arrow(Box::new(Kind::Star), Box::new(Kind::Star)),
                )?;
                let mut rendered = String::new();
                let params = Type::right_spine_take(param, *abi_arity)
                    .into_iter()
                    .map(|param| self.render(param, canonical))
                    .collect::<Result<Vec<_>, _>>()?;
                let params = if canonical {
                    vec![raw_product_type(&params)]
                } else {
                    params
                };
                for param in params {
                    rendered.push_str(&fn_arg_paren(&param));
                    rendered.push_str(" -> ");
                }
                let ret = self.render(ret, canonical)?;
                rendered.push_str(&effect);
                rendered.push(' ');
                rendered.push_str(&ty_arg_paren(&ret));
                Ok(format!("({rendered})"))
            }
            Type::Product { .. } => {
                let slots = Type::right_spine_product(ty)
                    .into_iter()
                    .map(|slot| self.render(slot, canonical))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(raw_product_type(&slots))
            }
            Type::Sum { .. } => {
                let slots = Type::right_spine_sum(ty)
                    .into_iter()
                    .map(|slot| self.render(slot, canonical))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(raw_sum_type(&slots, self.shapes.standard_names()))
            }
            Type::Forall { param, body, .. } => {
                let name = format!("rq{}", self.forall_depth);
                self.forall_depth += 1;
                self.local_binders.push((param.name.clone(), name.clone()));
                let body = self.render(body, canonical)?;
                self.local_binders.pop();
                let effect = self.representation_head(
                    "effect".to_owned(),
                    Kind::Arrow(Box::new(Kind::Star), Box::new(Kind::Star)),
                )?;
                Ok(format!(
                    "forall ({name} :: {}). {effect} {}",
                    super::skin::haskell_kind(
                        &param.effective_kind(),
                        self.shapes.standard_names(),
                    ),
                    ty_arg_paren(&body),
                ))
            }
            Type::Infer { ext, .. } => match *ext {},
            Type::Goal { ext, .. } => match *ext {},
        }
    }
}

fn rank_n_pattern_shape(
    slots: &[&Type<Routed>],
    scope: &[TypeParam],
    module: Option<&str>,
    shapes: &super::skin::HaskellShapes<'_>,
    canonical: bool,
) -> Result<Option<RankNPatternShape>, EmitError> {
    let normalized = slots
        .iter()
        .map(|slot| normalize_rank_n_boundary_type(slot, scope, module, shapes))
        .collect::<Result<Vec<_>, _>>()?;
    if !normalized.iter().any(type_contains_forall) {
        return Ok(None);
    }
    let mut renderer = RankNPatternRenderer::new(scope, module, shapes);
    let mut rendered = Vec::with_capacity(slots.len());
    for slot in &normalized {
        rendered.push(renderer.render(slot, canonical)?);
    }
    Ok(Some(RankNPatternShape {
        slots: rendered,
        binders: renderer.binders,
    }))
}

fn rank_n_binder_decls(
    shape: &RankNPatternShape,
    standard_names: &super::naming::StandardNames,
) -> String {
    shape
        .binders
        .iter()
        .map(|binder| {
            format!(
                "({} :: {})",
                binder.name,
                super::skin::haskell_kind(&binder.kind, standard_names)
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn rank_n_binder_args(shape: &RankNPatternShape) -> String {
    shape
        .binders
        .iter()
        .map(|binder| binder.name.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn explicit_type_arg(ty: &str) -> String {
    format!("@{}", ty_arg_paren(ty))
}

fn raw_product_type(slots: &[String]) -> String {
    match slots {
        [] => "()".to_owned(),
        [only] => only.clone(),
        [head, rest @ ..] => format!("({head}, {})", raw_product_type(rest)),
    }
}

pub(super) fn raw_sum_type(
    slots: &[String],
    standard_names: &super::naming::StandardNames,
) -> String {
    match slots {
        [] => format!("{}.Void", standard_names.data_void),
        [only] => only.clone(),
        [head, rest @ ..] => format!(
            "{prelude}.Either {head_arg} {tail_arg}",
            prelude = standard_names.prelude,
            head_arg = ty_arg_paren(head),
            tail_arg = ty_arg_paren(&raw_sum_type(rest, standard_names)),
        ),
    }
}

fn raw_product_expr(slots: &[String], fields: &[String]) -> String {
    match (slots, fields) {
        ([], []) => "()".to_owned(),
        ([_], [only]) => only.clone(),
        ([head, rest @ ..], [field, other_fields @ ..]) => format!(
            "(,) {} {} {field} ({})",
            explicit_type_arg(head),
            explicit_type_arg(&raw_product_type(rest)),
            raw_product_expr(rest, other_fields)
        ),
        _ => unreachable!("product pattern slots and fields have equal arity"),
    }
}

fn raw_product_projection(slots: &[String], index: usize, value: &str, prelude: &str) -> String {
    let mut remaining = slots;
    let mut expression = value.to_owned();
    for _ in 0..index {
        let [head, rest @ ..] = remaining else {
            unreachable!("product projection index is in range");
        };
        expression = format!(
            "{prelude}.snd {} {} ({expression})",
            explicit_type_arg(head),
            explicit_type_arg(&raw_product_type(rest))
        );
        remaining = rest;
    }
    match remaining {
        [_] => expression,
        [head, rest @ ..] => format!(
            "{prelude}.fst {} {} ({expression})",
            explicit_type_arg(head),
            explicit_type_arg(&raw_product_type(rest))
        ),
        [] => unreachable!("product projection requires a slot"),
    }
}

fn render_rank_n_product_pattern(
    pattern_id: &PatternId,
    pattern: &str,
    selectors: &[String],
    shape: &RankNPatternShape,
    names: &StructuralNames,
    standard_names: &super::naming::StandardNames,
) -> (String, Vec<HaskellName>) {
    let view_type_id = HaskellName::RankNViewType(pattern_id.clone());
    let view_constructor_id = HaskellName::RankNViewConstructor(pattern_id.clone());
    let view_fn_id = HaskellName::RankNViewFunction(pattern_id.clone());
    let view_type = names.render(&view_type_id);
    let view_constructor = names.render(&view_constructor_id);
    let view_fn = names.render(&view_fn_id);
    let binder_decls = rank_n_binder_decls(shape, standard_names);
    let binder_args = rank_n_binder_args(shape);
    let data_binders = if binder_decls.is_empty() {
        String::new()
    } else {
        format!(" {binder_decls}")
    };
    let view_result = if binder_args.is_empty() {
        view_type.clone()
    } else {
        format!("{view_type} {binder_args}")
    };
    let forall = if binder_decls.is_empty() {
        String::new()
    } else {
        format!("forall {binder_decls}. ")
    };
    let fields = shape
        .slots
        .iter()
        .map(|slot| ty_arg_paren(slot))
        .collect::<Vec<_>>()
        .join(" ");
    let projections = (0..shape.slots.len())
        .map(|index| {
            format!(
                "({})",
                raw_product_projection(&shape.slots, index, "__kioValue", &standard_names.prelude)
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    let signature_args = shape
        .slots
        .iter()
        .map(|slot| format!("{} -> ", fn_arg_paren(slot)))
        .collect::<String>();
    let built = raw_product_expr(&shape.slots, selectors);
    let declaration = format!(
        "data {view_type}{data_binders} = {view_constructor} {fields}\n\
         {view_fn} :: {forall}{raw_type} -> {view_result}\n\
         {view_fn} __kioValue = {view_constructor} {projections}\n\
         {{-# INLINE {view_fn} #-}}\n\
         pattern {pattern} :: {forall}{signature_args}{raw_type}\n\
         pattern {pattern} {{ {selectors} }} <- ({view_fn} -> {view_constructor} {selector_values})\n\
         \x20where\n\
         \x20  {pattern} {selector_values} = {built}\n",
        raw_type = raw_product_type(&shape.slots),
        selectors = selectors.join(", "),
        selector_values = selectors.join(" "),
    );
    (
        declaration,
        vec![view_type_id, view_constructor_id, view_fn_id],
    )
}

pub(super) fn raw_sum_expr(
    slots: &[String],
    index: usize,
    payload: &str,
    standard_names: &super::naming::StandardNames,
) -> String {
    match slots {
        [_] if index == 0 => payload.to_owned(),
        [head, rest @ ..] if index == 0 => format!(
            "Left {} {} {payload}",
            explicit_type_arg(head),
            explicit_type_arg(&raw_sum_type(rest, standard_names))
        ),
        [head, rest @ ..] => format!(
            "Right {} {} ({})",
            explicit_type_arg(head),
            explicit_type_arg(&raw_sum_type(rest, standard_names)),
            raw_sum_expr(rest, index - 1, payload, standard_names)
        ),
        _ => unreachable!("sum pattern arm is in range"),
    }
}

pub(super) fn typed_either(
    source: (&str, &str),
    result: &str,
    handlers: (&str, &str),
    value: &str,
) -> String {
    format!(
        "either {} {} {} ({}) ({}) ({value})",
        explicit_type_arg(source.0),
        explicit_type_arg(result),
        explicit_type_arg(source.1),
        handlers.0,
        handlers.1,
    )
}

fn raw_sum_view_expr(
    slots: &[String],
    index: usize,
    value: &str,
    result_type: &str,
    matched: &str,
    missed: &str,
    standard_names: &super::naming::StandardNames,
) -> String {
    match slots {
        [_] if index == 0 => format!("{matched} {value}"),
        [head, rest @ ..] if index == 0 => typed_either(
            (head, &raw_sum_type(rest, standard_names)),
            result_type,
            (
                &format!("\\__kioPayload -> {matched} __kioPayload"),
                &format!("\\_ -> {missed}"),
            ),
            value,
        ),
        [head, rest @ ..] => {
            let tail = raw_sum_view_expr(
                rest,
                index - 1,
                "__kioTail",
                result_type,
                matched,
                missed,
                standard_names,
            );
            typed_either(
                (head, &raw_sum_type(rest, standard_names)),
                result_type,
                (
                    &format!("\\_ -> {missed}"),
                    &format!("\\__kioTail -> {tail}"),
                ),
                value,
            )
        }
        _ => unreachable!("sum pattern arm is in range"),
    }
}

fn render_rank_n_sum_pattern(
    pattern_id: &SumPatternId,
    pattern: &str,
    index: usize,
    shape: &RankNPatternShape,
    names: &StructuralNames,
    standard_names: &super::naming::StandardNames,
) -> (String, Vec<HaskellName>) {
    let nested = PatternId::Sum(pattern_id.clone());
    let view_type_id = HaskellName::RankNViewType(nested.clone());
    let matched_id = HaskellName::RankNViewConstructor(nested.clone());
    let no_match_id = HaskellName::RankNNoMatch(pattern_id.clone());
    let view_fn_id = HaskellName::RankNViewFunction(nested);
    let view_type = names.render(&view_type_id);
    let no_match = names.render(&no_match_id);
    let matched = names.render(&matched_id);
    let view_fn = names.render(&view_fn_id);
    let binder_decls = rank_n_binder_decls(shape, standard_names);
    let binder_args = rank_n_binder_args(shape);
    let data_binders = if binder_decls.is_empty() {
        String::new()
    } else {
        format!(" {binder_decls}")
    };
    let view_result = if binder_args.is_empty() {
        view_type.clone()
    } else {
        format!("{view_type} {binder_args}")
    };
    let forall = if binder_decls.is_empty() {
        String::new()
    } else {
        format!("forall {binder_decls}. ")
    };
    let payload_type = &shape.slots[index];
    let raw_type = raw_sum_type(&shape.slots, standard_names);
    let view = raw_sum_view_expr(
        &shape.slots,
        index,
        "__kioValue",
        &view_result,
        &matched,
        &no_match,
        standard_names,
    );
    let built = raw_sum_expr(&shape.slots, index, "__x", standard_names);
    let declaration = format!(
        "data {view_type}{data_binders} = {no_match} | {matched} {payload}\n\
         {view_fn} :: {forall}{raw_type} -> {view_result}\n\
         {view_fn} __kioValue = {view}\n\
         {{-# INLINE {view_fn} #-}}\n\
         pattern {pattern} :: {forall}{payload} -> {raw_type}\n\
         pattern {pattern} __x <- ({view_fn} -> {matched} __x)\n\
         \x20where\n\
         \x20  {pattern} __x = {built}\n",
        payload = fn_arg_paren(payload_type),
    );
    (
        declaration,
        vec![view_type_id, matched_id, no_match_id, view_fn_id],
    )
}
