//! Swift backend — IR → Swift package lowering.
//!
//! Consumes a `Package<Routed>` (post-recovery + post-resolution-lowering)
//! and produces a self-contained Swift package as a [`SwiftPackage`].
//!
//! Swift's **body** carries canonical native values through erased (`Any`)
//! execution interfaces, retaining private type witnesses at lexical stages.
//! The **skin** is
//! the host's exact typed contract — the `Host` protocol, generic semantic
//! product/native-sum shells, declaration-owned nominal and application
//! carriers, exact callable carriers, and the exported surface. One shared
//! [`PreparedBoundaryCallableSites`] transaction supplies every public type,
//! slot, source layout, and body adapter. The module namespace names the
//! host protocol and qualifies the `Package` handle and `create` factory.

use crate::backends::{boundary_docs, doc};
#[cfg(feature = "parallel")]
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::ast::{Expr, Role, Routed, Type};
use crate::backends::boundary_facade::{
    BoundaryCallableHeadStage, BoundaryFacadePlan, BoundaryFacadeSiteId, BoundaryFacadeSiteOwner,
    BoundaryFacadeSupportOrigin, BoundaryHostBindingOrigin, CallableExecutionLayout,
    CallableExecutionStage, CallableSourceParamAdapter, CallableValueStageLayout, FacadeBinderId,
    FacadeKind, FacadeUse, FacadeUseId, PreparedBoundaryCallableSite,
    PreparedBoundaryCallableSites, QualifiedTypeName,
};
use crate::backends::product_rebuild::{
    NominalValueRepresentation, bound_product_rebuild_plan, render_cached_product_rebuild,
    whole_product_argument,
};
use crate::backends::public_names::{
    FacadeSelector, PublicNameClaim, allocate_public_names, encode_host_identity,
    encode_source_identity, host_name_core,
};
use crate::backends::reconstruct::RoutedBodyTypes;
use crate::backends::skin::exact_nullary_host_type_table;
use crate::backends::value_plan::{ValuePlan, ValueUse};
use crate::host_descriptor;
use crate::pass::resolve::Package;

/// An unrecoverable error during Swift emit.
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

    pub(super) fn internal(message: impl Into<String>) -> Self {
        EmitError {
            message: format!("internal Swift emitter error: {}", message.into()),
        }
    }
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Source sections for a single Swift module. Use [`Self::into_files`] to
/// obtain complete sources and their filenames. Only `API.swift` carries the module
/// name marker used by direct source consumers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwiftPackage {
    pub pkg_swift: String,
    pub host_swift: String,
    pub implementation_swift: String,
    /// Declaration-owned carriers appended to the end of `Values.swift`.
    pub shapes_swift: String,
    /// Public value types, aliases and operations at the start of `Values.swift`.
    pub ffi_swift: String,
    pub runtime_swift: String,
}

impl SwiftPackage {
    /// The writer and SwiftPM must use exactly the same source list.
    pub fn into_files(self) -> [(&'static str, String); 5] {
        let mut values = self.ffi_swift;
        if !self.shapes_swift.trim().is_empty() {
            values.push_str(&self.shapes_swift);
        }
        [
            ("API.swift", self.pkg_swift),
            ("HostRequirements.swift", self.host_swift),
            ("Values.swift", values),
            ("Implementation.swift", self.implementation_swift),
            (super::RUNTIME_SUPPORT_FILE_PATH, self.runtime_swift),
        ]
    }
}

/// Public names derived from the emitted module namespace. The handle and
/// factory stay distinct from the module so generated references can qualify
/// top-level declarations without lexical capture.
pub(crate) struct SwiftNames {
    pub ns: String,
    pub handle: String,
    pub host_ty: String,
    pub factory: String,
    host_binder: String,
    capabilities: String,
    export_types: BTreeMap<Vec<FacadeSelector>, String>,
    export_values: BTreeMap<Vec<FacadeSelector>, String>,
    export_methods: BTreeMap<BoundaryFacadeSiteId, String>,
    pub(super) source_aliases: BTreeMap<QualifiedTypeName, SwiftAliasName>,
    pub(super) source_alias_stages: BTreeMap<QualifiedTypeName, Vec<super::stages::StageAlias>>,
    pub(super) structural_aliases:
        BTreeMap<BoundaryFacadeSiteId, Vec<super::stages::StructuralAlias>>,
    pub(super) stage_aliases: BTreeMap<BoundaryFacadeSiteId, Vec<super::stages::StageAlias>>,
    pub(super) host_carriers: BTreeMap<QualifiedTypeName, SwiftAliasName>,
    pub(super) nominal_aliases: BTreeMap<QualifiedTypeName, SwiftAliasName>,
}

pub(super) struct SwiftAliasName {
    pub leaf: String,
    pub arity: usize,
    pub retained: bool,
    pub stage_companions: Option<[String; 2]>,
    pub constructor: Option<String>,
}

// Facade-internal value members use Kio's compiler-reserved `__` class.
// User identifiers cannot begin with `__`, so no exported function or root
// module selector can collide with these members.
const INSTANCE_MEMBER: &str = "__kio_instance";
const HOST_STORAGE_MEMBER: &str = "__kio_host";
const MODULE_FN_MEMBER_PREFIX: &str = "__kio_mod_";

impl SwiftNames {
    pub(crate) fn derive(ns: &str) -> SwiftNames {
        let handle = if ns == "Package" {
            "Package_"
        } else {
            "Package"
        }
        .to_owned();
        SwiftNames {
            ns: ns.to_owned(),
            host_ty: format!("{ns}Host"),
            factory: "create".to_owned(),
            host_binder: swift_type_binder("H", &BTreeSet::new()),
            capabilities: format!("{ns}Capabilities"),
            export_types: BTreeMap::new(),
            export_values: BTreeMap::new(),
            export_methods: BTreeMap::new(),
            source_aliases: BTreeMap::new(),
            nominal_aliases: BTreeMap::new(),
            host_carriers: BTreeMap::new(),
            stage_aliases: BTreeMap::new(),
            structural_aliases: BTreeMap::new(),
            source_alias_stages: BTreeMap::new(),
            handle,
        }
    }

    pub(super) fn export_type(&self, path: &[FacadeSelector]) -> String {
        self.export_types
            .get(path)
            .expect("every rendered Swift export namespace has an allocated name")
            .clone()
    }
    fn export_value(&self, path: &[FacadeSelector]) -> &str {
        self.export_values
            .get(path)
            .expect("every Swift export selector has an allocated name")
    }
    fn export_method(&self, site: &BoundaryFacadeSiteId) -> &str {
        self.export_methods
            .get(site)
            .expect("every Swift export callable has an allocated name")
    }
}

pub(super) fn swift_type_binder(preferred: &str, enclosing: &BTreeSet<String>) -> String {
    let claim = PublicNameClaim {
        id: "binder".to_owned(),
        scope: "swift-binder".to_owned(),
        preferred: preferred.to_owned(),
        is_module: false,
        is_source: false,
        forbidden_keys: BTreeSet::new(),
    };
    let reserved = BTreeMap::from([("swift-binder".to_owned(), enclosing.clone())]);
    allocate_public_names(
        &[claim],
        &[],
        &reserved,
        str::to_owned,
        str::to_owned,
        |name, index| Some(format!("{name}{}", "_".repeat(index + 1))),
    )
    .expect("a Swift lexical binder has an available name")["binder"]
        .clone()
}

/// Lower a typed (post-recovery) Kio package to a Swift package whose
/// emitted module name (the `API.swift` marker + the `-module-name` a
/// host builds with) is `ns`.
pub fn lower_package(package: &Package<Routed>, ns: &str) -> Result<SwiftPackage, EmitError> {
    lower_package_with_signature(package, ns, None)
}

/// Lower one package while retaining the deprecated, optional source facade
/// reached by removed host-function signatures. Retained sites never
/// contribute a package member, live host adapter, or body-dispatch route.
pub fn lower_package_with_signature(
    package: &Package<Routed>,
    ns: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
) -> Result<SwiftPackage, EmitError> {
    lower_package_with_history(package, ns, sig, &[])
}

pub(crate) fn lower_package_with_history(
    package: &Package<Routed>,
    ns: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<SwiftPackage, EmitError> {
    package.package_file().ok_or_else(|| {
        EmitError::unsupported(
            "Swift emitter requires a package file (`<pkg>.pkg.kio`); a package without one has no package boundary to expose",
        )
    })?;

    let mut names = SwiftNames::derive(ns);
    let prepared =
        PreparedBoundaryCallableSites::collect(package, sig.map(|(_, replayed)| replayed))
            .map_err(|error| EmitError::internal(format!("facade planning failed: {error}")))?;
    let aliases = prepared
        .public_aliases(package, sig.map(|(_, replayed)| replayed))
        .map_err(|error| EmitError::internal(format!("type alias planning failed: {error}")))?;
    let rows = super::rows::SourceAliases::new(aliases);
    let host_desc = host_descriptor::build_host_descriptor(package);
    let exact_host_types = exact_nullary_host_type_table(&host_desc);

    // Expression literals need only their exact nullary host identity. Public
    // facade planning and every callable adapter consume `prepared` below.
    let mut facade_shapes =
        super::skin::PreparedSwiftShapes::new(&prepared, &names.host_ty, package);
    let export_tree = collect_export_namespaces(package, &prepared, &facade_shapes, &rows)?;
    allocate_swift_top_level(&mut names, &export_tree, history)?;
    let host_names = Arc::new(SwiftHostNames::new(&prepared, &facade_shapes, history)?);
    facade_shapes.set_host_names(Arc::clone(&host_names));
    facade_shapes.set_nominal_names(&names);
    let mut literal_shapes = super::skin::SwiftLiteralContext::new(package, exact_host_types);
    literal_shapes.set_host_names(host_names);

    let host_swift = render_host_protocol(package, &prepared, &facade_shapes, &names)?;
    let (pkg_swift, implementation_swift) = render_pkg_swift(
        package,
        &prepared,
        &facade_shapes,
        &literal_shapes,
        &names,
        &export_tree,
    )?;
    let mut ffi_swift = String::from(super::runtime::VALUE_TYPES);
    super::stages::render_structures(&prepared, &facade_shapes, &names, &mut ffi_swift)?;
    rows.render(&prepared, &facade_shapes, &names, history, &mut ffi_swift)?;
    super::stages::render(
        &names.stage_aliases,
        &prepared,
        &facade_shapes,
        &names,
        &mut ffi_swift,
    )?;
    let shapes_swift = facade_shapes.render_shapes(package, &prepared);

    Ok(SwiftPackage {
        pkg_swift: finalize_swift_file(pkg_swift),
        implementation_swift: finalize_swift_file(implementation_swift),
        host_swift: finalize_swift_file(host_swift),
        shapes_swift: finalize_swift_file(shapes_swift),
        ffi_swift: finalize_swift_file(ffi_swift),
        // The runtime-support file references no branded or module name
        // (Swift files carry no module clause), so its content is fixed —
        // byte-identical across packages — unlike Go's, which binds the
        // `package <ns>` line. See `super::runtime`.
        runtime_swift: super::RUNTIME_SUPPORT_FILE_CONTENT.to_owned(),
    })
}

/// Normalize an emitted Swift file: strip trailing blank lines, end with
/// exactly one newline. The emitted surface uses Swift standard-library
/// constructs and needs no import injection.
fn finalize_swift_file(mut s: String) -> String {
    while s.ends_with('\n') {
        s.pop();
    }
    s.push('\n');
    s
}

/// Exact host-type member name. Paths without underscores keep the readable
/// slash-to-underscore form. Paths containing underscores use a reserved,
/// injective encoding so source-word and module boundaries remain distinct.
pub(crate) fn host_type_member_name(module_path: &str, leaf: &str) -> String {
    let leaf = host_name_core(leaf);
    if !module_path.contains('_') {
        return format!("{}__{leaf}", module_path.replace('/', "_"));
    }
    let module = format!("__kio_host_{}", encode_host_identity(module_path));
    format!("{module}__{leaf}")
}

#[derive(Clone, Default)]
pub(super) struct SwiftFacadeScope {
    pub(super) binders: BTreeMap<FacadeBinderId, String>,
    enclosing: BTreeSet<String>,
}

impl SwiftFacadeScope {
    pub(super) fn new(shapes: &super::skin::PreparedSwiftShapes<'_>) -> Self {
        Self::with_host(shapes.host_binder())
    }

    fn with_host(host_ref: &str) -> Self {
        Self {
            binders: BTreeMap::new(),
            enclosing: BTreeSet::from([host_ref.to_owned()]),
        }
    }
    pub(super) fn bind(&mut self, id: FacadeBinderId) -> String {
        self.bind_preferred(id, None)
    }

    fn bind_preferred(&mut self, id: FacadeBinderId, source_name: Option<&str>) -> String {
        let preferred = source_name
            .map(crate::backends::public_names::host_name_core)
            .unwrap_or_else(|| format!("KioType_{}", id.index()));
        let rendered = swift_type_binder(&preferred, &self.enclosing);
        self.enclosing.insert(rendered.clone());
        let rendered = swift_ident(&rendered);
        self.binders.insert(id, rendered.clone());
        rendered
    }
}

struct PreparedSwiftCallable {
    generic_params: Vec<String>,
    param_types: Vec<String>,
    param_escaping: Vec<bool>,
    param_dependencies: Vec<BTreeSet<FacadeBinderId>>,
    ret_type: String,
    ret_dependencies: BTreeSet<FacadeBinderId>,
    ret_use: FacadeUseId,
    scope: SwiftFacadeScope,
}

fn swift_type_dependencies(
    values: &super::value::Types<'_, '_>,
    roots: &[crate::backends::value_plan::ValueUseId],
    scope: &SwiftFacadeScope,
) -> BTreeSet<FacadeBinderId> {
    let ambient = scope.binders.keys().copied().collect::<Vec<_>>();
    let mut binders = BTreeSet::new();
    for root in roots {
        binders.extend(values.plan.free_binders(*root, &ambient));
    }
    binders
}

/// Exact semantic and source-presentation views for one prepared callable
/// site. Retained sites can render this pair without acquiring live package
/// execution authority; conversion callers separately prove the site live.
#[derive(Clone, Copy)]
struct PreparedSwiftRender<'site, 'shapes> {
    site: PreparedBoundaryCallableSite<'site>,
    plan: &'site BoundaryFacadePlan,
    shapes: &'shapes super::skin::PreparedSwiftShapes<'shapes>,
}

pub(super) fn prepared_site<'a>(
    prepared: &'a PreparedBoundaryCallableSites,
    site: &BoundaryFacadeSiteId,
) -> Result<PreparedBoundaryCallableSite<'a>, EmitError> {
    prepared.site(site).ok_or_else(|| {
        EmitError::internal(format!(
            "Swift emitter is missing prepared facade site {site:?}"
        ))
    })
}

fn host_function_site_id(module_path: &str, name: &str) -> BoundaryFacadeSiteId {
    BoundaryFacadeSiteId::new(
        module_path.split('/').map(str::to_owned).collect(),
        BoundaryFacadeSiteOwner::HostFunction {
            name: name.to_owned(),
        },
    )
    .expect("a routed host function has a non-empty exact site identity")
}

fn retained_host_function_deprecation(site: PreparedBoundaryCallableSite<'_>) -> Option<String> {
    let metadata = site.retained()?;
    let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
        unreachable!("only removed host functions own retained Swift facade sites")
    };
    Some(format!(
        "Kio host fn `{}.{name}` was removed at contract v{}",
        site.site().module_segments().join("."),
        metadata.removed_at_version()
    ))
}

#[derive(Default)]
struct SwiftHostOwner<'a> {
    bindings: Vec<&'a super::skin::PreparedSwiftHostBinding>,
    functions: Vec<PreparedBoundaryCallableSite<'a>>,
}

impl SwiftHostOwner<'_> {
    fn needs_instance(&self) -> bool {
        self.functions.iter().any(|site| site.execution().is_some())
    }

    fn needs_types(&self) -> bool {
        self.bindings.iter().any(|binding| {
            binding.type_arity == 0 && matches!(binding.origin, BoundaryHostBindingOrigin::Live)
        })
    }
}

fn swift_host_owners<'a>(
    prepared: &'a PreparedBoundaryCallableSites,
    shapes: &'a super::skin::PreparedSwiftShapes<'_>,
) -> BTreeMap<String, SwiftHostOwner<'a>> {
    let mut owners = BTreeMap::<String, SwiftHostOwner<'a>>::new();
    for binding in shapes
        .live_host_bindings()
        .chain(shapes.retained_host_bindings())
    {
        owners
            .entry(binding.name.module_segments().join("/"))
            .or_default()
            .bindings
            .push(binding);
    }
    for site in prepared.sites() {
        if matches!(
            site.site().owner(),
            BoundaryFacadeSiteOwner::HostFunction { .. }
        ) {
            owners
                .entry(site.site().module_segments().join("/"))
                .or_default()
                .functions
                .push(site);
        }
    }
    owners
}

/// Names shared by host protocol emission, type rendering, and dispatch.
/// Historical claims are supplied separately by the validated history path.
pub(super) struct SwiftHostNames {
    allocated: BTreeMap<String, String>,
    live_types: BTreeSet<String>,
    exposed_types: BTreeSet<String>,
    owners: BTreeSet<String>,
    modules: BTreeSet<String>,
}

pub(super) fn swift_host_claim(role: &str, owner: &str, leaf: &str) -> String {
    format!("{role}:{owner}:{leaf}")
}

pub(super) fn swift_type_stem(source: &str) -> String {
    let mut name = host_name_core(source);
    if let Some((index, first)) = name.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        name.replace_range(index..index + 1, &first.to_ascii_uppercase().to_string());
    }
    name
}

fn swift_owner_stem(path: &str) -> String {
    let mut parts = path.split('/');
    let mut name = host_name_core(parts.next().unwrap_or_default());
    for part in parts {
        name.push_str(&swift_type_stem(part));
    }
    name
}

#[derive(Default)]
pub(super) struct SwiftClaimOwner {
    pub(super) types: BTreeSet<String>,
    pub(super) functions: BTreeSet<String>,
}

pub(super) struct SwiftClaimSet {
    pub(super) claims: Vec<PublicNameClaim>,
    pub(super) reserved: BTreeMap<String, BTreeSet<String>>,
    owners: BTreeSet<String>,
    modules: BTreeSet<String>,
}

pub(super) fn swift_host_claims(
    grouped: &BTreeMap<String, SwiftClaimOwner>,
    host_protocol: &str,
) -> SwiftClaimSet {
    let mut owners = BTreeSet::new();
    let mut modules = BTreeSet::new();
    let mut claims = Vec::new();
    let mut reserved = BTreeMap::<String, BTreeSet<String>>::new();
    let mut claim = |id: String, scope: String, preferred: String, is_module: bool| {
        let is_source = is_module || id.starts_with("function:") || id.starts_with("type:");
        claims.push(PublicNameClaim {
            id,
            scope,
            preferred,
            is_module,
            is_source,
            forbidden_keys: std::collections::BTreeSet::new(),
        });
    };
    for (path, owner) in grouped {
        if owner.functions.is_empty() && owner.types.is_empty() {
            continue;
        }
        owners.insert(path.clone());
        let mut parent = String::new();
        for segment in path.split('/') {
            let child = if parent.is_empty() {
                segment.to_owned()
            } else {
                format!("{parent}/{segment}")
            };
            if modules.insert(child.clone()) {
                claim(
                    swift_host_claim("module", &child, ""),
                    format!("namespace:{parent}"),
                    swift_type_stem(segment),
                    true,
                );
            }
            parent = child;
        }
        claim(
            swift_host_claim("protocol", path, ""),
            format!("namespace:{path}"),
            "Host".to_owned(),
            false,
        );
        claim(
            swift_host_claim("associated", path, ""),
            "root-type".to_owned(),
            format!("{}Provider", swift_type_stem(&swift_owner_stem(path))),
            true,
        );
        if !owner.functions.is_empty() {
            claim(
                swift_host_claim("getter", path, ""),
                "root-value".to_owned(),
                swift_owner_stem(path),
                true,
            );
        }
        let type_scope = format!("owner-type:{path}");
        reserved.entry(type_scope.clone()).or_default().extend([
            "Root".to_owned(),
            "Type".to_owned(),
            "Protocol".to_owned(),
            host_protocol.to_owned(),
        ]);
        for name in &owner.types {
            claim(
                swift_host_claim("type", path, name),
                type_scope.clone(),
                swift_type_stem(name),
                false,
            );
        }
        for name in &owner.functions {
            claim(
                swift_host_claim("function", path, name),
                format!("owner-value:{path}"),
                host_name_core(name),
                false,
            );
        }
    }
    SwiftClaimSet {
        claims,
        reserved,
        owners,
        modules,
    }
}

impl SwiftHostNames {
    fn new(
        prepared: &PreparedBoundaryCallableSites,
        shapes: &super::skin::PreparedSwiftShapes<'_>,
        history: &[crate::backends::public_names::PublicNameDelta],
    ) -> Result<Self, EmitError> {
        let live_types = shapes
            .live_host_bindings()
            .map(|binding| {
                swift_host_claim(
                    "type",
                    &binding.name.module_segments().join("/"),
                    binding.name.name(),
                )
            })
            .collect();
        let exposed_types = shapes
            .live_host_bindings()
            .chain(shapes.retained_host_bindings())
            .map(|binding| {
                swift_host_claim(
                    "type",
                    &binding.name.module_segments().join("/"),
                    binding.name.name(),
                )
            })
            .collect();
        let grouped = swift_host_owners(prepared, shapes);
        let mut inventory = BTreeMap::<String, SwiftClaimOwner>::new();
        for (path, owner) in grouped {
            let entry = inventory.entry(path).or_default();
            for binding in owner.bindings {
                if binding.type_arity == 0 {
                    entry.types.insert(binding.name.name().to_owned());
                }
            }
            for site in owner.functions {
                let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
                    unreachable!()
                };
                entry.functions.insert(name.to_owned());
            }
        }
        let sets = swift_host_claims(&inventory, shapes.host_protocol());
        let allocated = allocate_public_names(
            &sets.claims,
            history,
            &sets.reserved,
            |name| name.trim_end_matches('_').to_owned(),
            str::to_owned,
            |name, index| Some(format!("{name}{}", "_".repeat(index + 1))),
        )
        .map_err(EmitError::internal)?;
        Ok(Self {
            allocated,
            live_types,
            exposed_types,
            owners: sets.owners,
            modules: sets.modules,
        })
    }

    fn name(&self, role: &str, path: &str, leaf: &str) -> String {
        swift_ident(&self.allocated[&swift_host_claim(role, path, leaf)])
    }

    pub(super) fn host_type(&self, path: &str, leaf: &str) -> String {
        format!(
            "{}.{}",
            self.name("associated", path, ""),
            self.name("type", path, leaf)
        )
    }

    pub(super) fn host_type_if_exposed(&self, path: &str, leaf: &str) -> Option<String> {
        self.allocated
            .contains_key(&swift_host_claim("type", path, leaf))
            .then(|| self.host_type(path, leaf))
    }

    pub(super) fn live_host_type(&self, path: &str, leaf: &str) -> Option<String> {
        self.live_types
            .contains(&swift_host_claim("type", path, leaf))
            .then(|| self.host_type(path, leaf))
    }

    pub(super) fn has_host_type(&self, path: &str, leaf: &str, live: bool) -> bool {
        let types = if live {
            &self.live_types
        } else {
            &self.exposed_types
        };
        types.contains(&swift_host_claim("type", path, leaf))
    }

    fn protocol(&self, path: &str, capabilities: &str) -> String {
        let mut result = capabilities.to_owned();
        let mut parent = String::new();
        for part in path.split('/') {
            parent = if parent.is_empty() {
                part.to_owned()
            } else {
                format!("{parent}/{part}")
            };
            result.push('.');
            result.push_str(&self.name("module", &parent, ""));
        }
        result.push('.');
        result.push_str(&self.name("protocol", path, ""));
        result
    }
}

fn live_execution(
    site: PreparedBoundaryCallableSite<'_>,
) -> Result<&CallableExecutionLayout, EmitError> {
    site.execution().ok_or_else(|| {
        EmitError::internal(format!(
            "retained Swift facade site reached live emission: {:?}",
            site.site()
        ))
    })
}

fn render_prepared_source_param_type(
    render: PreparedSwiftRender<'_, '_>,
    slots: &[FacadeUseId],
    source: &crate::backends::boundary_facade::CallableSourceParamLayout,
    scope: &SwiftFacadeScope,
    host_ref: &str,
) -> Result<String, EmitError> {
    let range = source.facade_slots();
    let source_slots = slots.get(range).ok_or_else(|| {
        EmitError::internal("Swift prepared source parameter exceeds its semantic stage")
    })?;
    match source.adapter() {
        CallableSourceParamAdapter::UnitValue => Ok(render.shapes.global_type("KioUnit")),
        CallableSourceParamAdapter::Identity => {
            let [slot] = source_slots else {
                return Err(EmitError::internal(
                    "Swift identity source parameter does not own one semantic slot",
                ));
            };
            render_prepared_use(render, *slot, scope, host_ref)
        }
        CallableSourceParamAdapter::RightNest => {
            let values = prepared_values(render);
            values
                .plan
                .native_parameter_domain(source, slots, |step| match step {
                    crate::backends::value_plan::ValueDomainStep::Value(id) => {
                        values.native(id, &scope.binders, host_ref)
                    }
                    crate::backends::value_plan::ValueDomainStep::Product(left, right) => Ok(
                        format!("{}<{left}, {right}>", render.shapes.global_type("Product")),
                    ),
                })?
                .ok_or_else(|| {
                    EmitError::internal("a prepared product source parameter has a domain")
                })
        }
    }
}

fn prepared_values<'a, 'p>(render: PreparedSwiftRender<'a, 'p>) -> super::value::Types<'a, 'p>
where
    'p: 'a,
{
    super::value::Types {
        plan: render.site.plan().value_plan(),
        shapes: render.shapes,
        retained_nominals: Some(render.site.nominals()),

        origin: render.site.support_origin(),
    }
}

fn render_prepared_use(
    render: PreparedSwiftRender<'_, '_>,
    id: FacadeUseId,
    scope: &SwiftFacadeScope,
    host_ref: &str,
) -> Result<String, EmitError> {
    let values = prepared_values(render);
    values.native(values.plan.source(id), &scope.binders, host_ref)
}

fn render_prepared_callable(
    site: PreparedBoundaryCallableSite<'_>,
    shapes: &super::skin::PreparedSwiftShapes,
    host_ref: &str,
) -> Result<PreparedSwiftCallable, EmitError> {
    let plan = site.plan();
    let presentation = site.presentation();
    let render = PreparedSwiftRender {
        site,
        plan: plan.facade(),
        shapes,
    };
    let entry = plan.entry();
    if entry.head_stages.len() != presentation.head_stages().len() {
        return Err(EmitError::internal(
            "Swift callable semantic/source head stages have different lengths",
        ));
    }
    let mut scope = SwiftFacadeScope::with_host(host_ref);
    scope.enclosing.insert("Self".to_owned());
    let mut generic_params = Vec::new();
    let mut param_types = Vec::new();
    let mut param_escaping = Vec::new();
    let mut param_roots = Vec::new();
    for (semantic, source) in entry.head_stages.iter().zip(presentation.head_stages()) {
        match (semantic, source) {
            (BoundaryCallableHeadStage::Type { id, .. }, CallableExecutionStage::Type { .. }) => {
                generic_params
                    .push(scope.bind_preferred(*id, presentation.type_parameter_label(*id)))
            }
            (BoundaryCallableHeadStage::Value { slots }, CallableExecutionStage::Value(layout)) => {
                for source in layout.public_params() {
                    param_types.push(render_prepared_source_param_type(
                        render, slots, source, &scope, host_ref,
                    )?);
                    param_escaping.push(source_param_is_closure(render.plan, slots, source));
                    let roots = slots[source.facade_slots()]
                        .iter()
                        .map(|id| plan.value_plan().source(*id))
                        .collect::<Vec<_>>();
                    param_roots.push(roots);
                }
            }
            _ => {
                return Err(EmitError::internal(
                    "Swift callable semantic/source stage kind drift",
                ));
            }
        }
    }
    let ret_type = render_prepared_use(render, entry.returned, &scope, host_ref)?;
    let values = prepared_values(render);
    let param_dependencies = param_roots
        .iter()
        .map(|roots| swift_type_dependencies(&values, roots, &scope))
        .collect();
    let ret_dependencies =
        swift_type_dependencies(&values, &[values.plan.source(entry.returned)], &scope);
    Ok(PreparedSwiftCallable {
        generic_params,
        param_types,
        param_escaping,
        param_dependencies,
        ret_type,
        ret_dependencies,
        ret_use: entry.returned,
        scope,
    })
}

pub(super) struct SwiftRowPayload {
    pub ty: String,
    pub is_unit: bool,
    pub escaping: bool,
    pub projected: Option<String>,
    pub captured: BTreeSet<String>,
}

pub(super) fn swift_row_member_payload(
    site: PreparedBoundaryCallableSite<'_>,
    shapes: &super::skin::PreparedSwiftShapes<'_>,
    constructor: bool,
    host: &str,
    bound_types: &[String],
) -> Result<SwiftRowPayload, EmitError> {
    let plan = site.plan();
    let render = PreparedSwiftRender {
        site,
        plan: plan.facade(),
        shapes,
    };
    let mut bound_types = bound_types.iter();
    let mut scope = SwiftFacadeScope::new(shapes);
    let mut domain = None;
    let mut is_unit = false;
    let mut escaping = false;
    let mut captured = BTreeSet::new();
    let entry = plan.entry();
    let presentation = site.presentation().head_stages();
    if entry.head_stages.len() != presentation.len() {
        return Err(EmitError::internal(
            "Swift row member semantic/source stages disagree",
        ));
    }
    for (semantic, source) in entry.head_stages.iter().zip(presentation) {
        match (semantic, source) {
            (BoundaryCallableHeadStage::Type { id, .. }, CallableExecutionStage::Type { .. }) => {
                let ty = bound_types
                    .next()
                    .ok_or_else(|| EmitError::internal("Swift row member lost a lexical binder"))?;
                scope.binders.insert(*id, ty.clone());
            }
            (BoundaryCallableHeadStage::Value { slots }, CallableExecutionStage::Value(layout))
                if constructor =>
            {
                let [source] = layout.source_params() else {
                    return Err(EmitError::internal(
                        "Swift row constructor must take one exact payload",
                    ));
                };
                is_unit = matches!(source.adapter(), CallableSourceParamAdapter::UnitValue)
                    || matches!(
                        &slots[source.facade_slots()],
                        [id] if matches!(render.plan.use_at(*id), FacadeUse::Unit { .. })
                    );
                escaping = source_param_is_closure(render.plan, slots, source);
                domain = Some(render_prepared_source_param_type(
                    render, slots, source, &scope, host,
                )?);
                if !scope.binders.is_empty() {
                    let values = prepared_values(render);
                    let ambient = scope.binders.keys().copied().collect::<Vec<_>>();
                    for id in &slots[source.facade_slots()] {
                        for binder in values.plan.free_binders(values.plan.source(*id), &ambient) {
                            captured.insert(scope.binders[&binder].clone());
                        }
                    }
                }
            }
            (BoundaryCallableHeadStage::Value { .. }, CallableExecutionStage::Value(_)) => {}
            _ => {
                return Err(EmitError::internal(
                    "Swift row member semantic/source stage kind drift",
                ));
            }
        }
    }
    if bound_types.next().is_some() {
        return Err(EmitError::internal(
            "Swift row member has surplus lexical bindings",
        ));
    }
    if constructor {
        Ok(SwiftRowPayload {
            ty: domain.unwrap_or_else(|| shapes.global_type("KioUnit")),
            is_unit,
            escaping,
            projected: None,
            captured,
        })
    } else {
        let returned = plan.entry().returned;
        let payload = render_prepared_use(render, returned, &scope, host)?;
        let execution = live_execution(site)?;
        let projected = if execution.direct_projector_compactable_foralls().is_empty() {
            None
        } else {
            let values = prepared_values(render);
            let witnesses = scope
                .binders
                .iter()
                .map(|(binder, ty)| (*binder, format!("__KioNativeWitness<{ty}>()")))
                .collect();
            Some(render_existential_projection(
                &values,
                values.plan.source(returned),
                &witnesses,
                host,
                "self",
            )?)
        };
        Ok(SwiftRowPayload {
            ty: payload,
            escaping: false,
            is_unit: matches!(render.plan.use_at(returned), FacadeUse::Unit { .. }),
            projected,
            captured,
        })
    }
}

fn swift_public_method_generics(callable: &PreparedSwiftCallable) -> Vec<String> {
    callable.generic_params.clone()
}

fn swift_method_type_selectors(callable: &PreparedSwiftCallable) -> Vec<(usize, &str)> {
    callable
        .generic_params
        .iter()
        .enumerate()
        .filter_map(|(index, generic)| {
            let id = callable
                .scope
                .binders
                .iter()
                .find_map(|(id, name)| (name == generic).then_some(*id))
                .expect("Swift generic retains its semantic binder");
            let inferred = callable
                .param_dependencies
                .iter()
                .chain(std::iter::once(&callable.ret_dependencies))
                .any(|dependencies| dependencies.contains(&id));
            (!inferred).then_some((index, generic.as_str()))
        })
        .collect()
}

fn render_host_protocol(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::PreparedSwiftShapes,
    names: &SwiftNames,
) -> Result<String, EmitError> {
    let row_types = super::rows::SourceTypePresentation {
        prepared,
        shapes,
        names,
    };
    let plan = shapes
        .host_names()
        .expect("production Swift emission has host names");
    let owners = swift_host_owners(prepared, shapes);
    let capabilities = &names.capabilities;
    let mut out = String::from(
        "// Generated by Kio — do not edit by hand.\n//\n\
         // Supply these capabilities in your app. See API.swift for the calls you can make.\n\n",
    );
    out.push_str(&format!(
        "/// Conform to this protocol in your app and pass a value to `{}.{}(host:)`.\n",
        names.ns, names.factory
    ));
    if !owners
        .values()
        .any(|owner| owner.needs_instance() || owner.needs_types())
    {
        out.push_str("/// An empty conformance is enough. No types or operations are required.\n");
    }
    out.push_str(&format!("public protocol {} {{\n", names.host_ty));
    for path in &plan.owners {
        let owner = &owners[path];
        let assoc = plan.name("associated", path, "");
        let protocol = plan.protocol(path, capabilities);
        let all_retained =
            !owner.needs_types() && owner.functions.iter().all(|s| s.retained().is_some());
        let default = if all_retained {
            format!(" = {}<Self>", swift_default_provider(path))
        } else {
            String::new()
        };
        let mut constraints = vec![format!("{assoc}.Root == Self")];
        for binding in owner.bindings.iter().filter(|binding| {
            binding.type_arity == 0 && matches!(binding.origin, BoundaryHostBindingOrigin::Live)
        }) {
            let selected = plan.name("type", path, binding.name.name());
            for bound in swift_host_type_constraints(binding.role) {
                constraints.push(format!("{assoc}.{selected}: Swift::{bound}"));
            }
        }
        if owner.needs_instance() {
            let getter = plan.name("getter", path, "");
            out.push_str(&format!(
                "\t/// Choose a type conforming to `{}`. Return an instance from `{}`.\n",
                protocol.replace('`', ""),
                getter.trim_matches('`')
            ));
        } else if owner.needs_types() {
            out.push_str(&format!(
                "\t/// Use a type alias to select a type conforming to `{}`. No instance is needed.\n",
                protocol.replace('`', "")
            ));
        }
        if let Some(version) = swift_retained_owner_version(owner) {
            out.push_str(&format!(
                "\t{}",
                swift_retained_owner_attribute(path, version)
            ));
        }
        out.push_str(&format!(
            "\tassociatedtype {assoc}: {protocol}{default} where {}\n",
            constraints.join(", ")
        ));
        if !owner.functions.is_empty() {
            let getter = plan.name("getter", path, "");
            if let Some(version) = swift_retained_functions_version(owner) {
                out.push_str(&format!(
                    "\t{}",
                    swift_retained_owner_attribute(path, version)
                ));
            }
            if owner.needs_instance() {
                out.push_str(&format!(
                    "\t/// Return the operations the package calls. `{}(host:)` reads this property once.\n",
                    names.factory
                ));
            }
            out.push_str(&format!("\tvar {getter}: {assoc} {{ get }}\n"));
        }
    }
    out.push_str("}\n\n");
    if !plan.owners.is_empty() {
        if let Some(version) = swift_retained_scope_version("", &owners, plan) {
            out.push_str(&swift_retained_owner_attribute("", version));
        }
        out.push_str(&format!("public enum {capabilities} {{\n"));
        render_host_namespace("", 1, &owners, plan, package, &row_types, &mut out)?;
        out.push_str("}\n");
    }
    for path in &plan.owners {
        let owner = &owners[path];
        let protocol = plan.protocol(path, capabilities);
        let assoc = plan.name("associated", path, "");
        let all_retained =
            !owner.needs_types() && owner.functions.iter().all(|s| s.retained().is_some());
        if all_retained {
            let version = swift_retained_owner_version(owner)
                .expect("a retained-only provider has removal provenance");
            out.push('\n');
            out.push_str(&swift_retained_owner_attribute(path, version));
            out.push_str(&format!("public struct {}<{}: {}>: {protocol} {{\n\tpublic typealias Root = {}\n\tpublic init() {{}}\n}}\n", swift_default_provider(path), names.host_binder, names.host_ty, names.host_binder));
        }
        if !owner.functions.is_empty() && owner.functions.iter().all(|s| s.retained().is_some()) {
            let getter = plan.name("getter", path, "");
            let version = swift_retained_functions_version(owner)
                .expect("retained functions have removal provenance");
            out.push_str(&format!("\npublic extension {} {{\n\t{}\tvar {getter}: {assoc} {{ Swift::fatalError(\"retired Kio host provider\") }}\n}}\n", names.host_ty, swift_retained_owner_attribute(path, version)));
        }
        let mut defaults = Vec::new();
        for site in &owner.functions {
            if let Some(message) = retained_host_function_deprecation(*site) {
                let signature = swift_host_signature(*site, path, plan, &row_types)?;
                defaults.push((message, signature));
            }
        }
        if !defaults.is_empty() {
            out.push('\n');
            if let Some(version) = swift_retained_owner_version(owner) {
                out.push_str(&swift_retained_owner_attribute(path, version));
            }
            out.push_str(&format!("public extension {protocol} {{\n"));
            for (message, signature) in defaults {
                out.push_str(&format!(
                    "\t{}\t{signature} {{ Swift::fatalError(\"{message}\") }}\n",
                    super::skin::swift_deprecated_attribute(&message)
                ));
            }
            out.push_str("}\n");
        }
    }
    Ok(out)
}

fn swift_default_provider(path: &str) -> String {
    format!("KioDefaultProvider_{}", encode_host_identity(path))
}

fn swift_provider_storage(path: &str) -> String {
    format!("__kio_provider_{}", encode_source_identity(path))
}

fn swift_retained_owner_version(owner: &SwiftHostOwner<'_>) -> Option<u32> {
    if owner.needs_types() || owner.functions.iter().any(|site| site.retained().is_none()) {
        return None;
    }
    owner
        .bindings
        .iter()
        .filter(|binding| binding.type_arity == 0)
        .filter_map(|binding| match binding.origin {
            BoundaryHostBindingOrigin::Retained { removed_at_version } => Some(removed_at_version),
            BoundaryHostBindingOrigin::Live => None,
        })
        .chain(owner.functions.iter().filter_map(|site| {
            site.retained()
                .map(|metadata| metadata.removed_at_version())
        }))
        .min()
}

fn swift_retained_functions_version(owner: &SwiftHostOwner<'_>) -> Option<u32> {
    if owner.functions.is_empty() || owner.functions.iter().any(|site| site.retained().is_none()) {
        return None;
    }
    owner
        .functions
        .iter()
        .filter_map(|site| site.retained())
        .map(|metadata| metadata.removed_at_version())
        .min()
}

fn swift_retained_scope_version(
    path: &str,
    owners: &BTreeMap<String, SwiftHostOwner<'_>>,
    plan: &SwiftHostNames,
) -> Option<u32> {
    let prefix = format!("{path}/");
    let mut versions = Vec::new();
    for name in &plan.owners {
        if !path.is_empty() && name != path && !name.starts_with(&prefix) {
            continue;
        }
        versions.push(swift_retained_owner_version(&owners[name])?);
    }
    versions.into_iter().min()
}

fn swift_retained_owner_attribute(path: &str, version: u32) -> String {
    let subject = if path.is_empty() {
        "Kio host capabilities".to_owned()
    } else {
        format!("Kio host module `{}`", path.replace('/', "."))
    };
    super::skin::swift_deprecated_attribute(&format!(
        "{subject} is retained only for removed declarations from contract v{version}"
    ))
}

fn swift_parameter_names(site: PreparedBoundaryCallableSite<'_>) -> Vec<String> {
    site.presentation()
        .escaped_parameter_names("arg", host_name_core, |name| {
            !matches!(name, "self" | "super")
        })
        .into_iter()
        .map(|name| swift_ident(&name))
        .collect()
}

// A wider range is a single Product argument. Only a singleton bottom
// slot gives the parameter itself the native type Swift::Never.
fn swift_never_parameters(site: PreparedBoundaryCallableSite<'_>) -> impl Iterator<Item = usize> {
    site.bottom_parameters()
        .filter(|slot| slot.width == 1)
        .map(|slot| slot.parameter)
}

const NEVER_ARGUMENT_TRAP: &str = r#"Swift::fatalError("kio: impossible Never argument")"#;

fn swift_host_signature(
    site: PreparedBoundaryCallableSite<'_>,
    path: &str,
    plan: &SwiftHostNames,
    row_types: &super::rows::SourceTypePresentation<'_, '_>,
) -> Result<String, EmitError> {
    let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
        unreachable!()
    };
    let method = plan.name("function", path, name);
    let mut callable = render_prepared_callable(site, row_types.shapes, "Root")?;
    row_types.callable(
        site,
        &callable.scope.binders,
        "Root",
        &mut callable.param_types,
        &mut callable.ret_type,
    )?;
    // The selected provider's own associated types can be inferred from its
    // requirements. Other owners still refer through the aggregate host.
    let own_prefix = format!("Root.{}.", plan.name("associated", path, ""));
    let own_type = |ty: &str| ty.replace(&own_prefix, "Self.");
    let generic = super::skin::swift_generic_use(&swift_public_method_generics(&callable));
    let public_values = swift_parameter_names(site);
    let mut params = callable
        .param_types
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            format!(
                "_ {}: {}",
                public_values[index],
                escaping_param_ty(&own_type(ty), callable.param_escaping[index])
            )
        })
        .collect::<Vec<_>>();
    params.extend(
        swift_method_type_selectors(&callable)
            .into_iter()
            .map(|(index, ty)| format!("asKioType{index} _: {}.Type", own_type(ty))),
    );
    let ret = if matches!(
        site.plan().facade().use_at(callable.ret_use),
        FacadeUse::Unit { .. }
    ) {
        String::new()
    } else {
        format!(" -> {}", own_type(&callable.ret_type))
    };
    Ok(format!(
        "func {method}{generic}({}){ret}",
        params.join(", ")
    ))
}

fn render_host_namespace(
    parent: &str,
    depth: usize,
    owners: &BTreeMap<String, SwiftHostOwner<'_>>,
    plan: &SwiftHostNames,
    package: &Package<Routed>,
    row_types: &super::rows::SourceTypePresentation<'_, '_>,
    out: &mut String,
) -> Result<(), EmitError> {
    let shapes = row_types.shapes;
    let prepared = row_types.prepared;
    for path in &plan.modules {
        let (prefix, _) = path.rsplit_once('/').unwrap_or(("", path));
        if prefix != parent {
            continue;
        }
        let indent = "\t".repeat(depth);
        if let Some(version) = swift_retained_scope_version(path, owners, plan) {
            out.push_str(&format!(
                "{indent}{}",
                swift_retained_owner_attribute(path, version)
            ));
        }
        out.push_str(&format!(
            "{indent}public enum {} {{\n",
            plan.name("module", path, "")
        ));
        if plan.owners.contains(path) {
            let owner = &owners[path];
            let inner = "\t".repeat(depth + 1);
            if let Some(version) = swift_retained_owner_version(owner) {
                out.push_str(&format!(
                    "{inner}{}",
                    swift_retained_owner_attribute(path, version)
                ));
            }
            if owner.needs_instance() || owner.needs_types() {
                out.push_str(&format!(
                    "{inner}/// Set `Root` to the type you pass to `{}.{}(host:)`.\n",
                    row_types.names.ns, row_types.names.factory
                ));
            }
            out.push_str(&format!(
                "{inner}public protocol {} {{\n{inner}\tassociatedtype Root: {}\n",
                plan.name("protocol", path, ""),
                shapes.host_protocol()
            ));
            for binding in &owner.bindings {
                if binding.type_arity != 0 {
                    continue;
                }
                let assoc = plan.name("type", path, binding.name.name());
                if let BoundaryHostBindingOrigin::Retained { removed_at_version } = binding.origin {
                    let qualified = format!(
                        "{}.{}",
                        binding.name.module_segments().join("."),
                        binding.name.name()
                    );
                    let message = format!(
                        "Kio host type `{qualified}` is retained only for removed host declarations from contract v{removed_at_version}"
                    );
                    // Keep the reference inside the deprecated declaration.
                    // Only Root's selected provider must satisfy the role.
                    // Constraining Self would also restrict alternate providers.
                    let provider = plan.name("associated", path, "");
                    let bounds = swift_host_type_constraints(binding.role)
                        .iter()
                        .map(|bound| format!("Root.{provider}.{assoc}: Swift::{bound}"))
                        .collect::<Vec<_>>();
                    let clause = if bounds.is_empty() {
                        String::new()
                    } else {
                        format!(" where {}", bounds.join(", "))
                    };
                    out.push_str(&format!(
                        "{inner}\t{}{inner}\tassociatedtype {assoc} = {}{clause}\n",
                        super::skin::swift_deprecated_attribute(&message),
                        binding.role.map_or_else(
                            || shapes.global_type("KioUnit"),
                            |role| swift_host_type_default(role).to_owned()
                        )
                    ));
                } else {
                    let entry = prepared
                        .host_binding(&binding.name)
                        .expect("live host binding is prepared");
                    push_doc(
                        out,
                        boundary_docs::host_type(package, entry),
                        &format!("{inner}\t"),
                    );
                    out.push_str(&format!("{inner}\tassociatedtype {assoc}\n"));
                }
            }
            for site in &owner.functions {
                let signature = swift_host_signature(*site, path, plan, row_types)?;
                push_doc(
                    out,
                    boundary_docs::callable(package, *site),
                    &format!("{inner}\t"),
                );
                if let Some(message) = retained_host_function_deprecation(*site) {
                    out.push_str(&format!(
                        "{inner}\t{}{inner}\t{signature}\n",
                        super::skin::swift_deprecated_attribute(&message)
                    ));
                } else {
                    out.push_str(&format!("{inner}\t{signature}\n"));
                }
            }
            out.push_str(&format!("{inner}}}\n"));
        }
        render_host_namespace(path, depth + 1, owners, plan, package, row_types, out)?;
        out.push_str(&format!("{indent}}}\n"));
    }
    Ok(())
}

fn swift_host_type_constraints(role: Option<Role>) -> &'static [&'static str] {
    match role {
        None => &[],
        Some(
            Role::I8
            | Role::I16
            | Role::I32
            | Role::I64
            | Role::I128
            | Role::U8
            | Role::U16
            | Role::U32
            | Role::U64
            | Role::U128,
        ) => &["ExpressibleByIntegerLiteral"],
        Some(Role::F32 | Role::F64) => &["ExpressibleByFloatLiteral"],
        Some(Role::Bool) => &["ExpressibleByBooleanLiteral", "Equatable"],
        Some(Role::Str) => &["ExpressibleByStringLiteral"],
    }
}

fn swift_host_type_default(role: Role) -> &'static str {
    match role {
        Role::F32 | Role::F64 => "Swift::Double",
        Role::Bool => "Swift::Bool",
        Role::Str => "Swift::String",
        _ => "Swift::Int",
    }
}

fn source_param_is_closure(
    plan: &BoundaryFacadePlan,
    slots: &[FacadeUseId],
    source: &crate::backends::boundary_facade::CallableSourceParamLayout,
) -> bool {
    matches!(source.adapter(), CallableSourceParamAdapter::Identity)
        && matches!(&slots[source.facade_slots()], [id] if matches!(plan.use_at(*id), FacadeUse::Function { .. }))
}

pub(super) fn escaping_param_ty(rendered: &str, escaping: bool) -> String {
    if escaping {
        format!("@escaping {rendered}")
    } else {
        rendered.to_owned()
    }
}

/// Keep the first line machine-readable in package and source modes.
fn render_pkg_swift(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::PreparedSwiftShapes,
    literal_shapes: &super::skin::SwiftLiteralContext<'_>,
    names: &SwiftNames,
    export_tree: &ExportTree,
) -> Result<(String, String), EmitError> {
    let mut sources = SwiftSources {
        api: format!(
            "// kio-swift-module: {ns}\n// Generated by Kio — do not edit by hand.\n//\n\
             // In your app target, import {ns} and implement {host} from HostRequirements.swift.\n\
             // Given your host value `app`, write `let pkg = {ns}.{factory}(host: app)`.\n\
             // See Values.swift for the public types.\n\n",
            ns = names.ns,
            host = names.host_ty,
            factory = names.factory,
        ),
        implementation: String::from(
            "// Generated by Kio — do not edit by hand.\n//\n\
             // Internal implementation of the calls in API.swift.\n\n",
        ),
    };
    let owners = swift_host_owners(prepared, shapes);
    let live = owners
        .iter()
        .filter(|(_, owner)| owner.needs_instance())
        .map(|(path, _)| path.as_str())
        .collect::<Vec<_>>();
    let plan = shapes.host_names().expect("Swift emission has host names");
    let binder = &names.host_binder;
    let host = &names.host_ty;
    let handle = &names.handle;
    let factory = &names.factory;
    let state = &mut sources.implementation;
    state.push_str(&format!(
        "final class __KioInstance<{binder}: {host}> {{\n\tlet {HOST_STORAGE_MEMBER}: {binder}\n"
    ));
    for path in &live {
        state.push_str(&format!(
            "\tlet {}: {binder}.{}\n",
            swift_provider_storage(path),
            plan.name("associated", path, "")
        ));
    }
    state.push_str(&format!(
        "\tinit(host: {binder}) {{\n\t\tself.{HOST_STORAGE_MEMBER} = host\n"
    ));
    for path in &live {
        state.push_str(&format!(
            "\t\tself.{} = host.{}\n",
            swift_provider_storage(path),
            plan.name("getter", path, "")
        ));
    }
    state.push_str("\t}\n");
    let api = &mut sources.api;
    api.push_str(&format!(
        "/// Pass your `{host}` implementation to create an independent instance of `{}`.\n",
        names.ns
    ));
    if let [path] = live.as_slice() {
        api.push_str(&format!(
            "/// Reads `host.{}` once and uses that provider for subsequent calls.\n",
            plan.name("getter", path, "").trim_matches('`')
        ));
    } else if !live.is_empty() {
        api.push_str("/// Reads each required provider once and uses it for subsequent calls.\n");
    }
    let roots = export_tree
        .value_children()
        .map(|(selector, _)| names.export_value(std::slice::from_ref(selector)))
        .collect::<Vec<_>>();
    match roots.as_slice() {
        [] => api.push_str("/// This package exports no functions.\n"),
        [property] => api.push_str(&format!(
            "/// Call exported functions through the returned package's `{}` property.\n",
            property.trim_matches('`')
        )),
        _ => api.push_str("/// Choose a module on the returned package to call its functions.\n"),
    }
    api.push_str(&format!(
        "public func {factory}<{binder}: {host}>(host: {binder}) -> {handle}<{binder}> {{\n\
         \treturn {handle}<{binder}>(__KioInstance(host: host))\n}}\n\n"
    ));
    api.push_str(&format!(
        "/// Obtain an instance from `{}.{factory}(host:)`.\n",
        names.ns
    ));
    if !roots.is_empty() {
        api.push_str("/// A module you keep retains the host and remains callable after this handle goes out of scope.\n");
    }
    api.push_str(&format!(
        "public final class {handle}<{binder}: {host}> {{\n"
    ));
    render_export_ns_type_rec(
        package,
        export_tree,
        &mut Vec::new(),
        prepared,
        shapes,
        names,
        &mut sources,
    )?;
    sources.api.push_str("}\n");
    let module_pieces: Result<Vec<String>, EmitError> =
        crate::maybe_into_par_iter!(package.modules().collect::<Vec<_>>())
            .map(|(module_key, entry)| {
                render_module_fns(module_key, entry, package, prepared, shapes, literal_shapes)
            })
            .collect();
    let mut pieces = module_pieces?;
    pieces.sort();
    for piece in pieces {
        sources.implementation.push_str(&piece);
    }
    sources.implementation.push_str("}\n");
    Ok((sources.api, sources.implementation))
}

struct SwiftSources {
    api: String,
    implementation: String,
}

/// One namespace segment in the export tree.
#[derive(Default)]
struct ExportTree {
    children: BTreeMap<FacadeSelector, ExportTree>,
    exports: Vec<ExportEntry>,
    aliases: Vec<ExportAlias>,
    stages: BTreeMap<BoundaryFacadeSiteId, Vec<super::stages::StageAlias>>,
    structures: BTreeMap<BoundaryFacadeSiteId, Vec<super::stages::StructuralAlias>>,
    alias_stages: BTreeMap<QualifiedTypeName, Vec<super::stages::StageAlias>>,
    has_value: bool,
}

impl ExportTree {
    fn value_children(&self) -> impl Iterator<Item = (&FacadeSelector, &Self)> {
        self.children.iter().filter(|(_, child)| child.has_value)
    }
}

struct ExportEntry {
    leaf: String,
    site: BoundaryFacadeSiteId,
    method: String,
}

#[derive(Clone)]
struct ExportAlias {
    name: QualifiedTypeName,
    arity: usize,
    is_nominal: bool,
    is_host_carrier: bool,
    is_stage: bool,
    retained: bool,
}

fn collect_export_namespaces(
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::PreparedSwiftShapes<'_>,
    rows: &super::rows::SourceAliases,
) -> Result<ExportTree, EmitError> {
    let mut root = ExportTree::default();
    for (name, arity, is_stage, retained) in rows.names() {
        export_ns_node(&mut root, &name.module_segments().join("/"), false)
            .aliases
            .push(ExportAlias {
                name: name.clone(),
                arity,
                is_nominal: false,
                is_host_carrier: false,
                is_stage,
                retained,
            });
    }
    for (alias, stages) in rows.stages(package) {
        export_ns_node(&mut root, &alias.module_segments().join("/"), false)
            .alias_stages
            .insert(alias.clone(), stages);
    }
    for binding in shapes.parameterized_host_bindings() {
        let name = &binding.name;
        export_ns_node(&mut root, &name.module_segments().join("/"), false)
            .aliases
            .push(ExportAlias {
                name: name.clone(),
                arity: binding.type_arity,
                is_nominal: false,
                is_host_carrier: true,
                is_stage: false,
                retained: matches!(binding.origin, BoundaryHostBindingOrigin::Retained { .. }),
            });
    }
    for newtype in prepared
        .public_newtypes()
        .chain(prepared.retained_public_newtypes())
    {
        export_ns_node(
            &mut root,
            &newtype.name().module_segments().join("/"),
            false,
        )
        .aliases
        .push(ExportAlias {
            name: newtype.name().clone(),
            arity: newtype.type_params().len(),
            is_nominal: true,
            is_host_carrier: false,
            is_stage: false,
            retained: prepared.retained_public_newtype(newtype.name()).is_some(),
        });
    }
    for site in prepared.sites() {
        let module = site.site().module_segments().join("/");
        let display = super::stages::project(package, site, |name| rows.visible(site, name))
            .map_err(|error| EmitError::internal(error.to_string()))?;
        let structures = super::stages::select_structures(site.site(), site.plan(), &display);
        if !structures.is_empty() {
            export_ns_node(&mut root, &module, false)
                .structures
                .insert(site.site().clone(), structures);
        }
        let stages = super::stages::select(site.site(), site.plan(), &display);
        if !stages.is_empty() {
            export_ns_node(&mut root, &module, false)
                .stages
                .insert(site.site().clone(), stages);
        }
        let BoundaryFacadeSiteOwner::ExportedFunction { name } = site.site().owner() else {
            continue;
        };
        let node = export_ns_node(&mut root, &module, true);
        node.exports.push(ExportEntry {
            leaf: name.clone(),
            site: site.site().clone(),
            method: module_fn_method_name(&module, name),
        });
    }
    Ok(root)
}

fn export_ns_node<'t>(
    root: &'t mut ExportTree,
    module_key: &str,
    has_value: bool,
) -> &'t mut ExportTree {
    let mut node = root;
    for seg in module_key.split('/') {
        node = node
            .children
            .entry(FacadeSelector::Module(seg.to_owned()))
            .or_default();
        node.has_value |= has_value;
    }
    node
}

/// The Swift method name on the package handle for a module fn.
fn module_fn_method_name(module_key: &str, leaf: &str) -> String {
    if !module_key.contains('_') && !leaf.contains('_') {
        return format!(
            "{MODULE_FN_MEMBER_PREFIX}{}_{leaf}",
            module_key.replace('/', "_")
        );
    }
    format!(
        "{MODULE_FN_MEMBER_PREFIX}KioItem_{}__{leaf}",
        encode_source_identity(module_key)
    )
}

/// The exact Swift class name for one role-bearing export-namespace path.
pub(super) fn export_ns_type_name(path: &[FacadeSelector]) -> String {
    if path.is_empty() {
        "ExportNs".to_owned()
    } else {
        let components: Vec<String> = path
            .iter()
            .map(|selector| {
                let role = match selector {
                    FacadeSelector::Module(_) => "M",
                    FacadeSelector::Type(_) => "T",
                };
                format!("{role}_{}", encode_host_identity(selector.source()))
            })
            .collect();
        format!("ExportNs_{}", components.join("__"))
    }
}

pub(super) fn swift_export_selector_claims(path: &[FacadeSelector]) -> [PublicNameClaim; 2] {
    let (selector, parent) = path
        .split_last()
        .expect("a Swift export selector has a parent");
    let parent = export_ns_type_name(parent);
    let id = export_ns_type_name(path);
    let mut value = host_name_core(selector.source());
    if let Some((index, first)) = value.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        value.replace_range(index..index + 1, &first.to_ascii_lowercase().to_string());
    }
    let is_module = matches!(selector, FacadeSelector::Module(_));
    [
        PublicNameClaim {
            id: format!("swift-export-type:{id}"),
            scope: format!("swift-export-type:{parent}"),
            preferred: swift_type_stem(selector.source()),
            is_module,
            is_source: true,
            forbidden_keys: BTreeSet::new(),
        },
        PublicNameClaim {
            id: format!("swift-export-value:selector:{id}"),
            scope: format!("swift-export-value:{parent}"),
            preferred: value,
            is_module,
            is_source: true,
            forbidden_keys: BTreeSet::new(),
        },
    ]
}

pub(super) fn swift_export_callable_claim(path: &[FacadeSelector], leaf: &str) -> PublicNameClaim {
    let parent = export_ns_type_name(path);
    PublicNameClaim {
        id: format!("swift-export-value:call:{parent}:{leaf}"),
        scope: format!("swift-export-value:{parent}"),
        preferred: host_name_core(leaf),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

pub(super) fn swift_export_alias_claim(path: &[FacadeSelector], leaf: &str) -> PublicNameClaim {
    let parent = export_ns_type_name(path);
    PublicNameClaim {
        id: format!("swift-export-alias:{parent}:{leaf}"),
        scope: format!("swift-export-type:{parent}"),
        preferred: swift_type_stem(leaf),
        is_module: false,
        is_source: true,
        forbidden_keys: BTreeSet::new(),
    }
}

pub(super) fn swift_host_carrier_claim(path: &[FacadeSelector], leaf: &str) -> PublicNameClaim {
    let mut claim = swift_export_alias_claim(path, leaf);
    claim.id = format!("swift-host-carrier:{}:{leaf}", export_ns_type_name(path));
    claim
}

pub(super) fn swift_nominal_constructor_claim(
    path: &[FacadeSelector],
    leaf: &str,
) -> PublicNameClaim {
    let mut claim = swift_export_alias_claim(path, leaf);
    claim.id = format!(
        "swift-nominal-constructor:{}:{leaf}",
        export_ns_type_name(path)
    );
    claim.preferred.push_str("Constructor");
    claim.is_source = false;
    claim
}

pub(super) fn swift_stage_companion_claims(
    path: &[FacadeSelector],
    leaf: &str,
) -> [PublicNameClaim; 2] {
    let parent = export_ns_type_name(path);
    ["Implementation", "Specialized"].map(|companion| PublicNameClaim {
        id: format!("swift-source-stage:{parent}:{leaf}:{companion}"),
        scope: format!("swift-export-type:{parent}"),
        preferred: format!("{}{companion}", swift_type_stem(leaf)),
        is_module: false,
        is_source: false,
        forbidden_keys: BTreeSet::new(),
    })
}

fn allocate_swift_top_level(
    names: &mut SwiftNames,
    tree: &ExportTree,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<(), EmitError> {
    enum StageOwner {
        Site(BoundaryFacadeSiteId),
        Alias(QualifiedTypeName),
    }
    #[derive(Default)]
    struct ContextClaims {
        stages: Vec<(StageOwner, super::stages::StageAlias, [String; 3])>,
        structures: Vec<(BoundaryFacadeSiteId, super::stages::StructuralAlias, String)>,
    }
    struct AliasClaims {
        alias: ExportAlias,
        id: String,
        stages: Option<[String; 2]>,
        constructor: Option<String>,
    }
    fn visit(
        node: &ExportTree,
        path: &mut Vec<FacadeSelector>,
        claims: &mut Vec<PublicNameClaim>,
        paths: &mut Vec<(Vec<FacadeSelector>, bool)>,
        sites: &mut Vec<(BoundaryFacadeSiteId, String)>,
        aliases: &mut Vec<AliasClaims>,
        contexts: &mut ContextClaims,
    ) {
        for entry in &node.exports {
            let claim = swift_export_callable_claim(path, &entry.leaf);
            sites.push((entry.site.clone(), claim.id.clone()));
            claims.push(claim);
        }
        for alias in &node.aliases {
            let claim = if alias.is_host_carrier {
                swift_host_carrier_claim(path, alias.name.name())
            } else if alias.is_nominal {
                path.push(FacadeSelector::Type(alias.name.name().to_owned()));
                let [claim, _] = swift_export_selector_claims(path);
                path.pop();
                claim
            } else {
                swift_export_alias_claim(path, alias.name.name())
            };
            let companions = alias.is_stage.then(|| {
                let stage = swift_stage_companion_claims(path, alias.name.name());
                let ids = stage.clone().map(|claim| claim.id);
                claims.extend(stage);
                ids
            });
            let constructor = (alias.arity != 0 && (alias.is_nominal || alias.is_host_carrier))
                .then(|| {
                    let constructor = swift_nominal_constructor_claim(path, alias.name.name());
                    let id = constructor.id.clone();
                    claims.push(constructor);
                    id
                });
            aliases.push(AliasClaims {
                alias: alias.clone(),
                id: claim.id.clone(),
                stages: companions,
                constructor,
            });
            claims.push(claim);
        }
        for (site, selected) in &node.structures {
            for alias in selected {
                let claim = alias.claim(path);
                contexts
                    .structures
                    .push((site.clone(), alias.clone(), claim.id.clone()));
                claims.push(claim);
            }
        }
        for (site, selected) in &node.stages {
            for stage in selected {
                let staged = stage.claims(path);
                contexts.stages.push((
                    StageOwner::Site(site.clone()),
                    stage.clone(),
                    staged.clone().map(|claim| claim.id),
                ));
                claims.extend(staged);
            }
        }
        for (alias, selected) in &node.alias_stages {
            for stage in selected {
                let staged = stage.claims(path);
                contexts.stages.push((
                    StageOwner::Alias(alias.clone()),
                    stage.clone(),
                    staged.clone().map(|claim| claim.id),
                ));
                claims.extend(staged);
            }
        }
        for (selector, child) in &node.children {
            path.push(selector.clone());
            let [ty, value] = swift_export_selector_claims(path);
            claims.push(ty);
            if child.has_value {
                claims.push(value);
            }
            paths.push((path.clone(), child.has_value));
            visit(child, path, claims, paths, sites, aliases, contexts);
            path.pop();
        }
    }
    let mut claims = Vec::new();
    let mut paths = Vec::new();
    let mut sites = Vec::new();
    let mut aliases = Vec::new();
    let mut contexts = ContextClaims::default();
    visit(
        tree,
        &mut Vec::new(),
        &mut claims,
        &mut paths,
        &mut sites,
        &mut aliases,
        &mut contexts,
    );
    let reserved = claims
        .iter()
        .filter(|claim| claim.scope.starts_with("swift-export-type:"))
        .map(|claim| {
            (
                claim.scope.clone(),
                BTreeSet::from([
                    "Type".to_owned(),
                    "Protocol".to_owned(),
                    names.host_binder.clone(),
                ]),
            )
        })
        .collect();
    let allocated = allocate_public_names(
        &claims,
        history,
        &reserved,
        |name| name.trim_end_matches('_').to_owned(),
        str::to_owned,
        |name, index| Some(format!("{name}{}", "_".repeat(index + 1))),
    )
    .map_err(EmitError::internal)?;
    for (path, has_value) in paths {
        let id = export_ns_type_name(&path);
        names.export_types.insert(
            path.clone(),
            swift_ident(&allocated[&format!("swift-export-type:{id}")]),
        );
        if has_value {
            names.export_values.insert(
                path,
                swift_ident(&allocated[&format!("swift-export-value:selector:{id}")]),
            );
        }
    }
    for (site, id) in sites {
        names
            .export_methods
            .insert(site, swift_ident(&allocated[&id]));
    }
    for AliasClaims {
        alias,
        id,
        stages,
        constructor,
    } in aliases
    {
        let leaf = swift_ident(&allocated[&id]);
        let inventory = if alias.is_host_carrier {
            &mut names.host_carriers
        } else if alias.is_nominal {
            &mut names.nominal_aliases
        } else {
            &mut names.source_aliases
        };
        inventory.insert(
            alias.name,
            SwiftAliasName {
                leaf,
                arity: alias.arity,
                retained: alias.retained,
                stage_companions: stages.map(|ids| ids.map(|id| swift_ident(&allocated[&id]))),
                constructor: constructor.map(|id| swift_ident(&allocated[&id])),
            },
        );
    }
    for (site, mut alias, id) in contexts.structures {
        alias.leaf = swift_ident(&allocated[&id]);
        names
            .structural_aliases
            .entry(site)
            .or_default()
            .push(alias);
    }
    for (owner, mut stage, ids) in contexts.stages {
        let [leaf, implementation, specialized] = ids.map(|id| swift_ident(&allocated[&id]));
        stage.allocate(leaf, implementation, specialized);
        match owner {
            StageOwner::Site(site) => names.stage_aliases.entry(site).or_default().push(stage),
            StageOwner::Alias(alias) => names
                .source_alias_stages
                .entry(alias)
                .or_default()
                .push(stage),
        }
    }

    Ok(())
}

/// Every callable receiver retains the same instance. The instance owns
/// the providers and execution methods, but no handle or child receiver.
/// A receiver can therefore escape independently without an ARC cycle.
fn render_export_ns_type_rec(
    package: &Package<Routed>,
    node: &ExportTree,
    path: &mut Vec<FacadeSelector>,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::PreparedSwiftShapes,
    names: &SwiftNames,
    sources: &mut SwiftSources,
) -> Result<(), EmitError> {
    let indent = "\t".repeat(path.len() + 1);
    let instance = format!("__KioInstance<{}>", names.host_binder);
    if path.is_empty() || node.has_value {
        let api = &mut sources.api;
        api.push_str(&format!(
            "{indent}private let {INSTANCE_MEMBER}: {instance}\n"
        ));
        for (selector, child) in node.value_children() {
            path.push(selector.clone());
            let module = path
                .iter()
                .map(FacadeSelector::source)
                .collect::<Vec<_>>()
                .join("/");
            let hint = if child.exports.is_empty() {
                format!("Choose a module under `{module}` to call its functions.")
            } else {
                format!("Call the functions exported by the `{module}` module.")
            };
            api.push_str(&format!(
                "{indent}/// {hint}\n{indent}public let {}: {}\n",
                names.export_value(path),
                names.export_type(path)
            ));
            path.pop();
        }
        api.push_str(&format!(
            "\n{indent}init(_ instance: {instance}) {{\n{indent}\tself.{INSTANCE_MEMBER} = instance\n"
        ));
        for (selector, _) in node.value_children() {
            path.push(selector.clone());
            api.push_str(&format!(
                "{indent}\tself.{} = {}(instance)\n",
                names.export_value(path),
                names.export_type(path)
            ));
            path.pop();
        }
        api.push_str(&format!("{indent}}}\n"));
        for entry in &node.exports {
            let method = render_export_method(
                package,
                entry,
                prepared,
                shapes,
                names,
                &mut sources.implementation,
            )?;
            api.push('\n');
            for line in method.lines() {
                api.push_str(&indent);
                api.push_str(line);
                api.push('\n');
            }
        }
    }
    for (selector, child) in &node.children {
        path.push(selector.clone());
        let ty = names.export_type(path);
        let kind = if child.has_value {
            "final class"
        } else {
            "enum"
        };
        sources
            .api
            .push_str(&format!("\n{indent}public {kind} {ty} {{\n"));
        render_export_ns_type_rec(package, child, path, prepared, shapes, names, sources)?;
        sources.api.push_str(&format!("{indent}}}\n"));
        path.pop();
    }
    Ok(())
}

/// A value stage opens just its own parameter group. The last slot
/// is the entire remaining tail, even after a discarded parameter.
fn swift_stage_bindings<'a>(
    argument: &str,
    names: impl ExactSizeIterator<Item = Option<&'a str>>,
) -> String {
    let width = names.len();
    let mut bindings = String::new();
    if width > 1 {
        bindings.push_str(&format!(
            "let {argument}_slots = kioProductSlots({argument}, {width}); "
        ));
    }
    for (index, name) in names.enumerate() {
        let value = if width == 1 {
            argument.to_owned()
        } else {
            format!("{argument}_slots[{index}]")
        };
        if let Some(name) = name {
            bindings.push_str(&format!("let {name}: Any = {value}; _ = {name}; "));
        } else {
            bindings.push_str(&format!("_ = {value}; "));
        }
    }
    bindings
}

fn swift_product_expression(values: &[String], witnesses: &[String]) -> String {
    assert_eq!(
        values.len(),
        witnesses.len(),
        "each Swift product slot has its exact type witness"
    );
    format!(
        "__kioProduct([{}], [{}])",
        values.join(", "),
        witnesses.join(", ")
    )
}

fn prepared_public_to_body_args(
    render: PreparedSwiftRender<'_, '_>,
    slots: &[FacadeUseId],
    layout: &CallableValueStageLayout,
    public_values: &[String],
    scope: &SwiftFacadeScope,
    _depth: usize,
) -> Result<Vec<String>, EmitError> {
    if slots.len() != layout.facade_slot_count()
        || public_values.len() != layout.public_parameter_count()
    {
        return Err(EmitError::internal(
            "Swift prepared public/source stage alignment drift",
        ));
    }
    if layout.public_params().is_empty() && layout.body_abi_arity() == 1 {
        return Ok(vec![format!("{}()", render.shapes.global_type("KioUnit"))]);
    }
    layout
        .public_params()
        .iter()
        .zip(public_values)
        .map(|(source, value)| {
            let ty = render_prepared_source_param_type(
                render,
                slots,
                source,
                scope,
                render.shapes.host_binder(),
            )?;
            Ok(format!("(({value} as {ty}) as Any)"))
        })
        .collect()
}

/// Open the hidden type stages retained by one nominal existential packet,
/// then invoke its continuation at the exact payload type.
fn render_existential_continuation(
    types: &super::value::Types<'_, '_>,
    mut current: crate::backends::value_plan::ValueUseId,
    scope: &super::value::Scope,
    continuation: &str,
    packet: &str,
) -> Result<String, EmitError> {
    let mut scope = scope.clone();
    let mut advanced = continuation.to_owned();
    let mut index = 0;
    while let ValueUse::Forall { binder, result } = types.plan.use_at(current) {
        let witness = format!("{packet}.witnesses[{index}]");
        scope.insert(*binder, witness.clone());
        advanced = format!("__kioAdvance({advanced}, {witness})");
        current = *result;
        index += 1;
    }
    if !matches!(types.plan.use_at(current), ValueUse::Function { .. }) {
        return Err(EmitError::internal(
            "Swift existential continuation lost its typed value stage",
        ));
    }
    let witness = types.witness(current, &scope, types.shapes.host_binder())?;
    Ok(format!(
        "{{ () -> Any in precondition({packet}.witnesses.count == {index}); let __kioContinuation: Any = {advanced}; return __kioChecked({witness}, as: (any __KioFunctionWitness).self).invoke(__kioContinuation, {packet}.payload) }}()"
    ))
}

fn render_existential_projection(
    types: &super::value::Types<'_, '_>,
    root: crate::backends::value_plan::ValueUseId,
    scope: &super::value::Scope,
    host: &str,
    target: &str,
) -> Result<String, EmitError> {
    let mut scope = scope.clone();
    let mut current = root;
    let mut stages = Vec::new();
    while let ValueUse::Forall { binder, result } = types.plan.use_at(current) {
        let witness = types.witness(current, &scope, host)?;
        let argument = format!("__kioSelected{}", stages.len());
        scope.insert(*binder, argument.clone());
        stages.push((witness, argument));
        current = *result;
    }
    let ValueUse::Function { domain, .. } = types.plan.use_at(current) else {
        return Err(EmitError::internal(
            "Swift existential projection lost its continuation stage",
        ));
    };
    let call = render_existential_continuation(
        types,
        *domain,
        &scope,
        "__kioContinuation",
        "__kioPacket",
    )?;
    let witness = types.witness(current, &scope, host)?;
    let mut body = format!(
        "__kioChecked({witness}, as: (any __KioFunctionWitness).self).construct {{ __kioContinuation in return {call} }}"
    );
    for (witness, argument) in stages.into_iter().rev() {
        body = format!(
            "__kioChecked({witness}, as: (any __KioForallWitness).self).construct {{ {argument} in return {body} }}"
        );
    }
    Ok(format!(
        "{{ () -> Any in let __kioPacket = __kioChecked(__kioChecked({target}, as: (any __KioNominalValue).self).__kioValue, as: __KioExistential.self); return {body} }}()"
    ))
}

/// Render one exported method from its exact prepared callable plan and paired
/// source execution layout.
fn render_export_method(
    package: &Package<Routed>,
    entry: &ExportEntry,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::PreparedSwiftShapes,
    names: &SwiftNames,
    implementation: &mut String,
) -> Result<String, EmitError> {
    let site = prepared_site(prepared, &entry.site)?;
    let execution = live_execution(site)?;
    let render = PreparedSwiftRender {
        site,
        plan: site.plan().facade(),
        shapes,
    };
    let mut callable = render_prepared_callable(site, shapes, shapes.host_binder())?;
    let row_types = super::rows::SourceTypePresentation {
        prepared,
        shapes,
        names,
    };
    row_types.callable(
        site,
        &callable.scope.binders,
        shapes.host_binder(),
        &mut callable.param_types,
        &mut callable.ret_type,
    )?;
    let generic = super::skin::swift_generic_use(&swift_public_method_generics(&callable));
    let public_values = swift_parameter_names(site);
    let mut params = callable
        .param_types
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            format!(
                "_ {}: {}",
                public_values[index],
                escaping_param_ty(ty, callable.param_escaping[index])
            )
        })
        .collect::<Vec<_>>();
    // Forward the type arguments explicitly, including those absent from
    // the value slots. The public dispatcher keeps its normal inference.
    let mut implementation_params = params.clone();
    let mut arguments = public_values.clone();
    for ty in &callable.generic_params {
        implementation_params.push(format!("_: {ty}.Type"));
        arguments.push(format!("{ty}.self"));
    }
    params.extend(
        swift_method_type_selectors(&callable)
            .into_iter()
            .map(|(index, ty)| format!("asKioType{index} _: {ty}.Type = {ty}.self")),
    );
    let mut public_cursor = 0usize;
    let mut stage_body_args = Vec::<Vec<String>>::new();
    let semantic_entry = site.plan().entry();
    for (semantic, runtime) in semantic_entry
        .head_stages
        .iter()
        .zip(execution.head_stages())
    {
        match (semantic, runtime) {
            (BoundaryCallableHeadStage::Type { .. }, CallableExecutionStage::Type { .. }) => {
                stage_body_args.push(Vec::new());
            }
            (BoundaryCallableHeadStage::Value { slots }, CallableExecutionStage::Value(layout)) => {
                let end = public_cursor + layout.public_parameter_count();
                let values = public_values.get(public_cursor..end).ok_or_else(|| {
                    EmitError::internal("Swift export left its public parameter range")
                })?;
                stage_body_args.push(prepared_public_to_body_args(
                    render,
                    slots,
                    layout,
                    values,
                    &callable.scope,
                    0,
                )?);
                public_cursor = end;
            }
            _ => {
                return Err(EmitError::internal(
                    "Swift export semantic/runtime stage kind drift",
                ));
            }
        }
    }
    if public_cursor != public_values.len() {
        return Err(EmitError::internal(
            "Swift export did not consume its exact public parameters",
        ));
    }

    let values = prepared_values(render);
    let witness_scope = callable
        .scope
        .binders
        .iter()
        .map(|(binder, ty)| (*binder, format!("__KioNativeWitness<{ty}>()")))
        .collect::<super::value::Scope>();
    let internal = {
        let method = &entry.method;
        let mut applied = format!("self.{method}()");
        let mut current = values.plan.root();
        for (runtime, args) in execution.head_stages().iter().zip(&stage_body_args) {
            match (runtime, values.plan.use_at(current)) {
                (CallableExecutionStage::Type { .. }, ValueUse::Forall { binder, result }) => {
                    applied = format!("__kioAdvance({applied}, {})", witness_scope[binder]);
                    current = *result;
                }
                (CallableExecutionStage::Value(_), ValueUse::Function { domain, result, .. }) => {
                    let parts =
                        values
                            .plan
                            .right_spine_parts(*domain, args.len(), FacadeKind::Product);
                    let witnesses = parts
                        .into_iter()
                        .map(|id| values.witness(id, &witness_scope, values.shapes.host_binder()))
                        .collect::<Result<Vec<_>, _>>()?;
                    let domain = if args.is_empty() {
                        format!("{}()", shapes.global_type("KioUnit"))
                    } else {
                        format!(
                            "__kioProduct([{}], [{}])",
                            args.join(", "),
                            witnesses.join(", ")
                        )
                    };
                    let witness =
                        values.witness(current, &witness_scope, values.shapes.host_binder())?;
                    applied = format!(
                        "__kioChecked({witness}, as: (any __KioFunctionWitness).self).invoke({applied}, {domain})"
                    );
                    current = *result;
                }
                _ => {
                    return Err(EmitError::internal(
                        "Swift export execution disagrees with its canonical value stages",
                    ));
                }
            }
        }
        applied
    };
    let method_name = names.export_method(&entry.site);
    let returned = if matches!(
        site.plan().facade().use_at(callable.ret_use),
        FacadeUse::Unit { .. }
    ) {
        format!("_ = {internal}; return {}()", shapes.global_type("KioUnit"))
    } else {
        let ty = render_prepared_use(
            render,
            callable.ret_use,
            &callable.scope,
            shapes.host_binder(),
        )?;
        format!("return __kioChecked({internal}, as: ({ty}).self)")
    };
    let body = if let Some(index) = swift_never_parameters(site).next() {
        // No caller can finish evaluating this argument. The type annotation
        // checks the selected binding even though the switch has a default.
        let value = &public_values[index];
        format!("switch {value} as Swift::Never {{ default: {NEVER_ARGUMENT_TRAP} }}")
    } else {
        let dispatch = format!("__kio_call{}", entry.method);
        implementation.push_str(&format!(
            "\tfunc {dispatch}{generic}({}) -> {} {{\n\t\t{returned}\n\t}}\n",
            implementation_params.join(", "),
            callable.ret_type,
        ));
        format!(
            "return self.{INSTANCE_MEMBER}.{dispatch}({})",
            arguments.join(", ")
        )
    };
    let mut out = String::new();
    let comment = boundary_docs::callable(package, site);
    push_doc(&mut out, comment, "");
    if let Some(width) = site
        .plan()
        .returned_product_width()
        .filter(|&width| width >= 3)
    {
        if comment.is_some() {
            out.push_str("///\n");
        }
        out.push_str(&format!(
            "/// Read the {width} fields with `result.asTuple{width}()`.\n"
        ));
    }
    out.push_str(&format!(
        "public func {method_name}{generic}({}) -> {} {{\n\t{body}\n}}\n",
        params.join(", "),
        callable.ret_type,
    ));
    Ok(out)
}

pub(super) fn push_doc(out: &mut String, comment: Option<&crate::ast::DocComment>, indent: &str) {
    if let Some(comment) = comment {
        doc::push_line_comments(
            out,
            &doc::render(comment, doc::Dialect::SwiftDoc),
            indent,
            "///",
        );
    }
}

/// A Kio identifier as a Swift identifier (keyword-escaped).
pub(super) fn swift_ident(s: &str) -> String {
    if super::skin::is_swift_keyword(s) {
        format!("`{s}`")
    } else {
        s.to_owned()
    }
}

/// Render module functions as instance methods.
fn render_module_fns(
    module_key: &str,
    entry: &crate::pass::resolve::ModuleEntry<Routed>,
    package: &Package<Routed>,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &super::skin::PreparedSwiftShapes,
    literal_shapes: &super::skin::SwiftLiteralContext<'_>,
) -> Result<String, EmitError> {
    let selective_imports = build_selective_imports(&entry.module, package);
    let qualified_imports = build_qualified_imports(&entry.module.imports);
    let mut out = String::new();
    let mut emitter = BodyEmitter::new(
        module_key,
        &selective_imports,
        &qualified_imports,
        prepared,
        shapes,
        literal_shapes,
    );
    for item in &entry.module.items {
        if let crate::ast::Item::FnDef(f) = item {
            emitter.fresh = 0;
            let method = module_fn_method_name(module_key, &f.name);
            let full_type = f.sig.signature_ty(f.ret.clone(), f.meta.span);
            let body = emitter.callable_value(&f.sig, &full_type, &f.body)?;
            out.push_str(&format!(
                "\tfunc {method}() -> Any {{\n\t\treturn {body}\n\t}}\n"
            ));
        }
    }
    out.push_str(&emitter.witness_factories);
    Ok(out)
}

fn value_group_arities(sig: &crate::ast::Signature<Routed>) -> Vec<usize> {
    let arities: Vec<usize> = sig
        .canonical_groups()
        .into_iter()
        .filter_map(|group| match group {
            crate::ast::SignatureGroupRef::Value(params) => Some(
                params
                    .iter()
                    .filter(|p| matches!(p, crate::ast::SignatureParam::Value(_)))
                    .count(),
            ),
            crate::ast::SignatureGroupRef::Type(_) => None,
        })
        .collect();
    if arities.is_empty() { vec![0] } else { arities }
}

type SelectiveImports = BTreeMap<String, (String, String)>;
type QualifiedImports = BTreeMap<String, String>;

fn build_qualified_imports(imports: &[crate::ast::Import]) -> QualifiedImports {
    let mut out = BTreeMap::new();
    for u in imports {
        if let crate::ast::ImportKind::Qualified { path, alias } = &u.kind {
            let path_str = path
                .segments
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("/");
            out.insert(alias.clone(), path_str);
        }
    }
    out
}

fn build_selective_imports(
    importer: &crate::ast::Module<Routed>,
    package: &Package<Routed>,
) -> SelectiveImports {
    crate::backends::selective_module_fn_import_owners(importer, package)
}

/// Walks a module fn body and renders Swift expression source over the
/// universal erased value model (`Any`). The enclosing method's `self` is
/// the package handle, so host / module calls reach the reserved host storage
/// member / `self.<method>`.
struct BodyEmitter<'a, 'p> {
    locals: Vec<String>,
    local_types: HashMap<String, Type<Routed>>,
    type_binders: Vec<(crate::ast::TypeParam, String)>,
    witness_names: HashMap<String, String>,
    witness_factories: String,
    fresh: usize,
    module_key: &'a str,
    selective_imports: &'a SelectiveImports,
    qualified_imports: &'a QualifiedImports,
    prepared: &'a PreparedBoundaryCallableSites,
    facade_shapes: &'a super::skin::PreparedSwiftShapes<'p>,
    shapes: &'a super::skin::SwiftLiteralContext<'p>,
}

impl<'a, 'p> BodyEmitter<'a, 'p> {
    fn new(
        module_key: &'a str,
        selective_imports: &'a SelectiveImports,
        qualified_imports: &'a QualifiedImports,
        prepared: &'a PreparedBoundaryCallableSites,
        facade_shapes: &'a super::skin::PreparedSwiftShapes<'p>,
        shapes: &'a super::skin::SwiftLiteralContext<'p>,
    ) -> Self {
        BodyEmitter {
            locals: Vec::new(),
            local_types: HashMap::new(),
            type_binders: Vec::new(),
            witness_names: HashMap::new(),
            witness_factories: String::new(),
            fresh: 0,
            module_key,
            selective_imports,
            qualified_imports,
            prepared,
            facade_shapes,
            shapes,
        }
    }

    fn fresh_name(&mut self, class: &str) -> String {
        let index = self.fresh;
        self.fresh += 1;
        format!("__kio_{class}{index}")
    }

    fn expr_type(&self, expr: &Expr<Routed>) -> Option<Type<Routed>> {
        let type_params = self
            .type_binders
            .iter()
            .map(|(param, _)| param.clone())
            .collect::<Vec<_>>();
        RoutedBodyTypes {
            package: self.shapes.package(),
            module: &self.shapes.package().module(self.module_key)?.module,
            type_params: &type_params,
            values: &self.local_types,
        }
        .value_type(expr)
    }

    fn value_plan(&self, ty: &Type<Routed>) -> Result<ValuePlan, EmitError> {
        let module = &self
            .shapes
            .package()
            .module(self.module_key)
            .expect("a routed Swift body belongs to a package module")
            .module;
        let ambient = self
            .type_binders
            .iter()
            .map(|(param, _)| param.clone())
            .collect::<Vec<_>>();
        ValuePlan::from_routed_type(self.shapes.package(), module, &ambient, ty).map_err(|error| {
            EmitError::internal(format!("Swift body value planning failed: {error}"))
        })
    }

    fn witness(&mut self, ty: &Type<Routed>) -> Result<String, EmitError> {
        let plan = self.value_plan(ty)?;
        let scope: super::value::Scope = plan
            .ambient_binders()
            .iter()
            .copied()
            .zip(self.type_binders.iter().map(|(_, value)| value.clone()))
            .collect();
        let types = super::value::Types {
            plan: &plan,
            shapes: self.facade_shapes,
            retained_nominals: None,
            origin: BoundaryFacadeSupportOrigin::Live,
        };
        self.planned_witness(&types, plan.root(), &scope)
    }

    fn planned_witness(
        &mut self,
        types: &super::value::Types<'_, '_>,
        root: crate::backends::value_plan::ValueUseId,
        scope: &super::value::Scope,
    ) -> Result<String, EmitError> {
        let plan = types.plan;
        let host = self.facade_shapes.host_binder();
        if !matches!(
            plan.use_at(root),
            ValueUse::Product { .. }
                | ValueUse::Sum { .. }
                | ValueUse::Function { .. }
                | ValueUse::Apply { .. }
                | ValueUse::Forall { .. }
        ) {
            return types.witness(root, scope, host);
        }

        // Two alpha-equivalent recipes build the same witness only when each
        // invocation supplies its own lexical witnesses in the same order.
        let ambient = scope.keys().copied().collect::<Vec<_>>();
        let identity = plan.identity(root, &ambient);
        let captures = plan.free_binders(root, &ambient);
        let index = self.witness_names.len();
        let name = match self.witness_names.entry(identity) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let name = format!(
                    "__kioRecipe_{}_{index}",
                    encode_source_identity(self.module_key)
                );
                let parameters = captures
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("_ w{i}: any __KioTypeWitness"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let locals = captures
                    .iter()
                    .enumerate()
                    .map(|(i, binder)| (*binder, format!("w{i}")))
                    .collect();
                let expression = types.witness(root, &locals, host)?;
                self.witness_factories.push_str(&format!("\tprivate static func {name}({parameters}) -> any __KioTypeWitness {{ return {expression} }}\n"));
                entry.insert(name)
            }
        };
        let arguments = captures
            .iter()
            .map(|binder| scope[binder].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        Ok(format!("Self.{name}({arguments})"))
    }

    fn callable_value(
        &mut self,
        sig: &crate::ast::Signature<Routed>,
        full_type: &Type<Routed>,
        body: &Expr<Routed>,
    ) -> Result<String, EmitError> {
        let plan = self.value_plan(full_type)?;
        let types = super::value::Types {
            plan: &plan,
            shapes: self.facade_shapes,
            retained_nominals: None,

            origin: BoundaryFacadeSupportOrigin::Live,
        };
        let mut scope = plan
            .ambient_binders()
            .iter()
            .copied()
            .zip(self.type_binders.iter().map(|(_, value)| value.clone()))
            .collect::<super::value::Scope>();
        let saved_binders = self.type_binders.len();
        let saved_locals = self.locals.len();
        let saved_types = self.local_types.clone();
        let mut current = plan.root();
        let mut stages = Vec::new();
        for group in sig.canonical_groups() {
            match group {
                crate::ast::SignatureGroupRef::Type(params) => {
                    for param in params {
                        let crate::ast::SignatureParam::Type(param) = param else {
                            unreachable!("a canonical type group contains type parameters")
                        };
                        let ValueUse::Forall { binder, result } = plan.use_at(current) else {
                            return Err(EmitError::internal(
                                "Swift signature type stage disagrees with its value plan",
                            ));
                        };
                        let witness = self.planned_witness(&types, current, &scope)?;
                        let local = self.fresh_name("binder");
                        stages.push((true, witness, local.clone(), Vec::new()));
                        scope.insert(*binder, local.clone());
                        self.type_binders.push((param.clone(), local));
                        current = *result;
                    }
                }
                crate::ast::SignatureGroupRef::Value(params) => {
                    let ValueUse::Function { result, .. } = plan.use_at(current) else {
                        return Err(EmitError::internal(
                            "Swift signature value stage disagrees with its value plan",
                        ));
                    };
                    let witness = self.planned_witness(&types, current, &scope)?;
                    let local = self.fresh_name("domain");
                    let mut names = Vec::new();
                    for param in params {
                        if let crate::ast::SignatureParam::Value(param) = param {
                            let Some(name) = param.binding_name() else {
                                names.push(None);
                                continue;
                            };
                            self.locals.push(name.to_owned());
                            if let Some(ty) = &param.ty {
                                self.local_types.insert(name.to_owned(), ty.clone());
                            }
                            names.push(Some(swift_local_ident(name)));
                        }
                    }
                    stages.push((false, witness, local, names));
                    current = *result;
                }
            }
        }
        if stages.is_empty() {
            let ValueUse::Function { .. } = plan.use_at(current) else {
                return Err(EmitError::internal(
                    "an empty Swift function signature has a Unit domain",
                ));
            };
            stages.push((
                false,
                self.planned_witness(&types, current, &scope)?,
                self.fresh_name("domain"),
                Vec::new(),
            ));
        }
        let emitted = self.emit_expr(body);
        self.type_binders.truncate(saved_binders);
        self.locals.truncate(saved_locals);
        self.local_types = saved_types;
        let mut result = emitted?;
        for (type_stage, witness, argument, names) in stages.into_iter().rev() {
            if type_stage {
                result = format!(
                    "__kioChecked({witness}, as: (any __KioForallWitness).self).construct {{ {argument} in return {result} }}"
                );
            } else {
                let bindings = swift_stage_bindings(&argument, names.iter().map(Option::as_deref));
                result = format!(
                    "__kioChecked({witness}, as: (any __KioFunctionWitness).self).construct {{ {argument} in {bindings}return {result} }}"
                );
            }
        }
        Ok(result)
    }

    /// Render one Routed-phase expression to a Swift expression string.
    fn emit_expr(&mut self, e: &Expr<Routed>) -> Result<String, EmitError> {
        match e {
            crate::ast::Expr::BlockCall { ext, .. } => match *ext {},
            Expr::Unit { .. } => Ok(format!("({}())", self.facade_shapes.global_type("KioUnit"))),
            Expr::Path { ext, .. }
            | Expr::Call { ext, .. }
            | Expr::Tuple { ext, .. }
            | Expr::FnPlaceholder { ext, .. }
            | Expr::RecOrder { ext, .. }
            | Expr::RecQuote { ext, .. }
            | Expr::UserMacro { ext, .. }
            | Expr::ComptimeLiteral { ext, .. }
            | Expr::Ufcs { ext, .. }
            | Expr::OpChain { ext, .. }
            | Expr::RecCall { ext, .. } => match *ext {},
            // A literal as a general body value is boxed to `Any`.
            Expr::StrLit {
                value, annotation, ..
            } => {
                let role = self.literal_role(annotation)?;
                if role != Role::Str {
                    unreachable!(
                        "Swift emitter: check_literal_annotation established role(str) for a string literal"
                    );
                }
                let Some(exact) = self.exact_host_type_name(annotation)? else {
                    return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
                };
                Ok(format!("(({} as {exact}) as Any)", swift_string_lit(value)))
            }
            Expr::IntLit {
                digits, annotation, ..
            } => Ok(format!(
                "({} as Any)",
                self.emit_int_lit(digits, annotation)?
            )),
            Expr::FloatLit {
                digits, annotation, ..
            } => Ok(format!(
                "({} as Any)",
                self.emit_float_lit(digits, annotation)?
            )),
            Expr::BoolLit {
                value, annotation, ..
            } => {
                let role = self.literal_role(annotation)?;
                if role != Role::Bool {
                    unreachable!(
                        "Swift emitter: check_literal_annotation established role(bool) for a Boolean literal"
                    );
                }
                let Some(exact) = self.exact_host_type_name(annotation)? else {
                    return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
                };
                Ok(format!("(({value} as {exact}) as Any)"))
            }
            Expr::Let {
                name, value, body, ..
            } => {
                let value_ty = self.expr_type(value);
                let v = self.emit_expr(value)?;
                let ident = swift_local_ident(name);
                self.locals.push(name.clone());
                let prior_ty = self.local_types.remove(name);
                if let Some(ty) = value_ty {
                    self.local_types.insert(name.clone(), ty);
                }
                let b = self.emit_expr(body);
                self.local_types.remove(name);
                if let Some(ty) = prior_ty {
                    self.local_types.insert(name.clone(), ty);
                }
                self.locals.pop();
                let b = b?;
                // An immediately-invoked closure so a `let` is an
                // expression. The binder is `Any` (the universal erased
                // value); `_ = ident` suppresses an unused-binding warning.
                Ok(format!(
                    "{{ () -> Any in let {ident}: Any = {v}; _ = {ident}; return {b} }}()"
                ))
            }
            Expr::Seq { value, body, .. } => {
                let v = self.emit_expr(value)?;
                let b = self.emit_expr(body)?;
                Ok(format!("{{ () -> Any in _ = {v}; return {b} }}()"))
            }
            Expr::LowHostCall {
                name,
                module_path,
                type_args,
                args,
                sig,
                ret_ty,
                ..
            } => self.emit_low_host_call(name, module_path, type_args, args, sig, ret_ty),
            Expr::LowBoundRef { name, .. } => Ok(swift_local_ident(name)),
            Expr::EnrichedConditional {
                cond,
                then_branch,
                else_branch,
                ..
            } => self.emit_conditional(cond, then_branch, else_branch),
            Expr::EnrichedTuple {
                items, synth_ty, ..
            } => self.emit_tuple_typed(items, synth_ty),
            Expr::EnrichedProject {
                target,
                index,
                arity,
                ..
            } => self.emit_project(target, *index, *arity),
            Expr::EnrichedInject {
                payload,
                variant,
                variants,
                synth_ty,
                ..
            } => self.emit_inject(payload, *variant, *variants, synth_ty),
            Expr::EnrichedMatch {
                scrutinee,
                arms,
                scrutinee_ty,
                ..
            } => self.emit_match(scrutinee, arms, scrutinee_ty),
            Expr::EnrichedFieldGet {
                target,
                index,
                arity,
                ..
            } => {
                let field = self.emit_project(target, *index, *arity)?;
                Ok(format!(
                    "__kioChecked({field}, as: (any __KioNominalValue).self).__kioValue"
                ))
            }
            Expr::LowModuleCall {
                mangled,
                type_args,
                args,
                sig,
                meta,
                ..
            } => {
                let (module, source) = self
                    .selective_imports
                    .get(mangled)
                    .map(|(module, source)| (module.as_str(), source.as_str()))
                    .unwrap_or((self.module_key, mangled));
                self.emit_module_call(module, source, type_args, args, sig, meta.span)
            }
            Expr::LowQualifiedModuleCall {
                mangled,
                type_args,
                args,
                sig,
                meta,
                ..
            } => {
                let (alias, leaf) = mangled.split_once('.').ok_or_else(|| {
                    EmitError::internal("a qualified Swift module call has an import prefix")
                })?;
                let module = self.qualified_imports.get(alias).ok_or_else(|| {
                    EmitError::internal("a qualified Swift module call has a resolved import")
                })?;
                self.emit_module_call(module, leaf, type_args, args, sig, meta.span)
            }
            Expr::LowNewtypeCtor {
                newtype,
                member,
                type_args,
                payload,
                ..
            } => self.emit_newtype_member(None, newtype, member, type_args, payload),
            Expr::LowNewtypeProj {
                newtype,
                member,
                type_args,
                target,
                ..
            } => self.emit_newtype_member(None, newtype, member, type_args, target),
            Expr::LowAbsurdCall { value_arg, .. } => {
                let arg = self.emit_expr(value_arg)?;
                Ok(format!(
                    "{{ () -> Any in _ = {arg}; Swift::fatalError(\"kio: __absurd__ reached\") }}()"
                ))
            }
            Expr::FnExpr { sig, body, .. } => {
                let full_type = self
                    .expr_type(e)
                    .ok_or_else(|| EmitError::internal("Swift closure has no phase-owned type"))?;
                self.callable_value(sig, &full_type, body)
            }
            Expr::LowClosureCall {
                name,
                type_args,
                args,
                ..
            } => {
                let callee = swift_local_ident(name);
                let ty = self
                    .local_types
                    .get(name)
                    .ok_or_else(|| EmitError::internal("Swift closure call has no lexical type"))?;
                let ty = crate::backends::reconstruct::instantiate_type_stages(ty, type_args)
                    .ok_or_else(|| {
                        EmitError::internal("Swift closure type applications cross a value stage")
                    })?;
                let callee = self.emit_type_applications(callee, type_args)?;
                self.emit_value_call(&callee, &ty, args)
            }
            Expr::LowIndirectCall {
                callee,
                type_args,
                args,
                ..
            } => {
                let c = self.emit_expr(callee)?;
                let ty = self.expr_type(callee).ok_or_else(|| {
                    EmitError::internal("Swift indirect call has no phase-owned callee type")
                })?;
                let ty = crate::backends::reconstruct::instantiate_type_stages(&ty, type_args)
                    .ok_or_else(|| {
                        EmitError::internal("Swift indirect type applications cross a value stage")
                    })?;
                let c = self.emit_type_applications(c, type_args)?;
                self.emit_value_call(&c, &ty, args)
            }
            Expr::LowTypeApplication {
                callee, type_arg, ..
            } => {
                let c = self.emit_expr(callee)?;
                self.emit_type_applications(c, std::slice::from_ref(type_arg))
            }
            Expr::LowCpsProjectorApply {
                receiver,
                continuation,
                continuation_ty,
                ..
            } => self.emit_cps_projector_apply(receiver, continuation, continuation_ty),
            Expr::LowHostFnValueRef {
                name,
                module_path,
                sig,
                ret_ty,
                ..
            } => self.emit_host_fn_value_ref(name, module_path, sig, ret_ty),
            Expr::LowModuleFnValueRef { mangled, sig, .. } => {
                self.emit_module_fn_value_ref(mangled, sig)
            }
            Expr::LowQualifiedNewtypeMember {
                module_path,
                newtype,
                member,
                type_args,
                payload,
                ..
            } => self.emit_newtype_member(Some(module_path), newtype, member, type_args, payload),
        }
    }

    fn emit_newtype_member(
        &mut self,
        module: Option<&str>,
        name: &str,
        member: &str,
        arguments: &[Type<Routed>],
        payload: &Expr<Routed>,
    ) -> Result<String, EmitError> {
        let caller_module = &self
            .shapes
            .package()
            .module(self.module_key)
            .expect("a routed Swift body belongs to a package module")
            .module;
        let type_params = self
            .type_binders
            .iter()
            .map(|(param, _)| param.clone())
            .collect::<Vec<_>>();
        let types = RoutedBodyTypes {
            package: self.shapes.package(),
            module: caller_module,
            type_params: &type_params,
            values: &self.local_types,
        };
        let mut segments = module
            .map(|module| module.split('/').map(str::to_owned).collect::<Vec<_>>())
            .unwrap_or_default();
        segments.push(name.to_owned());
        let qualified = types
            .nominal(&Type::synth_path(segments, Vec::new(), payload.span()))
            .ok_or_else(|| EmitError::internal("a resolved Swift member has a nominal owner"))?;
        let arguments = arguments
            .iter()
            .map(|argument| types.canonical(argument))
            .collect::<Vec<_>>();
        let module = qualified.module_segments().join("/");
        let Some(crate::backends::value_plan::ValueNominalDeclaration::Newtype(declaration)) =
            crate::backends::value_plan::nominal_declaration(self.shapes.package(), &qualified)
        else {
            return Err(EmitError::internal(
                "a resolved Swift newtype member lost its declaration",
            ));
        };
        let result_ty = crate::backends::reconstruct::newtype_member_result(
            self.shapes.package(),
            &module,
            declaration,
            member,
            &arguments,
        )
        .ok_or_else(|| EmitError::internal("Swift newtype member lost its instantiated result"))?;
        let value = self.emit_expr(payload)?;
        if member == declaration.constructor.name {
            let hidden = arguments
                .get(declaration.type_params.len()..)
                .ok_or_else(|| {
                    EmitError::internal("Swift constructor lost its universal arguments")
                })?;
            let payload = if hidden.is_empty() {
                value
            } else {
                let witnesses = hidden
                    .iter()
                    .map(|ty| self.witness(ty))
                    .collect::<Result<Vec<_>, _>>()?;
                format!(
                    "__KioExistential(payload: {value}, witnesses: [{}])",
                    witnesses.join(", ")
                )
            };
            let witness = self.witness(&result_ty)?;
            Ok(format!(
                "__kioChecked({witness}, as: (any __KioNominalWitness).self).construct({payload})"
            ))
        } else if member == declaration.projector.name {
            if declaration.existential_params.is_empty() {
                Ok(format!(
                    "__kioChecked({value}, as: (any __KioNominalValue).self).__kioValue"
                ))
            } else {
                let plan = self.value_plan(&result_ty)?;
                let scope = plan
                    .ambient_binders()
                    .iter()
                    .copied()
                    .zip(self.type_binders.iter().map(|(_, value)| value.clone()))
                    .collect();
                let types = super::value::Types {
                    plan: &plan,
                    shapes: self.facade_shapes,
                    retained_nominals: None,

                    origin: BoundaryFacadeSupportOrigin::Live,
                };
                render_existential_projection(
                    &types,
                    plan.root(),
                    &scope,
                    types.shapes.host_binder(),
                    &value,
                )
            }
        } else {
            Err(EmitError::internal(
                "a resolved Swift newtype member is neither its constructor nor projector",
            ))
        }
    }

    fn emit_cps_projector_apply(
        &mut self,
        receiver: &Expr<Routed>,
        continuation: &Expr<Routed>,
        continuation_ty: &Type<Routed>,
    ) -> Result<String, EmitError> {
        let receiver = self.emit_expr(receiver)?;
        let continuation = self.emit_expr(continuation)?;
        let plan = self.value_plan(continuation_ty)?;
        let scope = plan
            .ambient_binders()
            .iter()
            .copied()
            .zip(self.type_binders.iter().map(|(_, value)| value.clone()))
            .collect();
        let types = super::value::Types {
            plan: &plan,
            shapes: self.facade_shapes,
            retained_nominals: None,

            origin: BoundaryFacadeSupportOrigin::Live,
        };
        let call = render_existential_continuation(
            &types,
            plan.root(),
            &scope,
            "__kioContinuation",
            "__kioPacket",
        )?;
        Ok(format!(
            "{{ () -> Any in let __kioPacket = __kioChecked(__kioChecked({receiver}, as: (any __KioNominalValue).self).__kioValue, as: __KioExistential.self); let __kioContinuation: Any = {continuation}; return {call} }}()"
        ))
    }

    /// `LowHostFnValueRef` → a Swift closure forwarding through the host
    /// record with the same FFI conversion as a direct host call. The
    /// internal value keeps one nullary stage per type binder and one layer
    /// per value group; only the deepest layer invokes the value-only host
    /// method.
    fn emit_prepared_host_fn_value_ref(
        &mut self,
        name: &str,
        module_path: &str,
    ) -> Result<String, EmitError> {
        let site_id = host_function_site_id(module_path, name);
        if self
            .prepared
            .site(&site_id)
            .is_none_or(|site| site.execution().is_none())
        {
            return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
        }
        let site = prepared_site(self.prepared, &site_id)?;
        let execution = live_execution(site)?;
        let render = PreparedSwiftRender {
            site,
            plan: site.plan().facade(),
            shapes: self.facade_shapes,
        };
        let values = prepared_values(render);
        let mut current = values.plan.root();
        let mut scope = super::value::Scope::new();
        let mut stages = Vec::new();
        let mut arguments = Vec::new();
        let mut witnesses = Vec::new();
        for stage in execution.head_stages() {
            let witness = values.witness(current, &scope, self.facade_shapes.host_binder())?;
            let argument = self.fresh_name("host_stage");
            match (stage, values.plan.use_at(current)) {
                (CallableExecutionStage::Type { .. }, ValueUse::Forall { binder, result }) => {
                    witnesses.push(argument.clone());
                    scope.insert(*binder, argument.clone());
                    stages.push((true, witness, argument, Vec::new()));
                    current = *result;
                }
                (CallableExecutionStage::Value(layout), ValueUse::Function { result, .. }) => {
                    let names = (0..layout.body_abi_arity())
                        .map(|index| format!("{argument}_{index}"))
                        .collect::<Vec<_>>();
                    arguments.extend(names.clone());
                    stages.push((false, witness, argument, names));
                    current = *result;
                }
                _ => {
                    return Err(EmitError::internal(
                        "Swift host execution stages disagree with their canonical value plan",
                    ));
                }
            }
        }
        let mut body = self.opened_host_call(render, name, module_path, &witnesses, &arguments)?;
        for (type_stage, witness, argument, names) in stages.into_iter().rev() {
            if type_stage {
                body = format!(
                    "__kioChecked({witness}, as: (any __KioForallWitness).self).construct {{ {argument} in return {body} }}"
                );
            } else {
                let bindings =
                    swift_stage_bindings(&argument, names.iter().map(|name| Some(name.as_str())));
                body = format!(
                    "__kioChecked({witness}, as: (any __KioFunctionWitness).self).construct {{ {argument} in {bindings}return {body} }}"
                );
            }
        }
        Ok(body)
    }

    fn opened_host_call(
        &self,
        render: PreparedSwiftRender<'_, '_>,
        name: &str,
        module_path: &str,
        witnesses: &[String],
        arguments: &[String],
    ) -> Result<String, EmitError> {
        let callable = render_prepared_callable(
            render.site,
            self.facade_shapes,
            self.facade_shapes.host_binder(),
        )?;
        let execution = live_execution(render.site)?;
        let type_selectors = swift_method_type_selectors(&callable)
            .into_iter()
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let mut scope = callable.scope;
        if scope.binders.len() != witnesses.len() {
            return Err(EmitError::internal(
                "Swift host call did not retain each declared type witness",
            ));
        }
        for (index, native) in scope.binders.values_mut().enumerate() {
            *native = format!("W{index}.Native");
        }
        let mut cursor = 0;
        let mut public_args = Vec::new();
        let mut guards = String::new();
        let mut never = swift_never_parameters(render.site).peekable();
        for (semantic, runtime) in render
            .site
            .plan()
            .entry()
            .head_stages
            .iter()
            .zip(execution.head_stages())
        {
            if let (
                BoundaryCallableHeadStage::Value { slots },
                CallableExecutionStage::Value(layout),
            ) = (semantic, runtime)
            {
                for (index, source) in layout.public_params().iter().enumerate() {
                    let argument = format!("argument{}", cursor + index);
                    let ty = render_prepared_source_param_type(
                        render,
                        slots,
                        source,
                        &scope,
                        render.shapes.host_binder(),
                    )?;
                    if never.next_if_eq(&public_args.len()).is_some() {
                        // A checked cast to Never has no success case. Keep the
                        // typed call in its continuation so Swift still checks
                        // the provider and captures it with earlier arguments.
                        guards.push_str(&format!(
                            "guard let {argument} = {argument} as? {ty} else {{ __kioTypeMismatch() }}; "
                        ));
                        public_args.push(argument);
                    } else {
                        public_args.push(format!("__kioChecked({argument}, as: ({ty}).self)"));
                    }
                }
                cursor += layout.body_abi_arity();
            }
        }
        if cursor != arguments.len() {
            return Err(EmitError::internal(
                "Swift opened host call value arity drift",
            ));
        }
        let plan = self
            .facade_shapes
            .host_names()
            .expect("production Swift emission has host names");
        let method = plan.name("function", module_path, name);
        public_args.extend(
            type_selectors
                .into_iter()
                .map(|index| format!("asKioType{index}: W{index}.Native.self")),
        );
        let ty = render_prepared_use(
            render,
            callable.ret_use,
            &scope,
            self.facade_shapes.host_binder(),
        )?;
        let call = format!(
            "self.{}.{method}({})",
            swift_provider_storage(module_path),
            public_args.join(", ")
        );
        let returned = match render.plan.use_at(callable.ret_use) {
            FacadeUse::Unit { .. } => format!(
                "{call}; return {}()",
                self.facade_shapes.global_type("KioUnit")
            ),
            // A host call returning Never transfers control. There is no
            // value to convert to the erased representation afterwards.
            FacadeUse::Bottom { .. } => call,
            _ => format!("return (({call}) as {ty}) as Any"),
        };
        let generic = (0..witnesses.len())
            .map(|index| format!("W{index}: __KioTypeWitness"))
            .collect::<Vec<_>>();
        let mut params = (0..witnesses.len())
            .map(|index| format!("_ witness{index}: W{index}"))
            .collect::<Vec<_>>();
        params.extend((0..arguments.len()).map(|index| format!("_ argument{index}: Any")));
        let witness_bindings = witnesses
            .iter()
            .enumerate()
            .map(|(index, witness)| {
                format!("let __kioOpenedType{index}: any __KioTypeWitness = {witness}; ")
            })
            .collect::<String>();
        let mut actual = (0..witnesses.len())
            .map(|index| format!("__kioOpenedType{index}"))
            .collect::<Vec<_>>();
        actual.extend_from_slice(arguments);
        Ok(format!(
            "{{ () -> Any in func invoke{}({}) -> Any {{ {guards}{returned} }}; {witness_bindings}return invoke({}) }}()",
            super::skin::swift_generic_use(&generic),
            params.join(", "),
            actual.join(", ")
        ))
    }

    fn emit_host_fn_value_ref(
        &mut self,
        name: &str,
        module_path: &str,
        _sig: &crate::ast::Signature<Routed>,
        _ret_ty: &Type<Routed>,
    ) -> Result<String, EmitError> {
        self.emit_prepared_host_fn_value_ref(name, module_path)
    }

    /// `LowModuleFnValueRef` → a Swift closure forwarding to the resolved
    /// module-fn method on `self`. Params + result are all erased `Any`.
    fn emit_module_fn_value_ref(
        &mut self,
        mangled: &str,
        _sig: &crate::ast::Signature<Routed>,
    ) -> Result<String, EmitError> {
        let (module, source) = self
            .selective_imports
            .get(mangled)
            .map(|(module, source)| (module.as_str(), source.as_str()))
            .unwrap_or((self.module_key, mangled));
        let method = module_fn_method_name(module, source);
        Ok(format!("self.{method}()"))
    }

    fn emit_type_applications(
        &mut self,
        mut callee: String,
        arguments: &[Type<Routed>],
    ) -> Result<String, EmitError> {
        for argument in arguments {
            callee = format!("__kioAdvance({callee}, {})", self.witness(argument)?);
        }
        Ok(callee)
    }

    fn product_from_values(
        &mut self,
        ty: &Type<Routed>,
        values: &[String],
    ) -> Result<String, EmitError> {
        if values.is_empty() {
            return Ok(format!("{}()", self.facade_shapes.global_type("KioUnit")));
        }
        let witnesses = self.structural_witnesses(ty, values.len(), FacadeKind::Product)?;
        Ok(swift_product_expression(values, &witnesses))
    }

    fn structural_witnesses(
        &mut self,
        ty: &Type<Routed>,
        arity: usize,
        kind: FacadeKind,
    ) -> Result<Vec<String>, EmitError> {
        let plan = self.value_plan(ty)?;
        let scope = plan
            .ambient_binders()
            .iter()
            .copied()
            .zip(self.type_binders.iter().map(|(_, value)| value.clone()))
            .collect();
        let types = super::value::Types {
            plan: &plan,
            shapes: self.facade_shapes,
            retained_nominals: None,

            origin: BoundaryFacadeSupportOrigin::Live,
        };
        plan.right_spine_parts(plan.root(), arity, kind)
            .into_iter()
            .map(|id| self.planned_witness(&types, id, &scope))
            .collect()
    }

    fn emit_value_call(
        &mut self,
        callee: &str,
        callee_type: &Type<Routed>,
        args: &[Expr<Routed>],
    ) -> Result<String, EmitError> {
        let Type::Function { param, .. } = callee_type else {
            return Err(EmitError::internal(
                "Swift value application must follow a resolved function stage",
            ));
        };
        let argument = if let Some(source) = whole_product_argument(args) {
            self.emit_expr(source)?
        } else {
            let values = args
                .iter()
                .map(|arg| self.emit_expr(arg))
                .collect::<Result<Vec<_>, _>>()?;
            self.product_from_values(param, &values)?
        };
        let witness = self.witness(callee_type)?;
        Ok(format!(
            "{{ () -> Any in let __kioCallee: Any = {callee}; let __kioArgument: Any = {argument}; return __kioChecked({witness}, as: (any __KioFunctionWitness).self).invoke(__kioCallee, __kioArgument) }}()"
        ))
    }

    fn emit_module_call(
        &mut self,
        module: &str,
        name: &str,
        type_args: &[Type<Routed>],
        args: &[Expr<Routed>],
        sig: &crate::ast::Signature<Routed>,
        span: crate::span::Span,
    ) -> Result<String, EmitError> {
        let full_type = crate::backends::reconstruct::module_function_scheme(
            self.shapes.package(),
            module,
            name,
            span,
        )
        .ok_or_else(|| {
            EmitError::internal("Swift resolved module call lost its declared scheme")
        })?;
        let ty = crate::backends::reconstruct::instantiate_type_stages(&full_type, type_args)
            .ok_or_else(|| {
                EmitError::internal("Swift module type applications cross a value stage")
            })?;
        let method = module_fn_method_name(module, name);
        let call = self.emit_type_applications(format!("self.{method}()"), type_args)?;
        let first_arity = value_group_arities(sig)[0];
        if !sig.has_value_group() || (args.is_empty() && first_arity > 0) {
            if !args.is_empty() {
                return Err(EmitError::internal(
                    "a type-only module head has no value arguments",
                ));
            }
            return Ok(call);
        }
        if args.len() != first_arity {
            return Err(EmitError::internal(
                "a typed Routed module call must complete exactly its first value group",
            ));
        }
        self.emit_value_call(&call, &ty, args)
    }

    /// `if cond { then } else { else }` → an immediately-invoked Swift
    /// closure with a real `if`/`else`.
    fn emit_conditional(
        &mut self,
        cond: &Expr<Routed>,
        then_branch: &Expr<Routed>,
        else_branch: &Expr<Routed>,
    ) -> Result<String, EmitError> {
        let c = self.emit_bool(cond)?;
        let t = self.emit_expr(then_branch)?;
        let e = self.emit_expr(else_branch)?;
        Ok(format!(
            "{{ () -> Any in if {c} {{ return {t} }} else {{ return {e} }} }}()"
        ))
    }

    /// Recover the condition's exact role(bool) host type from Routed
    /// annotations, then compare it with that type's Boolean literal.
    fn emit_bool(&mut self, e: &Expr<Routed>) -> Result<String, EmitError> {
        let ty = self.expr_type(e).expect(
            "Swift emitter: structural recovery preserves the checked conditional's exact Boolean type",
        );
        if self.atom_role_of(&ty) != Some(Role::Bool) {
            unreachable!(
                "Swift emitter: structural recovery preserves the checked conditional's role(bool) condition"
            );
        }
        let Some(exact) = self.exact_host_type_name(&ty)? else {
            return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
        };
        let value = self.emit_expr(e)?;
        Ok(format!("({value} as! {exact}) == (true as {exact})"))
    }

    /// A product `(A & B & C)` → the nested-binary erased value
    /// Exact binary native nodes carried through the erased interface.
    fn emit_tuple_typed(
        &mut self,
        items: &[Expr<Routed>],
        synth_ty: &Type<Routed>,
    ) -> Result<String, EmitError> {
        if items.is_empty() {
            return Ok(format!("{}()", self.facade_shapes.global_type("KioUnit")));
        }
        let witnesses = self.structural_witnesses(synth_ty, items.len(), FacadeKind::Product)?;
        let construct = |values: &[String]| swift_product_expression(values, &witnesses);
        let item_refs = items.iter().collect::<Vec<_>>();
        if let Some(plan) =
            bound_product_rebuild_plan(&item_refs, NominalValueRepresentation::Retained)
        {
            return render_cached_product_rebuild(
                &plan,
                |slot| format!("__slots[{slot}]"),
                |index| self.emit_expr(&items[index]),
                construct,
                |source, arity, tuple| {
                    let source = swift_local_ident(source);
                    format!(
                        "{{ () -> Any in let __slots = kioProductSlots({source}, {arity}); return {tuple} }}()"
                    )
                },
            );
        }
        let values = items
            .iter()
            .map(|item| self.emit_expr(item))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(construct(&values))
    }

    /// Project slot `index` (of `arity`) from the erased nested-binary product
    /// with the bounded runtime helper.
    fn emit_project(
        &mut self,
        target: &Expr<Routed>,
        index: usize,
        arity: usize,
    ) -> Result<String, EmitError> {
        let t = self.emit_expr(target)?;
        Ok(format!("kioProductSlot(({t}), {index}, {arity})"))
    }

    /// Inject `payload` as variant `variant` of `variants`.
    fn emit_inject(
        &mut self,
        payload: &Expr<Routed>,
        variant: usize,
        variants: usize,
        synth_ty: &Type<Routed>,
    ) -> Result<String, EmitError> {
        let p = self.emit_expr(payload)?;
        let witnesses = self.structural_witnesses(synth_ty, variants, FacadeKind::Sum)?;
        Ok(format!(
            "__kioInject({p}, {variant}, [{}])",
            witnesses.join(", ")
        ))
    }

    /// Match on a sum scrutinee by peeling it once to `(variant, payload)`.
    fn emit_match(
        &mut self,
        scrutinee: &Expr<Routed>,
        arms: &[crate::ast::EnrichedArm<Routed>],
        scrutinee_ty: &Type<Routed>,
    ) -> Result<String, EmitError> {
        let n = arms.len();
        if n == 0 {
            unreachable!(
                "Swift emitter: EnrichedMatch with no arms; structural_recovery builds every \
                 EnrichedMatch from a sum's variants (recover_either / recover_dynamic_right \
                 yield >= 2 arms) and routes an uninhabited scrutinee through \
                 __absurd__/LowAbsurdCall, so a zero-arm match is unreachable"
            );
        }
        let s = self.emit_expr(scrutinee)?;
        let mut body = String::new();
        body.push_str(&format!("let __m = {s}; "));
        body.push_str(&format!(
            "let (__variant, __payload) = kioSumPayload(__m, {n}); switch __variant {{ "
        ));
        for (i, arm) in arms.iter().enumerate() {
            let ident = swift_local_ident(&arm.param);
            self.locals.push(arm.param.clone());
            let prior_ty = self.local_types.remove(&arm.param);
            let payload_ty = Type::right_spine_sum_slot_for_arity(scrutinee_ty, i, n)
                .unwrap_or_else(|| {
                    unreachable!(
                        "Swift emitter: enriched match arm has no corresponding payload type"
                    )
                })
                .clone();
            self.local_types.insert(arm.param.clone(), payload_ty);
            let b = self.emit_expr(&arm.body);
            self.local_types.remove(&arm.param);
            if let Some(ty) = prior_ty {
                self.local_types.insert(arm.param.clone(), ty);
            }
            self.locals.pop();
            let b = b?;
            body.push_str(&format!(
                "case {i}: let {ident} = __payload; _ = {ident}; return {b}; "
            ));
        }
        body.push_str("default: Swift::fatalError(\"kio erased body: invalid sum variant\") }");
        Ok(format!("{{ () -> Any in {body} }}()"))
    }

    /// `LowHostCall` → the reserved host-storage member's `<member>(<args>)`.
    /// Each value-arg is
    /// narrowed from the erased `Any` to the host method's concrete Swift
    /// parameter type. A `()`-returning host fn yields `KioUnit()`.
    fn emit_low_host_call(
        &mut self,
        name: &str,
        module_path: &str,
        type_args: &[Type<Routed>],
        args: &[Expr<Routed>],
        _sig: &crate::ast::Signature<Routed>,
        _ret_ty: &Type<Routed>,
    ) -> Result<String, EmitError> {
        let site_id = host_function_site_id(module_path, name);
        if self
            .prepared
            .site(&site_id)
            .is_none_or(|site| site.execution().is_none())
        {
            return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
        }
        let site = prepared_site(self.prepared, &site_id)?;
        let render = PreparedSwiftRender {
            site,
            plan: site.plan().facade(),
            shapes: self.facade_shapes,
        };
        let witnesses = type_args
            .iter()
            .map(|ty| self.witness(ty))
            .collect::<Result<Vec<_>, _>>()?;
        let arguments = args
            .iter()
            .map(|arg| self.emit_expr(arg))
            .collect::<Result<Vec<_>, _>>()?;
        self.opened_host_call(render, name, module_path, &witnesses, &arguments)
    }

    /// Resolve an exact nullary host atom to its literal role, if any.
    fn atom_role_of(&self, ty: &Type<Routed>) -> Option<Role> {
        self.shapes
            .exact_host_type_of(ty)
            .and_then(|(_, _, role)| role)
    }

    fn exact_host_type_name(&self, ty: &Type<Routed>) -> Result<Option<String>, EmitError> {
        let Some((module, name, _)) = self.shapes.exact_host_type_of(ty) else {
            unreachable!(
                "Swift emitter: checked literal and conditional annotations name exact nullary host types"
            );
        };
        let member = match self.shapes.host_names() {
            None => Some(host_type_member_name(&module, &name)),
            Some(names) => names.live_host_type(&module, &name),
        };
        Ok(member.map(|member| format!("{}.{member}", self.facade_shapes.host_binder())))
    }

    fn exact_integer_literal(&self, exact: &str, role: Option<Role>, digits: &str) -> String {
        match role {
            Some(Role::F32 | Role::F64) => format!("({digits}.0 as {exact})"),
            _ => format!("({digits} as {exact})"),
        }
    }

    fn emit_int_lit(&self, digits: &str, annotation: &Type<Routed>) -> Result<String, EmitError> {
        let role = self.literal_role(annotation)?;
        let Some(exact) = self.exact_host_type_name(annotation)? else {
            return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
        };
        Ok(self.exact_integer_literal(&exact, Some(role), digits))
    }

    fn emit_float_lit(&self, digits: &str, annotation: &Type<Routed>) -> Result<String, EmitError> {
        let _role = self.literal_role(annotation)?;
        let Some(exact) = self.exact_host_type_name(annotation)? else {
            return Ok("Swift::fatalError(\"unbridged host capability\")".to_owned());
        };
        Ok(format!("({digits} as {exact})"))
    }

    fn literal_role(&self, annotation: &Type<Routed>) -> Result<Role, EmitError> {
        Ok(self.atom_role_of(annotation).expect(
            "Swift emitter: check_literal_annotation established an exact role-typed host annotation",
        ))
    }
}

/// Render a Swift double-quoted string literal.
pub(crate) fn swift_string_lit(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The Swift local identifier for a Kio binder `name`. Prefixed with `k_`
/// so it never collides with a Swift keyword or the emitter's own
/// identifiers.
fn swift_local_ident(name: &str) -> String {
    format!("k_{name}")
}

#[cfg(all(test, feature = "surface"))]
mod tests {
    use super::*;
    use crate::backends::boundary_facade::QualifiedTypeName;
    use crate::pass::full::FullPipeline;
    use crate::pass::parser::{parse, parse_package_file};
    use crate::pass::resolve::PackageFileEntry;
    use crate::pass::structural_recovery;
    use crate::pass::typecheck_full::check_package;
    use crate::pipeline::Pipeline;
    use std::path::{Path, PathBuf};

    fn assert_no_public_any(emitted: &SwiftPackage) {
        assert!(
            !emitted.host_swift.contains("Any"),
            "{}",
            emitted.host_swift
        );
        for source in [
            &emitted.pkg_swift,
            &emitted.implementation_swift,
            &emitted.shapes_swift,
            &emitted.ffi_swift,
            &emitted.runtime_swift,
        ] {
            for line in source.lines().filter(|line| line.contains("public ")) {
                let signature = line.split(" {").next().unwrap_or(line);
                assert!(
                    !signature.contains("Any"),
                    "public Swift declaration leaks Any: {signature}\n\n{source}"
                );
            }
        }
    }

    #[test]
    fn prepared_wide_product_uses_bounded_runtime_nesting() {
        let values = (0..255)
            .map(|index| format!("v{index}"))
            .collect::<Vec<_>>();
        let witnesses = vec!["witness".to_owned(); values.len()];
        let rendered = swift_product_expression(&values, &witnesses);

        assert!(rendered.starts_with("__kioProduct([v0, v1, v2, "));
        assert!(rendered.contains(", v252, v253, v254], [witness, "));
        assert_eq!(rendered.matches('[').count(), 2, "{rendered}");
        assert!(!rendered.contains("as [Any]"), "{rendered}");
        assert!(
            super::super::runtime::RUNTIME_SUPPORT_FILE_CONTENT.contains(
                "func __kioProduct(_ slots: [Any], _ witnesses: [any __KioTypeWitness]) -> Any"
            )
        );
    }

    #[test]
    fn wide_canonical_types_and_witnesses_use_linear_output() {
        use crate::ast::Meta;
        use crate::backends::boundary_facade::PreparedBoundaryScheme;
        let package = single_api_package("mod api; pub fn unit() -> . { () }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None).unwrap();
        let shapes = super::super::skin::PreparedSwiftShapes::new(&prepared, "PkgHost", &package);
        let span = crate::span::Span::new(0, 0);
        let width = 2048;
        for sum in [false, true] {
            let mut ty = Type::Unit {
                meta: Meta::new(span),
            };
            for _ in 1..width {
                let left = Box::new(Type::Unit {
                    meta: Meta::new(span),
                });
                ty = if sum {
                    Type::Sum {
                        left,
                        right: Box::new(ty),
                        meta: Meta::new(span),
                    }
                } else {
                    Type::Product {
                        left,
                        right: Box::new(ty),
                        meta: Meta::new(span),
                    }
                };
            }
            let nominals = Default::default();
            let facade = BoundaryFacadePlan::from_prepared_scheme(
                PreparedBoundaryScheme::try_new(&ty, &nominals).unwrap(),
            );
            let plan = ValuePlan::from_facade(&facade);
            let types = super::super::value::Types {
                plan: &plan,
                shapes: &shapes,
                retained_nominals: None,

                origin: BoundaryFacadeSupportOrigin::Live,
            };
            let scope = Default::default();
            let native = types.native(plan.root(), &scope, "H").unwrap();
            let witness = types.witness(plan.root(), &scope, "H").unwrap();
            assert_eq!(
                native
                    .matches(if sum { "Sum<" } else { "Product<" })
                    .count(),
                width - 1
            );
            assert_eq!(
                witness
                    .matches(if sum {
                        "__kioSumType("
                    } else {
                        "__kioProductType("
                    })
                    .count(),
                width - 1
            );
            assert!(native.len() < width * 24);
            assert!(witness.len() < width * 240);
        }
    }

    #[test]
    fn escaping_parameter_type_only_marks_top_level_closures() {
        let closure = "(Swift::Int) -> Swift::Int";
        assert_eq!(
            escaping_param_ty(closure, true),
            format!("@escaping {closure}")
        );
        let emitted = lower_package(&single_api_package(
            "mod api; pub type Callback = . -> .; pub fn echo(callback: Callback) -> Callback { callback }",
        ), "Pkg").expect("emit a source-named escaping callback");
        assert!(
            emitted
                .pkg_swift
                .contains("_ callback: @escaping Pkg::Package<H>.Api.Callback")
        );
    }

    #[test]
    fn public_parameter_labels_preserve_native_grouping_and_external_omission() {
        let package = single_api_package(
            "mod api; \
             host type Text role(str); \
             host fn lookup(contact_id: Text, self: Text, class: Text, self_: Text, _hidden: Text, arg4: Text, super: Text) -> Text; \
             pub fn query(contact_id: Text, pair: Text & Text) -> Text { contact_id }",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit named parameters");
        assert!(emitted.host_swift.contains(
            "func lookup(_ contactId: Self.Text, _ self__: Self.Text, _ `class`: Self.Text, _ self_: Self.Text, _ arg4_: Self.Text, _ arg4: Self.Text, _ super_: Self.Text)"
        ));
        assert!(emitted.pkg_swift.contains(
            "func query(_ contactId: H.ApiProvider.Text, _ pair: Pkg::Package<H>.Api.QueryPair)"
        ));
        assert!(!emitted.host_swift.contains("_hidden:"));
    }

    #[test]
    fn higher_order_domains_preserve_generic_escaping_convention() {
        let package = single_api_package(
            "mod api; \
             host fn apply(value: (. -> .) -> .) -> .; \
             pub fn keep(value: (. -> .) -> .) -> (. -> .) -> . { value }",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit higher-order Swift");
        let higher_order = "(@escaping (Pkg::KioUnit) -> Pkg::KioUnit) -> Pkg::KioUnit";
        assert!(!emitted.ffi_swift.contains(&format!("= {higher_order}")));
        assert!(
            emitted
                .host_swift
                .contains(&format!("func apply(_ value: @escaping {higher_order})"))
        );
        assert!(emitted.pkg_swift.contains(&format!(
            "public func keep(_ value: @escaping {higher_order}) -> {higher_order}"
        )));
    }

    #[test]
    fn native_leaf_witnesses_do_not_emit_immediate_closures() {
        use crate::ast::{Meta, PathSegment};
        let package = single_api_package("mod api; host type Atom; pub fn unit() { () }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None).unwrap();
        let shapes = super::super::skin::PreparedSwiftShapes::new(&prepared, "PkgHost", &package);
        let span = crate::span::Span::new(0, 0);
        for (ty, native) in [
            (
                Type::Unit {
                    meta: Meta::new(span),
                },
                "KioUnit",
            ),
            (
                Type::Bottom {
                    meta: Meta::new(span),
                },
                "Swift::Never",
            ),
            (
                Type::Path {
                    segments: vec![PathSegment::new("Atom", span)],
                    args: vec![],
                    meta: Meta::new(span),
                },
                "H.api__Atom",
            ),
        ] {
            let plan = ValuePlan::from_routed_type(
                &package,
                &package.module("api").unwrap().module,
                &[],
                &ty,
            )
            .unwrap();
            let types = super::super::value::Types {
                plan: &plan,
                shapes: &shapes,
                retained_nominals: None,

                origin: BoundaryFacadeSupportOrigin::Live,
            };
            assert_eq!(
                types
                    .witness(plan.root(), &Default::default(), "H")
                    .unwrap(),
                format!("__KioNativeWitness<{native}>()")
            );
        }
    }

    #[test]
    fn one_witness_prelude_reuses_only_exact_native_leaves() {
        use crate::ast::{Meta, PathSegment};
        let package =
            single_api_package("mod api; host type Atom; host type Other; pub fn unit() { () }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None).unwrap();
        let shapes = super::super::skin::PreparedSwiftShapes::new(&prepared, "PkgHost", &package);
        let span = crate::span::Span::new(0, 0);
        let atom = |name| Type::Path {
            segments: vec![PathSegment::new(name, span)],
            args: vec![],
            meta: Meta::new(span),
        };
        let mut ty = Type::Bottom {
            meta: Meta::new(span),
        };
        for left in [
            Type::Unit {
                meta: Meta::new(span),
            },
            atom("Other"),
            atom("Atom"),
            atom("Atom"),
        ] {
            ty = Type::Product {
                left: Box::new(left),
                right: Box::new(ty),
                meta: Meta::new(span),
            };
        }
        let plan =
            ValuePlan::from_routed_type(&package, &package.module("api").unwrap().module, &[], &ty)
                .unwrap();
        let types = super::super::value::Types {
            plan: &plan,
            shapes: &shapes,
            retained_nominals: None,

            origin: BoundaryFacadeSupportOrigin::Live,
        };
        let witness = types
            .witness(plan.root(), &Default::default(), "H")
            .unwrap();
        for native in ["H.api__Atom", "H.api__Other", "KioUnit", "Swift::Never"] {
            assert_eq!(
                witness
                    .matches(&format!("__KioNativeWitness<{native}>()"))
                    .count(),
                1,
                "{witness}"
            );
        }
        assert_eq!(witness.matches("__kioProductType(").count(), 4, "{witness}");
        let other_host = types
            .witness(plan.root(), &Default::default(), "OtherHost")
            .unwrap();
        assert!(other_host.contains("__KioNativeWitness<OtherHost.api__Atom>()"));
        assert!(!other_host.contains("__KioNativeWitness<H.api__Atom>()"));
    }

    #[test]
    fn boundary_and_facade_names_preserve_semantic_components() {
        let slash_module_fn = module_fn_method_name("foo/bar", "value");
        let underscore_module_fn = module_fn_method_name("foo_bar", "value");
        assert_ne!(slash_module_fn, underscore_module_fn);
        assert!(slash_module_fn.starts_with("__"));
        assert!(underscore_module_fn.starts_with("__"));
    }

    fn same_leaf_package() -> Package<Routed> {
        let sources = [
            "mod left; host type Shared role(i32); \
             pub type { Token: Shared { mk; get; }; }; \
             host fn round_token(value: Token) -> Token; \
             pub fn left_value() -> Shared { 1 }",
            "mod right; host type Shared role(i64); \
             pub type { Token: Shared { mk; get; }; }; \
             host fn round_token(value: Token) -> Token; \
             pub fn right_value() -> Shared { 2 }",
        ];
        let parsed = sources
            .iter()
            .map(|source| {
                let module = parse(source).expect("parse module");
                let path = module.path.segments.last().expect("mod leaf").as_str();
                (PathBuf::from(format!("{path}.kio")), module)
            })
            .collect();
        let package_file = parse_package_file(
            "pkg pkg; build { target swift { out \"out/swift/\"; } } bridge { left; right; }",
            None,
        )
        .expect("parse package file");
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check body resolution");
        let prime = check_package(&package).expect("typecheck");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    fn single_api_package(source: &str) -> Package<Routed> {
        let parsed = vec![(
            PathBuf::from("api.kio"),
            parse(source).expect("parse api module"),
        )];
        let package_file = parse_package_file(
            "pkg pkg; build { target swift { out \"out/swift/\"; } } bridge { api; }",
            None,
        )
        .expect("parse api package file");
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower api package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check body resolution");
        let prime = check_package(&package).expect("typecheck");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    #[test]
    fn swift_multi_parameter_stages_split_each_domain_once() {
        let package = single_api_package(
            "mod api; host type N;
             host fn observe(a: N, b: N, c: N & N) -> N;
             pub fn saved() -> ((N & N & N & N) -> N) { observe }
             pub fn choose(a: N, _: N, c: N & N) -> N & N { c }",
        );
        let emitted = lower_package(&package, "Example").unwrap();
        let body = &emitted.implementation_swift;
        for prefix in ["__kio_domain", "__kio_host_stage"] {
            let start = format!("kioProductSlots({prefix}");
            assert_eq!(body.matches(&start).count(), 1, "{body}");
            assert!(
                !body.contains(&format!("kioProductSlot({prefix}")),
                "{body}"
            );
            let suffix = body.split_once(&start).unwrap().1;
            let (id, tail) = suffix.split_once(", 3); ").unwrap();
            let slots = format!("{prefix}{id}_slots");
            if prefix == "__kio_domain" {
                assert!(tail.starts_with(&format!("let k_a: Any = {slots}[0]; _ = k_a; _ = {slots}[1]; let k_c: Any = {slots}[2];")), "{tail}");
            } else {
                for index in 0..3 {
                    assert!(
                        tail.contains(&format!(
                            "let {prefix}{id}_{index}: Any = {slots}[{index}];"
                        )),
                        "{tail}"
                    );
                }
            }
            for index in 0..3 {
                assert_eq!(
                    tail.matches(&format!("{slots}[{index}]")).count(),
                    1,
                    "{body}"
                );
            }
        }
    }

    #[test]
    fn first_use_distinguishes_exported_calls_and_host_requirements() {
        let empty =
            lower_package(&single_api_package("mod api; pub fn ping() { () }"), "Ping").unwrap();
        assert!(empty.pkg_swift.starts_with("// kio-swift-module: Ping\n"));
        assert!(
            empty
                .pkg_swift
                .contains("implement PingHost from HostRequirements.swift")
        );
        assert!(empty.pkg_swift.contains("let pkg = Ping.create(host: app)"));
        assert!(empty.pkg_swift.contains("`api` property"));
        assert!(empty.host_swift.contains("empty conformance"));
        assert!(!empty.pkg_swift.contains("__kioChecked("));
        let types =
            lower_package(&single_api_package("mod api; host type Flag;"), "Flags").unwrap();
        assert!(types.pkg_swift.contains("exports no functions"));
        assert!(!types.host_swift.contains("empty conformance"));
        assert!(
            types
                .host_swift
                .contains("`FlagsCapabilities.Api.Host`. No instance is needed")
        );
        assert!(!types.implementation_swift.contains(" = host.api"));
        let calls = lower_package(
            &single_api_package("mod api; host fn start(); pub fn run() { start() }"),
            "Run",
        )
        .unwrap();
        assert!(calls.pkg_swift.contains("`host.api` once"));
        assert!(calls.host_swift.contains("Return an instance from `api`"));
        assert!(calls.implementation_swift.contains(" = host.api"));
    }

    #[test]
    fn written_source_aliases_preserve_owner_and_nested_arguments() {
        let package = single_api_package(
            "mod api;
             host type Text;
             host type Box[T];
             pub type { Name: Text; Email: Text };
             pub type Contact = Name & Email;
             pub type Recipient = Email;
             pub type Other_contact = Name & Email;
             pub type With_item[T] = Name & T;
             pub fn nested(row: Box[With_item[Other_contact]]) -> Box[With_item[Other_contact]] { row }
             pub fn atom(row: Box[With_item[Recipient]]) -> Box[With_item[Recipient]] { row }",
        );
        let emitted = lower_package(&package, "Pkg").unwrap();
        let signature = |function: &str| {
            emitted
                .pkg_swift
                .lines()
                .find(|line| {
                    line.trim_start()
                        .starts_with(&format!("public func {function}("))
                })
                .expect("exported method has a typed signature")
        };
        assert!(
            signature("nested")
                .contains("Pkg::Package<H>.Api.WithItem<Pkg::Package<H>.Api.OtherContact>")
        );
        assert!(
            signature("atom").contains("Pkg::Package<H>.Api.WithItem<Pkg::Package<H>.Api.Email>")
        );
    }

    fn with_routed_invariant_emitter(test: impl FnOnce(&mut BodyEmitter<'_, '_>)) {
        let package = single_api_package(
            "mod api; host type Flag role(bool); host type Text role(str); pub fn flag() -> Flag { .t }",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package).unwrap();
        let host_desc = host_descriptor::build_host_descriptor(&package);
        let literals = super::super::skin::SwiftLiteralContext::new(
            &package,
            exact_nullary_host_type_table(&host_desc),
        );
        let shapes = super::super::skin::PreparedSwiftShapes::new(&prepared, "PkgHost", &package);
        let selective_imports = SelectiveImports::new();
        let qualified_imports = QualifiedImports::new();
        let mut emitter = BodyEmitter::new(
            "api",
            &selective_imports,
            &qualified_imports,
            &prepared,
            &shapes,
            &literals,
        );
        let crate::ast::Item::FnDef(function) =
            package.module("api").unwrap().module.items.last().unwrap()
        else {
            panic!("expected Boolean fixture function");
        };
        emitter
            .emit_bool(&function.body)
            .expect("checked Boolean condition emits");
        test(&mut emitter);
    }

    #[test]
    #[should_panic(
        expected = "check_literal_annotation established role(str) for a string literal"
    )]
    fn routed_invariant_string_role_panics() {
        with_routed_invariant_emitter(|emitter| {
            let span = crate::span::Span::new(0, 0);
            let _ = emitter.emit_expr(&Expr::StrLit {
                occurrence: (),
                value: "text".into(),
                annotation: Type::synth_path(vec!["api".into(), "Flag".into()], Vec::new(), span),
                meta: crate::ast::Meta::new(span),
            });
        });
    }

    #[test]
    #[should_panic(
        expected = "check_literal_annotation established role(bool) for a Boolean literal"
    )]
    fn routed_invariant_boolean_role_panics() {
        with_routed_invariant_emitter(|emitter| {
            let span = crate::span::Span::new(0, 0);
            let _ = emitter.emit_expr(&Expr::BoolLit {
                occurrence: (),
                value: true,
                annotation: Type::synth_path(vec!["api".into(), "Text".into()], Vec::new(), span),
                meta: crate::ast::Meta::new(span),
            });
        });
    }

    #[test]
    #[should_panic(
        expected = "check_literal_annotation established an exact role-typed host annotation"
    )]
    fn routed_invariant_non_host_literal_panics() {
        with_routed_invariant_emitter(|emitter| {
            let meta = crate::ast::Meta::new(crate::span::Span::new(0, 0));
            let _ = emitter.emit_expr(&Expr::IntLit {
                occurrence: (),
                diagnostic: Default::default(),
                digits: "1".into(),
                annotation: Type::Unit { meta: meta.clone() },
                meta,
            });
        });
    }

    #[test]
    #[should_panic(
        expected = "checked literal and conditional annotations name exact nullary host types"
    )]
    fn routed_invariant_non_host_exact_type_panics() {
        with_routed_invariant_emitter(|emitter| {
            let _ = emitter.exact_host_type_name(&Type::Unit {
                meta: crate::ast::Meta::new(crate::span::Span::new(0, 0)),
            });
        });
    }

    #[test]
    #[should_panic(
        expected = "structural recovery preserves the checked conditional's exact Boolean type"
    )]
    fn routed_invariant_untyped_condition_panics() {
        with_routed_invariant_emitter(|emitter| {
            let _ = emitter.emit_bool(&Expr::LowBoundRef {
                occurrence: (),
                name: "missing".into(),
                meta: crate::ast::Meta::new(crate::span::Span::new(0, 0)),
                ext: (),
            });
        });
    }

    #[test]
    #[should_panic(
        expected = "structural recovery preserves the checked conditional's role(bool) condition"
    )]
    fn routed_invariant_non_boolean_condition_panics() {
        with_routed_invariant_emitter(|emitter| {
            let _ = emitter.emit_bool(&Expr::Unit {
                occurrence: (),
                source_trivia: (),
                meta: crate::ast::Meta::new(crate::span::Span::new(0, 0)),
            });
        });
    }

    fn retained_carrier_signature() -> (u32, crate::sig::ReplayedInterface) {
        let source = r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Box[A];
        host type Legacy role(str);
        host type Unused[A];
        host type Unused_nullary;
        host fn old(value: Box[Token[.]] & (. -> .)) -> [A] A -> A;
        host fn old_text(value: Legacy) -> Legacy;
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
      api.Legacy;
      api.Unused;
      api.Unused_nullary;
      api.old;
      api.old_text;
    };
  };
}
"#;
        let file = crate::pass::parser::parse_signature_file(source, None)
            .expect("parse retained Swift fixture");
        let replayed = crate::sig::replay(&file).expect("replay retained Swift fixture");
        (2, replayed)
    }

    #[test]
    fn unbridged_current_hosts_do_not_use_retained_namesakes() {
        let parsed = vec![
            (PathBuf::from("api.kio"), parse("mod api; pub fn unit() -> . { () }").unwrap()),
            (PathBuf::from("extra.kio"), parse("mod extra; host type Text role(i32); host type Box[A]; host fn old(value: Text); pub fn body(value: Box[Text]) { old(1[Text]) }").unwrap()),
        ];
        let file = parse_package_file("pkg pkg; bridge { api; }", None).unwrap();
        let (modules, file) = FullPipeline::lower_package(parsed, Some(file)).unwrap();
        let file = file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, file).unwrap();
        package.resolve_imports().unwrap();
        package.check_in_body_resolution().unwrap();
        let prime = check_package(&package).unwrap();
        let package =
            crate::pass::route::route_package(&structural_recovery::recover_package(&prime));
        let sig = crate::pass::parser::parse_signature_file(
            "sig pkg v(3); v(1) { breaking { add { mod extra { host type Text role(str); host fn old(value: Text) } } } } v(2) { nonbreaking { remove { extra.Text; extra.old } } }",
            None,
        ).unwrap();
        let retained = (2, crate::sig::replay(&sig).unwrap());
        let emitted = lower_package_with_signature(&package, "Pkg", Some(&retained)).unwrap();
        assert!(emitted.host_swift.contains("associatedtype Text"));
        assert!(
            emitted
                .implementation_swift
                .contains("Swift::fatalError(\"unbridged host capability\")")
        );
        assert!(
            !emitted
                .implementation_swift
                .contains("H.ExtraProvider.Text")
        );
        assert!(
            !emitted
                .implementation_swift
                .contains("KioHostConstructor_extra__Box")
        );
    }

    fn reached_nominal_index_measurement(
        width: usize,
    ) -> super::super::skin::SwiftReachedNominalIndexMeasurement {
        let additions = (0..width)
            .flat_map(|index| {
                [
                    format!("host type Reach{index:02};"),
                    format!("host type Unused{index:02};"),
                ]
            })
            .collect::<Vec<_>>()
            .join("\n");
        let parameters = (0..width)
            .map(|index| format!("r{index:02}: Reach{index:02}"))
            .collect::<Vec<_>>()
            .join(", ");
        let removals = (0..width)
            .flat_map(|index| {
                [
                    format!("api.Reach{index:02};"),
                    format!("api.Unused{index:02};"),
                ]
            })
            .chain(std::iter::once("api.old;".to_owned()))
            .collect::<Vec<_>>()
            .join("\n");
        let signature = format!(
            "sig pkg v(3);
v(1) {{ breaking {{ add {{ mod api {{
{additions}
host fn old({parameters}) -> .;
}} }} }} }}
v(2) {{ nonbreaking {{ remove {{
{removals}
}} }} }}"
        );
        let file = crate::pass::parser::parse_signature_file(&signature, None)
            .expect("parse Swift reached-nominal width fixture");
        let replayed =
            crate::sig::replay(&file).expect("replay Swift reached-nominal width fixture");
        let package = single_api_package("mod api; pub fn unit() -> . { () }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, Some(&replayed))
            .expect("prepare Swift reached-nominal width fixture");
        let shapes =
            super::super::skin::PreparedSwiftShapes::new(&prepared, "FacadeHost", &package);
        shapes.measure_reached_nominal_index(&prepared)
    }

    #[test]
    fn reached_nominal_index_bounds_structural_operations() {
        let narrow = reached_nominal_index_measurement(8);
        let wide = reached_nominal_index_measurement(32);

        for (width, measurement) in [(8, narrow), (32, wide)] {
            assert_eq!(measurement.retained_binding_count, 2 * width);
            assert_eq!(measurement.selected_binding_count, width);
            assert_eq!(measurement.index_construction_visits, width);
            assert_eq!(measurement.indexed_lookups, 2 * width);
            assert_eq!(measurement.identity_parity_checks, 2 * width);
            assert!(measurement.indexed_lookups > 0, "the nominal index fired");
            assert_eq!(
                measurement.legacy_candidate_visits,
                width * (width + 1) / 2 + width * width
            );
            assert!(
                measurement.index_construction_visits + measurement.indexed_lookups
                    < measurement.legacy_candidate_visits
            );
        }

        assert_eq!(
            wide.index_construction_visits + wide.indexed_lookups,
            4 * (narrow.index_construction_visits + narrow.indexed_lookups)
        );
        assert!(
            wide.legacy_candidate_visits > 4 * narrow.legacy_candidate_visits,
            "the repeated exact-QTN scan grows superlinearly"
        );
    }

    #[test]
    fn retained_nullary_host_type_defaults_satisfy_role_constraints() {
        for role in [
            Role::I8,
            Role::I16,
            Role::I32,
            Role::I64,
            Role::I128,
            Role::U8,
            Role::U16,
            Role::U32,
            Role::U64,
            Role::U128,
        ] {
            assert_eq!(
                swift_host_type_constraints(Some(role)),
                &["ExpressibleByIntegerLiteral"]
            );
            assert_eq!(swift_host_type_default(role), "Swift::Int");
        }
        for role in [Role::F32, Role::F64] {
            assert_eq!(
                swift_host_type_constraints(Some(role)),
                &["ExpressibleByFloatLiteral"]
            );
            assert_eq!(swift_host_type_default(role), "Swift::Double");
        }
        assert_eq!(
            swift_host_type_constraints(Some(Role::Bool)),
            &["ExpressibleByBooleanLiteral", "Equatable"]
        );
        assert_eq!(swift_host_type_default(Role::Bool), "Swift::Bool");
        assert_eq!(
            swift_host_type_constraints(Some(Role::Str)),
            &["ExpressibleByStringLiteral"]
        );
        assert_eq!(swift_host_type_default(Role::Str), "Swift::String");
        assert!(swift_host_type_constraints(None).is_empty());
    }

    #[test]
    fn retained_signature_emits_deprecated_optional_source_facade_only() {
        let package = single_api_package("mod api; pub fn unit() -> . { () }");
        let live = lower_package(&package, "Facade").expect("emit live Swift package");
        let sig = retained_carrier_signature();
        let retained = lower_package_with_signature(&package, "Facade", Some(&sig))
            .expect("emit retained Swift package");

        let box_name = QualifiedTypeName::new(vec!["api".to_owned()], "Box")
            .expect("qualified retained host type");
        let unused_name = QualifiedTypeName::new(vec!["api".to_owned()], "Unused")
            .expect("qualified unused host type");
        let unused_nullary_name = QualifiedTypeName::new(vec!["api".to_owned()], "Unused_nullary")
            .expect("qualified unused nullary host type");
        let token_name = QualifiedTypeName::new(vec!["api".to_owned()], "Token")
            .expect("qualified retained newtype");
        let legacy_name = QualifiedTypeName::new(vec!["api".to_owned()], "Legacy")
            .expect("qualified retained nullary host type");
        let box_carrier = box_name.name();
        let unused_carrier = unused_name.name();
        let token_carrier = token_name.name();

        assert!(
            !live.ffi_swift.contains("public typealias Box<"),
            "{}",
            live.shapes_swift
        );
        assert!(
            retained.ffi_swift.contains(&format!(
                "public typealias {box_carrier}<T0> = Facade::KioApply1<"
            )),
            "{}",
            retained.ffi_swift
        );
        assert!(
            retained.ffi_swift.contains(&format!(
                "@available(*, deprecated, message: \"Kio host type `api.Box` is retained only for removed host declarations from contract v2\")\n    public typealias {box_carrier}<T0>"
            )),
            "{}",
            retained.shapes_swift
        );
        assert!(
            retained.shapes_swift.contains(&format!(
                "public typealias {token_carrier}<T0> = Facade::KioApply1<"
            )),
            "{}",
            retained.shapes_swift
        );
        assert!(
            retained.shapes_swift.contains(&format!(
                "@available(*, deprecated, message: \"Kio newtype `api.Token` is retained only for removed host declarations from contract v2\")\n    public typealias {token_carrier}<T0>"
            )),
            "{}",
            retained.shapes_swift
        );
        assert!(
            !retained
                .ffi_swift
                .contains(&format!("public typealias {unused_carrier}<"))
        );
        assert!(
            !retained.host_swift.contains(&format!(
                "associatedtype {}",
                swift_type_stem(unused_nullary_name.name())
            )),
            "{}",
            retained.host_swift
        );
        assert!(
            !live.host_swift.contains(&format!(
                "associatedtype {}",
                swift_type_stem(legacy_name.name())
            )),
            "{}",
            live.host_swift
        );
        assert!(
            retained.host_swift.contains(
                "@available(*, deprecated, message: \"Kio host type `api.Legacy` is retained only for removed host declarations from contract v2\")\n\t\t\tassociatedtype Legacy = Swift::String"
            ),
            "{}",
            retained.host_swift
        );
        assert!(
            retained
                .host_swift
                .contains("associatedtype Legacy = Swift::String where Root.ApiProvider.Legacy: Swift::ExpressibleByStringLiteral")
        );
        let old_message = "Kio host fn `api.old` was removed at contract v2";
        let old_attribute = super::super::skin::swift_deprecated_attribute(old_message);
        assert_eq!(
            retained.host_swift.matches(old_attribute.as_str()).count(),
            2,
            "the retained protocol requirement and its trapping default are equally deprecated:\n{}",
            retained.host_swift
        );
        assert!(
            retained.host_swift.contains("\tfunc old("),
            "{}",
            retained.host_swift
        );
        assert!(
            retained
                .host_swift
                .contains(&format!("Swift::fatalError(\"{old_message}\")")),
            "{}",
            retained.host_swift
        );
        assert!(
            retained.ffi_swift.contains("public typealias OldValue = ")
                && retained.ffi_swift.contains("public typealias OldResult = "),
            "{}",
            retained.ffi_swift
        );
        assert!(
            retained.shapes_swift.contains("Kio callable carrier `"),
            "{}",
            retained.shapes_swift
        );
        assert!(
            !retained.runtime_swift.contains("@available(*, deprecated"),
            "{}",
            retained.shapes_swift
        );
        assert!(
            retained.shapes_swift.contains("public protocol KioForall_"),
            "{}",
            retained.shapes_swift
        );
        let shape_lines = retained.shapes_swift.lines().collect::<Vec<_>>();
        for (index, line) in shape_lines.iter().enumerate() {
            let declaration = line.trim_start();
            if declaration == "public enum FacadeTypeConstructors {}" {
                // The namespace itself carries no host requirement.
                continue;
            }
            if declaration.starts_with("public ")
                || declaration.starts_with("case ")
                || declaration.starts_with("associatedtype ")
                || declaration.starts_with("func specialize<")
            {
                assert!(
                    index > 0 && shape_lines[index - 1].contains("@available(*, deprecated"),
                    "history-only Swift declaration is not deprecated: {line}\n{}",
                    retained.shapes_swift
                );
            }
        }
        let ffi_lines = retained.ffi_swift.lines().collect::<Vec<_>>();
        for (index, line) in ffi_lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.trim_start().starts_with("public typealias Old"))
        {
            assert!(
                index > 0 && ffi_lines[index - 1].contains("@available(*, deprecated"),
                "history-only Swift alias is not deprecated: {line}\n{}",
                retained.ffi_swift
            );
        }
        for source in [&retained.pkg_swift, &retained.implementation_swift] {
            assert!(!source.contains("api__old"));
            assert!(!source.contains("KioType_Token"));
        }
    }

    #[test]
    fn nested_callable_support_promotes_retained_origins_before_reusing_declarations() {
        let package = single_api_package("mod api; host fn nested() -> [A] A -> [B] B -> A;");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None).unwrap();
        let shapes = super::super::skin::PreparedSwiftShapes::new(&prepared, "PkgHost", &package);
        let site = prepared.sites().next().expect("the one host callable");
        let plan = site.plan().value_plan();
        let render = |origin| {
            let types = super::super::value::Types {
                plan,
                shapes: &shapes,
                retained_nominals: Some(site.nominals()),
                origin,
            };
            let native = types.native(plan.root(), &Default::default(), "H").unwrap();
            (native, shapes.render_shapes(&package, &prepared))
        };
        let (initial_native, initial) = render(BoundaryFacadeSupportOrigin::Retained {
            removed_at_version: 7,
        });
        assert_eq!(initial.matches("public protocol KioForall_").count(), 2);
        assert!(initial.contains("contract v7"), "{initial}");
        let (earlier_native, earlier) = render(BoundaryFacadeSupportOrigin::Retained {
            removed_at_version: 2,
        });
        assert_eq!(initial_native, earlier_native);
        assert_eq!(
            initial.matches("contract v7").count(),
            earlier.matches("contract v2").count()
        );
        assert!(!earlier.contains("contract v7"), "{earlier}");
        let (live_native, live) = render(BoundaryFacadeSupportOrigin::Live);
        assert_eq!(initial_native, live_native);
        assert!(!live.contains("@available"), "{live}");
        assert_eq!(live.matches("public protocol KioForall_").count(), 2);
        let (late_native, late) = render(BoundaryFacadeSupportOrigin::Retained {
            removed_at_version: 1,
        });
        assert_eq!(live_native, late_native);
        assert_eq!(live, late);
    }

    #[test]
    fn live_provenance_dominates_retained_swift_support_deprecation() {
        let package = single_api_package(
            "mod api; host type Box[A]; pub type { Token[A]: A { pub mk; get; }; }; host fn current(value: Box[Token[.]] & (. -> .)) -> [A] A -> A; pub fn unit() -> . { () }",
        );
        let sig = retained_carrier_signature();
        let emitted = lower_package_with_signature(&package, "Facade", Some(&sig))
            .expect("emit Swift package with live and retained support provenance");
        let box_name = QualifiedTypeName::new(vec!["api".to_owned()], "Box")
            .expect("qualified live host type");
        let box_carrier = box_name.name();

        assert!(
            emitted.ffi_swift.contains(&format!(
                "public typealias {box_carrier}<T0> = Facade::KioApply1<"
            )),
            "{}",
            emitted.ffi_swift
        );
        assert!(
            !emitted
                .shapes_swift
                .contains("Kio host type `api.Box` is retained only for removed host declarations"),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            !emitted
                .shapes_swift
                .contains("Kio newtype `api.Token` is retained only for removed host declarations"),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            !emitted.shapes_swift.contains(
                "Kio application carrier `KioApply1` is retained only for removed host declarations"
            ),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            !emitted.shapes_swift.contains("Kio facade shell `"),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            !emitted.shapes_swift.contains("@available(*, deprecated"),
            "the alpha-identical callable carrier also reached by live code stays current:\n{}",
            emitted.shapes_swift
        );
    }

    fn staged_type_application_package() -> Package<Routed> {
        let source = "mod api; host type T role(str); host fn host_id[A](value: A) -> A; pub fn id[A](value: A) -> A { value } fn host_value() -> [A] A -> A { host_id } pub fn call(value: T) -> T { id[T]( value) }";
        let parsed = vec![(
            PathBuf::from("api.kio"),
            parse(source).expect("parse staged module"),
        )];
        let package_file = parse_package_file(
            "pkg pkg; build { target swift { out \"out/swift/\"; } } bridge { api; }",
            None,
        )
        .expect("parse staged package file");
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower staged package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package =
            Package::build(Path::new(""), modules, package_file).expect("build staged package");
        package.resolve_imports().expect("resolve staged uses");
        package
            .check_in_body_resolution()
            .expect("check staged body resolution");
        let prime = check_package(&package).expect("typecheck staged package");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    #[test]
    fn type_binders_are_runtime_stages_and_exact_swift_method_generics() {
        let package = staged_type_application_package();
        let emitted = lower_package(&package, "Pkg").expect("emit staged Swift");
        let id_method = module_fn_method_name("api", "id");
        assert!(
            emitted
                .implementation_swift
                .contains(&format!("func {id_method}() -> Any")),
            "{}",
            emitted.implementation_swift
        );
        assert!(
            emitted
                .implementation_swift
                .contains(&format!("__kioAdvance(self.{id_method}(),"))
                && emitted
                    .implementation_swift
                    .contains("__KioFunctionWitness).self).invoke("),
            "{}",
            emitted.implementation_swift
        );
        assert!(
            emitted
                .implementation_swift
                .contains("__kio_provider_api.hostId(")
                && emitted
                    .implementation_swift
                    .contains(".construct { __kio_host_stage")
                && emitted
                    .implementation_swift
                    .contains("let __kioOpenedType0: any __KioTypeWitness = __kio_host_stage")
                && emitted
                    .implementation_swift
                    .contains("return invoke(__kioOpenedType0,"),
            "{}",
            emitted.implementation_swift
        );
        assert!(
            emitted.pkg_swift.contains("public func call(_ value:")
                && !emitted
                    .pkg_swift
                    .contains("public func call(_ value: Any, _ arg1:"),
            "{}",
            emitted.pkg_swift
        );
        assert!(
            emitted
                .host_swift
                .contains("func hostId<A>(_ value: A) -> A"),
            "{}",
            emitted.host_swift
        );
        assert_no_public_any(&emitted);
    }

    #[test]
    fn public_host_method_selects_a_staged_generic_absent_from_its_signature() {
        let package = single_api_package(
            "mod api; host fn staged[A](value: A)[B](unit: .) -> .; pub fn call() -> . { staged[.]( ())[ .]( ()) }",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit staged host function");

        assert!(
            emitted
                .host_swift
                .contains("func staged<A, B>(_ value: A, asKioType1 _: B.Type)"),
            "{}",
            emitted.host_swift
        );
        assert!(
            !emitted.host_swift.contains("asKioType0"),
            "{}",
            emitted.host_swift
        );
        assert!(
            emitted
                .implementation_swift
                .contains("self.__kio_provider_api.staged(")
                && emitted
                    .implementation_swift
                    .contains("asKioType1: W1.Native.self"),
            "{}",
            emitted.implementation_swift
        );
    }

    #[test]
    fn public_export_method_selects_a_staged_generic_absent_from_its_signature() {
        let package =
            single_api_package("mod api; pub fn staged[A](value: A)[B](unit: .) -> . { unit }");
        let emitted = lower_package(&package, "Pkg").expect("emit staged public function");

        assert!(
            emitted
                .pkg_swift
                .contains("public func staged<A, B>(_ value: A, asKioType1 _: B.Type = B.self) -> Pkg::KioUnit"),
            "{}",
            emitted.pkg_swift
        );
        assert!(
            emitted
                .implementation_swift
                .contains("__KioNativeWitness<B>()"),
            "{}",
            emitted.implementation_swift
        );
    }

    #[test]
    fn public_method_type_parameters_keep_written_names_and_native_scope() {
        let package = single_api_package(
            "mod api; host fn echo[Root](value: Root) -> Root; host fn host_never[T](value: T) -> !; pub fn repeat[Item](first: Item)[Item](second: Item) -> Item { second } pub fn discard[H](value: .) -> . { value } pub fn use_swift[Swift](value: Swift) -> ! { host_never(value) }",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit Swift method type parameters");
        for (source, expected) in [
            (
                &emitted.host_swift,
                "func echo<Root_>(_ value: Root_) -> Root_",
            ),
            (
                &emitted.pkg_swift,
                "func `repeat`<Item, ItemN2>(_ first: Item, _ second: ItemN2) -> ItemN2",
            ),
            (
                &emitted.pkg_swift,
                "func discard<H_>(asKioType0 _: H_.Type = H_.self)",
            ),
            (
                &emitted.pkg_swift,
                "func useSwift<Swift>(_ value: Swift) -> Swift::Never",
            ),
        ] {
            assert!(source.contains(expected), "missing {expected} in {source}");
        }
    }

    fn comptime_named_package() -> Package<Routed> {
        let source = "mod api; host type Comptime_bool role(i32); pub type { Comptime_str: . { pub mk; pub get; }; }; host fn round_host(value: Comptime_bool) -> Comptime_bool; host fn round_newtype(value: Comptime_str) -> Comptime_str;";
        let parsed = vec![(
            PathBuf::from("api.kio"),
            parse(source).expect("parse module"),
        )];
        let package_file = parse_package_file(
            "pkg pkg; build { target swift { out \"out/swift/\"; } } bridge { api; }",
            None,
        )
        .expect("parse package file");
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check body resolution");
        let prime = check_package(&package).expect("typecheck");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    #[test]
    fn comptime_like_names_keep_exact_boundary_identity() {
        let emitted = lower_package(&comptime_named_package(), "Pkg").expect("emit Swift");
        assert!(
            emitted.host_swift.contains(
                "func roundHost(_ value: Self.ComptimeBool) \
                 -> Self.ComptimeBool"
            ),
            "{}",
            emitted.host_swift
        );
        assert!(
            emitted.host_swift.contains(
                "func roundNewtype(_ value: Pkg::Package<Root>.Api.ComptimeStr) \
                 -> Pkg::Package<Root>.Api.ComptimeStr"
            ),
            "{}",
            emitted.host_swift
        );
        assert!(
            emitted
                .shapes_swift
                .contains("    public struct ComptimeStr: __KioNominalValue")
        );
        assert_no_public_any(&emitted);
    }

    fn opaque_newtype_package() -> Package<Routed> {
        let source = "mod api; import __comptime__; type { Hidden_payload: . { mk; get; }; }; pub type { Hidden_type: __Type__ { mk; get; }; }; pub type { Opaque_a: Hidden_payload { mk; get; }; }; pub type { Opaque_b: Hidden_payload { mk; get; }; }; pub type { Constructor_only: . { pub mk; get; }; }; pub type { Projector_only: . { mk; pub get; }; }; pub type { Generic[A]: A { pub mk; get; }; }; pub type { Existential <U>: U { mk; pub get; }; }; pub type { Transparent_both: . { pub mk; pub get; }; }; pub type { Transparent_spread: [A] (Hidden_type & A) -> Hidden_type { pub mk; pub get; }; }; pub type { Transparent_packed: (Hidden_type & Hidden_type) -> Hidden_type { pub mk; pub get; }; }; pub type { Constructor_spread: [A] (Hidden_type & A) -> Hidden_type { pub mk; get; }; }; pub type { Projector_spread: [A] (Hidden_type & A) -> Hidden_type { mk; pub get; }; }; pub type { Existential_spread <U>: [A] (U & A) -> U { mk; pub get; }; }; pub type { Foo: . { mk; get; }; }; pub type { Foo_host: . { mk; get; }; }; rec { pub type { Outer: Hidden { pub mk; pub get; }; }; pub type { Hidden: Outer { mk; get; }; }; } pub rec type { Direct_recursive: . | Direct_recursive { pub mk; pub get; }; }; host fn round_opaque(value: Opaque_a) -> Opaque_a; host fn round_generic[A](value: Generic[A]) -> Generic[A]; host fn round_existential(value: Existential) -> Existential; host fn echo_outer(value: Outer) -> Outer; host fn echo_direct(value: Direct_recursive) -> Direct_recursive; host fn round_transparent_spread(value: Transparent_spread) -> Transparent_spread; host fn round_transparent_packed(value: Transparent_packed) -> Transparent_packed; pub fn keep_a(value: Opaque_a) -> Opaque_a { value } pub fn keep_b(value: Opaque_b) -> Opaque_b { value }";
        let parsed = vec![(
            PathBuf::from("api.kio"),
            parse(source).expect("parse module"),
        )];
        let package_file = parse_package_file(
            "pkg pkg; build { target swift { out \"out/swift/\"; } } bridge { api; }",
            None,
        )
        .expect("parse package file");
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file).expect("build package");
        package.resolve_imports().expect("resolve imports");
        package
            .check_in_body_resolution()
            .expect("check body resolution");
        let prime = check_package(&package).expect("typecheck");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    #[test]
    fn opaque_carriers_avoid_fixed_swift_facade_and_runtime_names() {
        let emitted = lower_package(&opaque_newtype_package(), "Foo").expect("emit Swift");
        assert!(
            !emitted
                .shapes_swift
                .lines()
                .any(|line| line == "public struct Foo {"),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            emitted.pkg_swift.contains("public final class Package<"),
            "{}",
            emitted.pkg_swift
        );
        assert!(
            emitted.host_swift.contains("public protocol FooHost"),
            "{}",
            emitted.host_swift
        );
    }
    #[test]
    fn public_newtypes_use_exact_declaration_owned_carriers() {
        let emitted = lower_package(&opaque_newtype_package(), "Pkg").expect("emit Swift");
        let carrier = swift_type_stem;

        for leaf in [
            "Hidden_type",
            "Opaque_a",
            "Opaque_b",
            "Constructor_only",
            "Projector_only",
            "Existential",
            "Transparent_both",
            "Transparent_spread",
            "Transparent_packed",
            "Constructor_spread",
            "Projector_spread",
            "Existential_spread",
            "Foo",
            "Foo_host",
            "Outer",
            "Hidden",
            "Direct_recursive",
        ] {
            assert!(
                emitted
                    .shapes_swift
                    .contains(&format!("public struct {}:", carrier(leaf))),
                "missing exact carrier for {leaf}:\\n{}",
                emitted.shapes_swift
            );
        }
        assert!(
            !emitted
                .shapes_swift
                .contains(&format!("public struct {}", carrier("Hidden_payload"))),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            emitted
                .shapes_swift
                .contains("public typealias Generic<T0> = Pkg::KioApply1<GenericConstructor, T0>"),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            emitted.ffi_swift.contains(
                "guard Swift::ObjectIdentifier(F.self) == Swift::ObjectIdentifier((Pkg::Package<F.__KioRowHost_api__Generic>.Api.GenericConstructor).self)"
            ),
            "generic initializer must verify the exact constructor before storing a payload"
        );
        assert!(
            emitted.host_swift.contains(
                "_ value: Pkg::Package<Root>.Api.OpaqueA) -> Pkg::Package<Root>.Api.OpaqueA"
            ) && emitted
                .host_swift
                .contains("_ value: Pkg::Package<Root>.Api.Generic<A>"),
            "{}",
            emitted.host_swift
        );
        assert!(
            emitted.shapes_swift.contains("let __kioValue: Any")
                && !emitted.shapes_swift.contains("public let __kioValue"),
            "{}",
            emitted.shapes_swift
        );
        assert!(!emitted.shapes_swift.contains("public struct KioNewtype_"));
        assert!(!emitted.shapes_swift.contains("public enum KioNewtypeMk_"));
        assert_no_public_any(&emitted);
    }

    #[test]
    fn existential_projectors_rebuild_the_prepared_cps_body() {
        let emitted = lower_package(&opaque_newtype_package(), "Pkg").expect("emit Swift");

        assert!(
            emitted.ffi_swift.contains("as: __KioExistential.self)")
                && emitted.ffi_swift.contains(".construct { __kioSelected0 in")
                && emitted
                    .ffi_swift
                    .contains("__kioAdvance(__kioContinuation, __kioPacket.witnesses[0])")
                && emitted
                    .ffi_swift
                    .contains(".invoke(__kioContinuation, __kioPacket.payload)"),
            "{}",
            emitted.ffi_swift
        );
        assert_eq!(
            emitted
                .ffi_swift
                .matches("precondition(__kioPacket.witnesses.count == 1)")
                .count(),
            2,
            "each existential projector opens its one retained hidden witness:\n{}",
            emitted.ffi_swift
        );
        assert_no_public_any(&emitted);
    }

    #[test]
    fn parameterized_host_types_use_exact_generic_carriers_and_constructor_markers() {
        let package = single_api_package(
            "mod api; host type Box[A]; host fn round[A](value: Box[A]) -> Box[A]; pub fn keep[A](value: Box[A]) -> Box[A] { value }",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit Swift");

        assert!(
            !emitted.host_swift.contains("associatedtype api__Box")
                && emitted
                    .shapes_swift
                    .contains("extension PkgTypeConstructors.Api {\n    public enum BoxConstructor {")
                && emitted
                    .ffi_swift
                    .contains("public typealias Box<T0> = Pkg::KioApply1<Pkg::KioNative<Pkg::PkgTypeConstructors.Api.BoxConstructor>, T0>")
                && !emitted.shapes_swift.contains("public typealias KioHostType_api__Box<")
                && emitted
                    .ffi_swift
                    .contains("public struct KioApply1<F, T>"),
            "host:\n{}\nshapes:\n{}",
            emitted.host_swift,
            emitted.shapes_swift
        );
        assert!(
            emitted
                .host_swift
                .contains("_ value: Pkg::Package<Root>.Api.Box<A>")
                && emitted
                    .host_swift
                    .contains("-> Pkg::Package<Root>.Api.Box<A>"),
            "{}",
            emitted.host_swift
        );
        assert!(
            emitted
                .pkg_swift
                .contains("_ value: Pkg::Package<H>.Api.Box<A>")
        );
        assert!(emitted.pkg_swift.contains("-> Pkg::Package<H>.Api.Box<A>"));
        assert_no_public_any(&emitted);
    }

    #[test]
    fn nominal_applications_are_opaque_host_indexed_and_grouping_canonical() {
        let package = single_api_package(
            "mod api; pub type { Opaque[A][B]: A & B { mk; get; }; }; pub type { Construct[A][B]: A & B { pub mk; get; }; }; pub type { Project[A][B]: A & B { mk; pub get; }; }; pub type { Both[A][B]: A & B { pub mk; pub get; }; }; pub type { Packed[A][B] <Hidden>: A & B & Hidden { pub mk; pub get; }; };",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit Swift");
        for name in ["Opaque", "Construct", "Project", "Both", "Packed"] {
            assert!(
                emitted
                    .shapes_swift
                    .contains(&format!("public enum {name}Constructor {{}}"))
            );
            assert!(
                emitted
                    .shapes_swift
                    .contains(&format!("public typealias {name}<T0, T1> = Pkg::KioApply1<Pkg::KioApply1<{name}Constructor, T0>, T1>"))
            );
        }
        assert!(!emitted.pkg_swift.contains("KioNewtypeApplication_"));
        assert!(
            emitted.shapes_swift.contains(
                "public typealias KioApply2<F, T0, T1> = KioApply1<KioApply1<F, T0>, T1>"
            )
        );
        let application = emitted
            .ffi_swift
            .split("public struct KioApply1")
            .nth(1)
            .unwrap();
        let application = application.split('}').next().unwrap();
        assert!(!application.contains("public init") && !application.contains("public func value"));
        assert!(emitted.ffi_swift.contains("fileprivate init() {}"));
        assert_no_public_any(&emitted);
    }

    #[test]
    fn forall_sites_expose_exact_callable_and_implementation_protocols() {
        let package = single_api_package(
            "mod api; host type Text role(str); host fn apply(poly: [A] A -> A, value: Text) -> Text; host fn produce(_unit: .) -> [A] A;",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit Swift");

        assert!(
            emitted.shapes_swift.contains("public protocol KioForall_")
                && emitted
                    .shapes_swift
                    .contains("Implementation {\n    associatedtype H: PkgHost")
                && emitted.shapes_swift.contains(".Type")
                && emitted
                    .shapes_swift
                    .contains("func specialize<T>(_: T.Type) -> (T) -> T")
                && emitted
                    .shapes_swift
                    .contains("public func specialize<T>(asKioType _: T.Type = T.self)")
                && !emitted.shapes_swift.contains("public func call<"),
            "{}",
            emitted.shapes_swift
        );
        assert!(
            emitted
                .host_swift
                .contains("_ poly: Pkg::Package<Root>.Api.ApplyPoly")
                && emitted
                    .host_swift
                    .contains("-> Pkg::Package<Root>.Api.ProduceResult"),
            "{}",
            emitted.host_swift
        );
        assert!(
            emitted
                .ffi_swift
                .contains("public typealias ApplyPolyImplementation = Pkg::KioForall_")
                && emitted
                    .ffi_swift
                    .contains("public typealias ProduceResultImplementation = Pkg::KioForall_"),
            "{}",
            emitted.ffi_swift
        );
        assert!(!emitted.ffi_swift.contains("Env_api__apply_arg0"));
        assert!(!emitted.ffi_swift.contains("Env_api__produce_ret"));
        assert_no_public_any(&emitted);
    }

    #[test]
    fn callable_aliases_follow_structural_signature_paths() {
        let package = single_api_package(
            "mod api; host type N; host type Box[A]; host fn exchange[Outer][ More]( choice: (. -> N) | ([A] A -> A), product: (Outer -> More) & ([B] B -> Outer), wrapped: Box[[C] C -> Outer], callback: ((. -> N) | ([D] D -> D)) -> ((. -> N) | ([E] E -> E)) ) -> Box[[R] R -> More]; host fn nested(value: (([A] A -> A) & N) & ([B] B -> B)) -> .; host fn grouped(callback: ((. -> N) & ([A] A -> A)) -> .) -> .; pub type { Secret: [A] A -> A { mk; get; }; }; host fn opaque(value: Secret) -> Secret;",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit structural callable aliases");
        let ffi = &emitted.ffi_swift;
        for alias in [
            "ExchangeChoice",
            "ExchangeProduct",
            "GroupedCallbackArgument",
        ] {
            assert!(
                ffi.contains(&format!("public typealias {alias}")),
                "{alias}:\n{ffi}"
            );
        }
        for alias in [
            "ExchangeChoiceRight",
            "ExchangeProductRight",
            "ExchangeWrappedTypeArgument1",
            "ExchangeCallbackArgumentRight",
            "ExchangeCallbackResultRight",
            "ExchangeResultTypeArgument1",
            "NestedValueLeftLeft",
            "NestedValueRight",
            "GroupedCallbackArgumentRight",
        ] {
            let carrier = ffi
                .lines()
                .find(|line| {
                    line.contains(&format!("public typealias {alias}"))
                        && !line.contains("Implementation")
                })
                .unwrap_or_else(|| panic!("{alias}: {ffi}"));
            let implementation = ffi
                .lines()
                .find(|line| line.contains(&format!("public typealias {alias}Implementation = ")))
                .unwrap_or_else(|| panic!("{alias}: {ffi}"));
            let name = implementation
                .split(" = ")
                .nth(1)
                .unwrap()
                .strip_suffix("Implementation")
                .unwrap();
            assert!(carrier.contains(&format!(" = {name}<")), "{carrier}");
        }
        let product = ffi
            .lines()
            .find(|line| {
                line.trim_start()
                    .starts_with("public typealias ExchangeProduct<")
            })
            .unwrap();
        assert!(
            product.contains("ExchangeProduct<T0, T1>") && product.contains("(T0) -> T1"),
            "{product}"
        );
        assert!(!ffi.contains("public typealias Opaque"), "{ffi}");
        assert!(!ffi.contains("public typealias Env_"), "{ffi}");
        assert_no_public_any(&emitted);
    }

    #[test]
    fn explicit_sum_name_wins_over_contextual_result_alias() {
        let emitted = lower_package(
            &single_api_package("mod api; host type Number role(i32); pub type Choice = Number | .; host fn load() -> Choice; pub fn read() -> Choice { load() }"),
            "Pkg",
        ).expect("emit source-named Swift sum");
        assert!(
            emitted
                .ffi_swift
                .contains("public typealias Choice = Pkg::Sum<")
        );
        assert!(!emitted.ffi_swift.contains("public typealias LoadResult"));
        assert!(!emitted.ffi_swift.contains("public typealias ReadResult"));
        assert!(
            emitted
                .host_swift
                .contains("func load() -> Pkg::Package<Root>.Api.Choice")
        );
        assert!(
            emitted
                .pkg_swift
                .contains("func read() -> Pkg::Package<H>.Api.Choice")
        );
    }

    #[test]
    fn retained_structural_callable_aliases_keep_origin_and_binder_hygiene() {
        let package = single_api_package("mod api; pub fn unit() -> . { () }");
        let source = "sig pkg v(3); v(1) { breaking { add { mod api { host fn old_field0[H](value: ([A] A -> H) | (. -> H)) -> .; } } } } v(2) { nonbreaking { remove {  api.old_field0;  } } }";
        let file = crate::pass::parser::parse_signature_file(source, None)
            .expect("parse retained alias signature");
        let sig = (
            2,
            crate::sig::replay(&file).expect("replay retained alias signature"),
        );
        let emitted = lower_package_with_signature(&package, "Pkg", Some(&sig))
            .expect("emit retained aliases");
        assert!(
            emitted.host_swift.contains("func oldField0<H>("),
            "{}",
            emitted.host_swift
        );
        let ffi = &emitted.ffi_swift;
        assert!(
            ffi.contains("public typealias OldField0ValueLeft<C0>"),
            "{ffi}"
        );
        assert!(
            ffi.contains("public typealias OldField0ValueLeftImplementation = "),
            "{ffi}"
        );
        let lines = ffi.lines().collect::<Vec<_>>();
        for (index, line) in lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains("public typealias OldField0ValueLeft"))
        {
            assert!(
                index > 0 && lines[index - 1].contains("@available(*, deprecated"),
                "{line}\n{ffi}"
            );
        }
        assert!(!emitted.pkg_swift.contains("api__oldField0"));
        assert_no_public_any(&emitted);
    }

    #[test]
    fn retained_generic_callback_alias_uses_frozen_explicit_argument() {
        let package = single_api_package(
            "mod api; pub type Old_value = [U] U -> U; pub fn unit() -> . { () }",
        );
        let signature = r#"sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host fn old(callback: Archived_identity[Old_value]) -> Archived_identity[Old_value];
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type Archived_identity[P] = [T] (P & T) -> T;
        pub type Old_value = .;
      };
    };
  };
}

v(2) {
  breaking {
    modify {
      mod api {
        pub type Old_value = [U] U -> U;
      };
    };
    remove {
      api.Archived_identity;
    };
  };
  nonbreaking {
    remove {
      api.old;
    };
  };
}
"#;
        let file = crate::pass::parser::parse_signature_file(signature, None)
            .expect("parse the sealed callback history");
        let sig = (
            2,
            crate::sig::replay(&file).expect("replay callback history"),
        );
        let emitted = lower_package_with_signature(&package, "Pkg", Some(&sig))
            .expect("emit frozen callback aliases");
        let signature = "func old(_ callback: Pkg::Package<Root>.Api.ArchivedIdentity<Pkg::KioUnit>) -> Pkg::Package<Root>.Api.ArchivedIdentity<Pkg::KioUnit>";
        assert!(
            emitted.host_swift.contains(signature),
            "{}",
            emitted.host_swift
        );
        assert!(emitted.ffi_swift.contains("public typealias OldValue = "));
        assert!(
            emitted
                .ffi_swift
                .contains("public typealias ArchivedIdentity<KioType_0> = ")
        );
        assert!(
            !emitted
                .host_swift
                .contains("ArchivedIdentity<Pkg::Package<Root>.Api.OldValue>")
        );
    }

    #[test]
    fn callable_alias_paths_do_not_render_higher_kinded_containers_as_values() {
        let package = single_api_package(
            "mod api; host type Box[A]; host type Pair[A][B]; pub type { Holder[*F][A]: . { mk; get; }; }; host fn higher[*F](bound: Holder[F][ [A] A -> A], nominal: Holder[Box][ [B] B -> B], partial: Holder[Pair[[C] C -> C]][ .]) -> .;",
        );
        let emitted = lower_package(&package, "Pkg").expect("emit higher-kinded alias paths");
        let ffi = &emitted.ffi_swift;
        for context in [
            "HigherBoundTypeArgument2",
            "HigherNominalTypeArgument2",
            "HigherPartialTypeArgument1TypeArgument1",
        ] {
            assert!(
                ffi.contains(&format!("public typealias {context} = "))
                    && ffi.contains(&format!("public typealias {context}Implementation = ")),
                "{ffi}"
            );
        }
        for suffix in ["arg0_typearg0", "arg1_typearg0", "arg2_typearg0"] {
            assert!(
                !ffi.contains(&format!("public typealias Env_api__higher_{suffix}<")),
                "{ffi}"
            );
        }
        assert_no_public_any(&emitted);
    }

    #[test]
    fn structural_callable_alias_count_grows_with_occurrences() {
        for width in [4, 16] {
            let arms = vec!["[A] A -> A"; width].join(") | (");
            let source = format!("mod api; host fn many(value: ({arms})) -> .;");
            let emitted =
                lower_package(&single_api_package(&source), "Pkg").expect("emit wide aliases");
            assert_eq!(
                emitted.ffi_swift.matches("Implementation = ").count(),
                width
            );
            assert_eq!(
                emitted
                    .ffi_swift
                    .lines()
                    .filter(|line| line.contains("public typealias ManyValue")
                        && line.contains(" = Pkg::KioForall_")
                        && !line.contains("Implementation"))
                    .count(),
                width,
            );
        }
    }

    #[test]
    fn unrelated_live_declarations_do_not_perturb_existing_facade_names_or_types() {
        let base = lower_package(
            &single_api_package(
                "mod api; host type Box[A]; host fn round[A](value: Box[A]) -> Box[A];",
            ),
            "Pkg",
        )
        .expect("emit base Swift");
        let extended = lower_package(
            &single_api_package(
                "mod api; host type Box[A]; host fn round[A](value: Box[A]) -> Box[A]; host type Extra; host fn extra(value: Extra) -> Extra;",
            ),
            "Pkg",
        )
        .expect("emit extended Swift");

        for needle in ["func round<", ".Api.Box", "BoxConstructor", "KioApply1"] {
            assert!(
                [&base.host_swift, &base.shapes_swift, &base.ffi_swift]
                    .iter()
                    .any(|section| section.contains(needle)),
                "missing Swift declaration for {needle}"
            );
            let relevant = |source: &str| {
                source
                    .lines()
                    .filter(|line| line.contains(needle))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                relevant(&base.host_swift),
                relevant(&extended.host_swift),
                "host facade changed for {needle}"
            );
            assert_eq!(
                relevant(&base.shapes_swift),
                relevant(&extended.shapes_swift),
                "shape facade changed for {needle}"
            );
            assert_eq!(
                relevant(&base.ffi_swift),
                relevant(&extended.ffi_swift),
                "FFI aliases changed for {needle}"
            );
        }
    }

    #[test]
    fn same_leaf_literal_roles_use_exact_descriptor_identities() {
        let package = same_leaf_package();
        let descriptor = host_descriptor::build_host_descriptor(&package);
        let exact = exact_nullary_host_type_table(&descriptor);
        assert_eq!(
            exact.get(&("left".to_owned(), "Shared".to_owned())),
            Some(&Some(Role::I32))
        );
        assert_eq!(
            exact.get(&("right".to_owned(), "Shared".to_owned())),
            Some(&Some(Role::I64))
        );

        let emitted = lower_package(&package, "Pkg").expect("emit Swift");
        assert_eq!(
            emitted
                .host_swift
                .matches("associatedtype Shared\n")
                .count(),
            2,
            "{}",
            emitted.host_swift,
        );
        assert!(
            emitted
                .host_swift
                .contains("LeftProvider.Shared: Swift::ExpressibleByIntegerLiteral")
        );
        assert!(
            emitted
                .host_swift
                .contains("RightProvider.Shared: Swift::ExpressibleByIntegerLiteral")
        );
        assert!(
            emitted
                .implementation_swift
                .contains("(1 as H.LeftProvider.Shared)"),
            "{}",
            emitted.implementation_swift,
        );
        assert!(
            emitted
                .implementation_swift
                .contains("(2 as H.RightProvider.Shared)"),
            "{}",
            emitted.implementation_swift,
        );
        assert!(!emitted.implementation_swift.contains("(1 as Int32)"));
        assert!(!emitted.implementation_swift.contains("(2 as Int64)"));

        let left = "Pkg::Package<Root>.Left.Token";
        let right = "Pkg::Package<Root>.Right.Token";
        assert_ne!(left, right);
        assert!(
            emitted
                .host_swift
                .contains(&format!("_ value: {left}) -> {left}"))
        );
        assert!(
            emitted
                .host_swift
                .contains(&format!("_ value: {right}) -> {right}"))
        );
        assert!(emitted.shapes_swift.contains(
            "extension Package.Left {\n    // Exact opaque carrier for Kio newtype `left.Token`.\n    public struct Token:"
        ));
        assert!(emitted.shapes_swift.contains(
            "extension Package.Right {\n    // Exact opaque carrier for Kio newtype `right.Token`.\n    public struct Token:"
        ));
        assert_no_public_any(&emitted);
    }

    #[test]
    fn exact_host_type_member_names_are_injective() {
        assert_eq!(host_type_member_name("a/b", "c"), "a_b__c");
        assert_eq!(host_type_member_name("a_b_", "c"), "__kio_host_aB_u__c");
        assert_ne!(
            host_type_member_name("a_b_", "c"),
            host_type_member_name("a", "b_c_")
        );
        assert_ne!(
            host_type_member_name("a_b/c", "X"),
            host_type_member_name("a/b_c", "X")
        );
    }
}
