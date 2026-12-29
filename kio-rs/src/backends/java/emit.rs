//! Kio' -> Java lowering: a typed facade over the serialized-IR
//! interpreter body.
//!
//! The emitted artifact is four Java source files under the package
//! namespace (`specs/backends/java.md` § Output layout): the source-named
//! package handle (`<Handle>.java` — nominal namespace classes with one
//! typed method per export), the host contract (`<Handle>Host.java` — a
//! nominal interface with one method per `host fn`), the boundary shape
//! declarations (`Shapes.java`), and the interpreter
//! (`KioRuntime.java`, the verbatim `runtime.java` wrapped
//! package-private with a generated bootstrap).
//!
//! Body and public values share canonical binary structural, nominal and
//! callable carriers. The facade only selects native declaration parameter
//! groups and casts the interpreter's erased references to their checked
//! indices; role adapters run at the exact literal and condition operations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ast::Routed;
use crate::backends::boundary_facade::{
    BoundaryCallableHeadStage, BoundaryCallablePlan, BoundaryFacadePlan, BoundaryFacadeSiteId,
    BoundaryFacadeSiteOwner, BoundaryFacadeSupportOrigin, BoundaryNewtypePayloadPlan,
    BoundaryNewtypeSurface, BoundaryNominalDeclaration, BoundaryNominalDependencies,
    BoundaryNominalTypeParam, BoundaryPublicNewtypeInventoryEntry, CallableExecutionStage,
    CallableSourceParamAdapter, CallableValueStageLayout, FacadeBinderId, FacadeKind,
    FacadeShellId, FacadeUse, FacadeUseId, PreparedBoundaryCallableOriginRef,
    PreparedBoundaryCallableSite, PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
};
use crate::backends::public_names::{
    FacadeSelector, host_module_key, host_name_core, role_adapter_suffix,
};
use crate::backends::skin::{FfiDir, fnv1a_64_hex};
use crate::backends::value_plan::{ValueCapture, ValuePlan, ValueStageShape, ValueUse, ValueUseId};
use crate::pass::resolve::Package;

use super::naming::{
    CLASS_SCOPE, NamespaceClass, NominalKind, OBJECT_NULLARY_METHODS, conflicts_with_object,
    namespace_claim, namespace_classes, requires_argument_class, shadows_support_package,
};
#[cfg(all(test, feature = "surface"))]
use super::naming::{nominal_name, nominal_path};
use super::skin::{
    JAVA_INSTANCE_REFERENCE_SLOT_LIMIT, JavaHostBinding, JavaShapes, java_semantic_member,
    role_to_java_type,
};

const RUNTIME: &str = include_str!("runtime.java");

#[cfg(test)]
mod runtime_tests {
    use super::RUNTIME;

    #[test]
    fn guest_binding_does_not_collect_argument_slots() {
        let guest = RUNTIME
            .split_once("    private Object layer(")
            .unwrap()
            .1
            .split_once("    private Object nextLayer(")
            .unwrap()
            .0;
        assert!(!guest.contains("productSlots("));

        let host = RUNTIME
            .split_once("    private Object hostLayer(")
            .unwrap()
            .1
            .split_once("    private Object nextHostLayer(")
            .unwrap()
            .0;
        assert!(host.contains("productSlots("));
    }
}

fn push_java_deprecation(out: &mut String, origin: BoundaryFacadeSupportOrigin, indent: &str) {
    if let Some(removed_at) = origin.removed_at_version() {
        let note = java_deprecation_note(removed_at);
        out.push_str(&format!(
            "{indent}/** @deprecated {note} */\n{indent}@java.lang.Deprecated\n"
        ));
    }
}

fn java_deprecation_note(removed_at: u32) -> String {
    format!("Retained only for source compatibility after removal at contract v{removed_at}.")
}

fn java_deprecation_annotation(origin: BoundaryFacadeSupportOrigin) -> &'static str {
    if origin.removed_at_version().is_some() {
        "@java.lang.Deprecated "
    } else {
        ""
    }
}

fn java_generic_declaration(parameters: &[String]) -> String {
    if parameters.is_empty() {
        String::new()
    } else {
        format!("<{}>", parameters.join(", "))
    }
}

fn java_generic_use(parameters: &[String]) -> String {
    java_generic_declaration(parameters)
}

fn java_applied_type(base: &str, parameters: &[String]) -> String {
    format!("{base}{}", java_generic_use(parameters))
}

fn java_host_binding_parameters(binding: &JavaHostBinding) -> Vec<String> {
    (0..binding.type_arity)
        .map(|index| format!("KioHostArg_{index}"))
        .collect()
}

fn java_role_binding_public_type(binding: &JavaHostBinding) -> String {
    assert_eq!(
        binding.type_arity, 0,
        "literal roles are nullary host types"
    );
    if binding.retained_at.is_some() {
        format!("Shapes.{}", binding.carrier())
    } else {
        binding
            .type_parameter()
            .expect("live role binding has a native parameter")
    }
}

fn java_role_binding_body_type(binding: &JavaHostBinding) -> String {
    boxed_java_type(role_to_java_type(
        binding.role.expect("role adapter has a literal role"),
    ))
}

#[derive(Debug)]
pub struct EmitError {
    pub message: String,
}

impl EmitError {
    fn internal(detail: impl Into<String>) -> Self {
        Self {
            message: detail.into(),
        }
    }
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The emitted four-file Java package.
pub struct JavaPackage {
    /// Public facade class derived from the Kio package declaration.
    pub handle: String,
    /// `<Handle>.java` content.
    pub handle_java: String,
    /// `<Handle>Host.java` content.
    pub host_java: String,
    /// `Shapes.java` content.
    pub shapes_java: String,
    /// `KioRuntime.java` content.
    pub runtime_java: String,
}

pub fn lower_package(
    package: &Package<Routed>,
    namespace: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
) -> Result<JavaPackage, EmitError> {
    lower_package_with_history(package, namespace, sig, &[])
}

pub(crate) fn lower_package_with_history(
    package: &Package<Routed>,
    namespace: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<JavaPackage, EmitError> {
    let source_name = package.package_file().map_or_else(
        || namespace.rsplit('.').next().unwrap_or(namespace),
        |file| file.package_file.name.as_str(),
    );
    let handle = super::package_handle_name(source_name);
    for component in namespace.split('.') {
        if !crate::backends::skin::native_ascii_component_fits(component) {
            return Err(EmitError::internal(format!(
                "Java namespace component `{component}` exceeds the native filename component limit"
            )));
        }
    }
    let prepared =
        PreparedBoundaryCallableSites::collect(package, sig.map(|(_, replayed)| replayed))
            .map_err(|error| EmitError::internal(error.to_string()))?;
    let ir = crate::backends::serialized_runtime_ir::package_ir(
        package,
        crate::backends::serialized_runtime_ir::RuntimeStageRepresentation::Typed,
    )
    .map_err(EmitError::internal)?;
    let ir_json = serde_json::to_string(&ir)
        .map_err(|e| EmitError::internal(format!("cannot encode Java IR: {e}")))?;
    let aliases = prepared
        .public_aliases(package, sig.map(|(_, replayed)| replayed))
        .map_err(|error| EmitError::internal(error.to_string()))?;
    let rows = rows::prepare(&aliases, &prepared);
    let inventory = callback_inventory(&prepared, &rows)?;
    let mut shapes = JavaShapes::with_history(
        package,
        &prepared,
        &handle,
        history,
        rows.iter().map(|row| row.name.clone()),
        &inventory,
    );

    let host_names = JavaHostNames::new(&handle, &prepared, &mut shapes, history)?;
    let facade_names = JavaFacadeNames::new(&handle, &prepared, &shapes, history)?;

    let handle_java = render_handle(
        namespace,
        &handle,
        &prepared,
        &mut shapes,
        &host_names,
        &facade_names,
        &ir_json,
    )?;
    let host_java = render_host_interface(namespace, &handle, &prepared, &mut shapes, &host_names)?;
    let shapes_java = render_shapes_java(
        namespace,
        &shapes,
        &prepared,
        ir.body_value_plans(),
        &rows,
        &prepared.product_view_widths(&aliases),
    )?;
    let runtime_java = render_runtime(namespace, &shapes.names);

    Ok(JavaPackage {
        handle,
        handle_java,
        host_java,
        shapes_java,
        runtime_java,
    })
}

#[cfg(all(test, feature = "surface"))]
pub(super) fn test_callback_inventory(
    prepared: &PreparedBoundaryCallableSites,
) -> super::callbacks::Inventory {
    callback_inventory(prepared, &[]).expect("checked test callback inventory")
}

fn callback_inventory(
    prepared: &PreparedBoundaryCallableSites,
    rows: &[rows::Row<'_>],
) -> Result<super::callbacks::Inventory, EmitError> {
    let mut inventory = super::callbacks::Inventory::default();
    for site in prepared.sites() {
        inventory
            .site(
                site.site(),
                site.plan(),
                site.presentation(),
                site.nominals(),
            )
            .map_err(EmitError::internal)?;
    }
    for row in rows {
        inventory
            .row(row.name, &row.alias.values, &row.alias.nominals)
            .map_err(EmitError::internal)?;
    }
    let mut retained_payloads = prepared
        .retained_public_newtypes()
        .map(|entry| entry.name())
        .collect::<BTreeSet<_>>();
    for site in prepared.sites() {
        if retained_payloads.is_empty() {
            break;
        }
        for (name, declaration) in site.nominals().declarations() {
            if let BoundaryNominalDeclaration::Newtype {
                transparent_payload: Some(payload),
                ..
            } = declaration
                && retained_payloads.remove(name)
            {
                let values = payload.value_plan();
                inventory
                    .payload(
                        name,
                        values,
                        values.source(payload.payload_root()),
                        site.nominals(),
                    )
                    .map_err(EmitError::internal)?;
            }
        }
    }
    Ok(inventory)
}

// =========================================================================
// Export tree.
// =========================================================================

#[derive(Default)]
struct ExportNode {
    children: BTreeMap<String, ExportNode>,
    fns: Vec<ExportFn>,
}

struct ExportFn {
    leaf: String,
    method: String,
    argument_builder: Option<String>,
    /// Every value parameter's boundary Java type, across all value
    /// groups in declaration order — the interpreter's exported fn takes
    /// them flat (`runtime.java`'s `exportFn`).
    param_javas: Vec<String>,
    ret_java: String,
    site: BoundaryFacadeSiteId,
    param_uses: Vec<FacadeUseId>,
    ret_use: FacadeUseId,
    method_type_parameters: Vec<String>,
}

struct JavaPreparedCallable {
    method_type_parameters: Vec<String>,
    param_javas: Vec<String>,
    param_uses: Vec<FacadeUseId>,
    ret_java: String,
    ret_use: FacadeUseId,
}

/// Java's native argument list is a presentation of prepared semantic slots.
/// The interpreter's argument list is independently selected by execution
/// provenance; retained declarations need only this presentation view.
struct JavaParameters<'a> {
    product: String,
    stages: Vec<&'a CallableValueStageLayout>,
    wide: Option<WideArguments<'a>>,
    source_names: Vec<String>,
}

impl<'a> JavaParameters<'a> {
    fn ordinary(stages: &'a [CallableExecutionStage], product: &str) -> Self {
        Self {
            product: product.to_owned(),
            stages: stages
                .iter()
                .filter_map(|stage| match stage {
                    CallableExecutionStage::Value(layout) => Some(layout),
                    CallableExecutionStage::Type { .. } => None,
                })
                .collect(),
            wide: None,
            source_names: Vec::new(),
        }
    }

    fn head(
        site: PreparedBoundaryCallableSite<'a>,
        shapes: &JavaShapes<'_>,
        declared: &[String],
    ) -> Self {
        let stages = site.presentation().head_stages();
        let mut parameters = Self::ordinary(stages, shapes.names.support("Product"));
        if requires_argument_class(stages) {
            let shell = site
                .plan()
                .head_value_shell()
                .expect("a wide call has a prepared product");
            parameters.wide = Some(WideArguments::new(
                shapes.names.arguments(site.site()),
                shell,
                declared,
            ));
        } else {
            parameters.source_names =
                site.presentation()
                    .escaped_parameter_names("p", host_name_core, |name| {
                        // Restricted type names such as "record" are usable
                        // value parameters. Keep the JDK qualifier available.
                        name != "java"
                            && crate::backends::namespace::java_member_identifier_ok(name)
                    });
        }
        parameters
    }

    fn arity(&self) -> usize {
        if self.wide.is_some() {
            return 1;
        }
        self.stages
            .iter()
            .map(|stage| stage.public_parameter_count())
            .sum()
    }

    fn names(&self, prefix: &str) -> Vec<String> {
        if !self.source_names.is_empty() {
            return self.source_names.clone();
        }
        (0..self.arity())
            .map(|index| format!("{prefix}{index}"))
            .collect()
    }

    fn types(&self, slots: &[String]) -> Result<Vec<String>, EmitError> {
        if let Some(wide) = &self.wide {
            return Ok(vec![format!(
                "Shapes.{}{}",
                wide.name,
                java_generic_use(&wide.type_arguments(slots))
            )]);
        }
        let mut types = Vec::new();
        let mut offset = 0;
        for stage in &self.stages {
            for source in stage.source_params() {
                let range = source.facade_slots();
                let values = &slots[offset + range.start..offset + range.end];
                match source.adapter() {
                    CallableSourceParamAdapter::UnitValue => {}
                    CallableSourceParamAdapter::Identity => types.push(values[0].clone()),
                    CallableSourceParamAdapter::RightNest => {
                        types.push(java_binary_product_type(values, &self.product)?)
                    }
                }
            }
            offset += stage.facade_slot_count();
        }
        assert_eq!(
            offset,
            slots.len(),
            "Java presentation covers all semantic slots"
        );
        Ok(types)
    }

    fn declarations(&self, slots: &[String], prefix: &str) -> Result<Vec<String>, EmitError> {
        Ok(self
            .types(slots)?
            .iter()
            .zip(self.names(prefix))
            .map(|(ty, name)| format!("{ty} {name}"))
            .collect())
    }

    fn expand(&self, prefix: &str) -> Result<Vec<String>, EmitError> {
        if let Some(wide) = &self.wide {
            return Ok(wide
                .shell
                .ordered_keys()
                .iter()
                .map(|key| format!("{prefix}0.{}()", java_semantic_member(key)))
                .collect());
        }
        let names = self.names(prefix);
        let mut slots = Vec::new();
        let mut index = 0;
        for source in self.stages.iter().flat_map(|stage| stage.source_params()) {
            match source.adapter() {
                CallableSourceParamAdapter::UnitValue => continue,
                CallableSourceParamAdapter::Identity => slots.push(names[index].clone()),
                CallableSourceParamAdapter::RightNest => {
                    let shell = source
                        .product_shell()
                        .expect("prepared product parameter shell");
                    slots.extend(render_internal_product_slots(
                        &names[index],
                        shell.ordered_keys().len(),
                        &self.product,
                    )?);
                }
            }
            index += 1;
        }
        Ok(slots)
    }

    fn pack(&self, types: &[String], slots: &[String]) -> Result<Vec<String>, EmitError> {
        if let Some(wide) = &self.wide {
            return Ok(vec![wide.pack(types, slots)]);
        }
        let mut args = Vec::new();
        let mut offset = 0;
        for stage in &self.stages {
            for source in stage.source_params() {
                let range = source.facade_slots();
                let range = offset + range.start..offset + range.end;
                match source.adapter() {
                    CallableSourceParamAdapter::UnitValue => {}
                    CallableSourceParamAdapter::Identity => args.push(slots[range.start].clone()),
                    CallableSourceParamAdapter::RightNest => {
                        args.push(render_internal_product(&slots[range], &self.product)?)
                    }
                }
            }
            offset += stage.facade_slot_count();
        }
        assert_eq!(
            offset,
            slots.len(),
            "Java presentation covers all semantic slots"
        );
        Ok(args)
    }
}

/// Partition the declared slot types before adapting a call. Two method
/// variables may both become Object in the adapter but remain independent
/// choices in the public signature.
struct WideArguments<'a> {
    name: String,
    shell: &'a FacadeShellId,
    slot_parameters: Vec<usize>,
    representatives: Vec<usize>,
}

impl<'a> WideArguments<'a> {
    fn new(name: &str, shell: &'a FacadeShellId, declared: &[String]) -> Self {
        assert_eq!(shell.kind(), FacadeKind::Product);
        assert_eq!(shell.ordered_keys().len(), declared.len());
        let mut representatives = Vec::new();
        let mut indices = BTreeMap::new();
        let slot_parameters = declared
            .iter()
            .enumerate()
            .map(|(i, ty)| {
                *indices.entry(boxed_java_type(ty)).or_insert_with(|| {
                    representatives.push(i);
                    representatives.len() - 1
                })
            })
            .collect();
        Self {
            name: name.to_owned(),
            shell,
            slot_parameters,
            representatives,
        }
    }

    fn type_arguments(&self, types: &[String]) -> Vec<String> {
        assert_eq!(self.slot_parameters.len(), types.len());
        self.representatives
            .iter()
            .map(|index| boxed_java_type(&types[*index]))
            .collect()
    }

    fn pack(&self, types: &[String], slots: &[String]) -> String {
        assert_eq!(self.slot_parameters.len(), slots.len());
        let mut call = format!(
            "Shapes.{}.<{}>builder()",
            self.name,
            self.type_arguments(types).join(", ")
        );
        for (key, value) in self.shell.ordered_keys().iter().zip(slots) {
            write!(&mut call, ".{}({value})", java_semantic_member(key)).unwrap();
        }
        call.push_str(".build()");
        call
    }
}

/// Project only the JVM erasure fact needed by inherited Object methods.
pub(super) fn java_object_erased_parameters(
    plan: &BoundaryCallablePlan,
    stages: &[CallableExecutionStage],
    is_live_nullary_host: impl Fn(&QualifiedTypeName) -> bool,
) -> Result<Vec<bool>, EmitError> {
    if requires_argument_class(stages) {
        // The argument class itself never erases to Object.
        return Ok(vec![false]);
    }
    let parameters = JavaParameters::ordinary(stages, "Product");
    let slots = plan
        .entry()
        .head_stages
        .iter()
        .flat_map(|stage| match stage {
            BoundaryCallableHeadStage::Type { .. } => &[][..],
            BoundaryCallableHeadStage::Value { slots } => slots,
        })
        .map(|slot| match plan.facade().use_at(*slot) {
            FacadeUse::Bound { .. } => "Object".to_owned(),
            FacadeUse::Nominal { name, .. } if is_live_nullary_host(name) => "Object".to_owned(),
            _ => "java.lang.Void".to_owned(),
        })
        .collect::<Vec<_>>();
    Ok(parameters
        .types(&slots)?
        .iter()
        .map(|ty| ty == "Object")
        .collect())
}

fn live_erased_parameters(
    site: PreparedBoundaryCallableSite<'_>,
    shapes: &JavaShapes<'_>,
) -> Result<Vec<bool>, EmitError> {
    let erased =
        java_object_erased_parameters(site.plan(), site.presentation().head_stages(), |name| {
            shapes
                .host_binding(name)
                .is_some_and(|binding| binding.type_arity == 0 && binding.retained_at.is_none())
        })?;
    #[cfg(debug_assertions)]
    {
        let callable = render_prepared_callable(site, shapes)?;
        let params = JavaParameters::head(site, shapes, &callable.param_javas)
            .types(&callable.param_javas)?;
        debug_assert_eq!(
            erased,
            params
                .iter()
                .map(|param| param == "Object"
                    || param == "java.lang.Object"
                    || shapes.live_root_type_parameters().contains(param)
                    || callable.method_type_parameters.contains(param))
                .collect::<Vec<_>>()
        );
    }
    Ok(erased)
}

fn prepared_site<'a>(
    prepared: &'a PreparedBoundaryCallableSites,
    id: &BoundaryFacadeSiteId,
) -> Result<PreparedBoundaryCallableSite<'a>, EmitError> {
    prepared
        .site(id)
        .ok_or_else(|| EmitError::internal(format!("missing prepared Java facade site {id:?}")))
}

fn render_prepared_callable(
    site: PreparedBoundaryCallableSite<'_>,
    shapes: &JavaShapes<'_>,
) -> Result<JavaPreparedCallable, EmitError> {
    let plan = site.plan();
    let entry = plan.entry();
    let ret_use = entry.returned;
    let binders = prepared_callable_binders(site, shapes);
    let mut method_type_parameters = Vec::new();
    let mut param_javas = Vec::new();
    let mut param_uses = Vec::new();
    for stage in entry.head_stages {
        match stage {
            BoundaryCallableHeadStage::Type { id, .. } => {
                method_type_parameters.push(binders[&id].clone());
            }
            BoundaryCallableHeadStage::Value { slots } => {
                for slot in slots {
                    param_javas.push(render_prepared_use(
                        site,
                        plan.facade(),
                        site.nominals(),
                        *slot,
                        &binders,
                        shapes,
                    )?);
                    param_uses.push(*slot);
                }
            }
        }
    }
    let ret_java = if matches!(plan.facade().use_at(ret_use), FacadeUse::Unit { .. }) {
        "void".to_owned()
    } else {
        render_prepared_use(
            site,
            plan.facade(),
            site.nominals(),
            ret_use,
            &binders,
            shapes,
        )?
    };
    Ok(JavaPreparedCallable {
        method_type_parameters,
        param_javas,
        param_uses,
        ret_java,
        ret_use,
    })
}

fn java_value_plan<'a>(
    site: PreparedBoundaryCallableSite<'a>,
    plan: &'a BoundaryFacadePlan,
    shapes: &JavaShapes<'_>,
) -> Result<&'a ValuePlan, EmitError> {
    if std::ptr::eq(plan, site.plan().facade()) {
        return Ok(site.plan().value_plan());
    }
    let name = shapes
        .newtype_payload_plan_owner(plan)
        .ok_or_else(|| EmitError::internal("Java value use has no exact prepared plan owner"))?;
    match site.nominals().declaration(name) {
        Some(BoundaryNominalDeclaration::Newtype {
            transparent_payload: Some(payload),
            ..
        }) => Ok(payload.value_plan()),
        _ => Err(EmitError::internal(
            "Java value use omitted its prepared nominal payload",
        )),
    }
}

fn render_prepared_use(
    site: PreparedBoundaryCallableSite<'_>,
    plan: &BoundaryFacadePlan,
    nominals: &BoundaryNominalDependencies,
    id: FacadeUseId,
    binders: &BTreeMap<FacadeBinderId, String>,
    shapes: &JavaShapes<'_>,
) -> Result<String, EmitError> {
    let values = java_value_plan(site, plan, shapes)?;
    render_java_value_use(values, Some(nominals), values.source(id), binders, shapes)
}

fn java_value_stage_shape(
    values: &ValuePlan,
    root: ValueUseId,
    nominals: Option<&BoundaryNominalDependencies>,
    shapes: &JavaShapes<'_>,
) -> Result<ValueStageShape, EmitError> {
    values.stage_shape(root, |name| {
        if let Some(nominals) = nominals {
            nominals
                .declaration(name)
                .map(BoundaryNominalDeclaration::kind)
        } else {
            crate::backends::value_plan::nominal_declaration(shapes.package(), name)
                .map(|declaration| declaration.kind())
        }
        .ok_or_else(|| EmitError::internal("a Java stage capture omitted its exact nominal kind"))
    })
}

fn java_value_forall_name(identity: &str, shapes: &JavaShapes<'_>) -> String {
    match shapes.callbacks.get(identity) {
        Some(name) => format!("{}.{name}", shapes.names.support("Callbacks")),
        None => format!("KioStage_H{}", fnv1a_64_hex(identity)),
    }
}

fn render_java_value_use(
    values: &ValuePlan,
    nominals: Option<&BoundaryNominalDependencies>,
    id: ValueUseId,
    binders: &BTreeMap<FacadeBinderId, String>,
    shapes: &JavaShapes<'_>,
) -> Result<String, EmitError> {
    enum Task {
        Enter(ValueUseId),
        Finish(ValueUseId, usize),
        Application(usize),
        Stage(String, usize),
    }
    let mut pending = vec![Task::Enter(id)];
    let mut rendered = Vec::<String>::new();
    while let Some(task) = pending.pop() {
        match task {
            Task::Enter(id) => {
                if matches!(values.use_at(id), ValueUse::Forall { .. }) {
                    let shape = java_value_stage_shape(values, id, nominals, shapes)?;
                    let identity = shape
                        .plan
                        .identity(shape.plan.root(), shape.plan.ambient_binders());
                    pending.push(Task::Stage(
                        java_value_forall_name(&identity, shapes),
                        shape.captures.len(),
                    ));
                    for capture in shape.captures.into_iter().rev() {
                        match capture {
                            ValueCapture::Use(child) => pending.push(Task::Enter(child)),
                            ValueCapture::ApplicationPrefix { constructor, args } => {
                                pending.push(Task::Application(args.len()));
                                pending.extend(args.into_iter().rev().map(Task::Enter));
                                pending.push(Task::Enter(constructor));
                            }
                        }
                    }
                    continue;
                }
                let children = match values.use_at(id) {
                    ValueUse::Apply { constructor, args } => std::iter::once(*constructor)
                        .chain(args.iter().copied())
                        .collect::<Vec<_>>(),
                    ValueUse::Product { left, right } | ValueUse::Sum { left, right } => {
                        vec![*left, *right]
                    }
                    ValueUse::Function { domain, result, .. } => vec![*domain, *result],
                    _ => Vec::new(),
                };
                pending.push(Task::Finish(id, children.len()));
                pending.extend(children.into_iter().rev().map(Task::Enter));
            }
            Task::Finish(id, count) => {
                let children = rendered.split_off(rendered.len() - count);
                rendered.push(match values.use_at(id) {
                    ValueUse::Unit => format!("Shapes.{}", shapes.names.support("Unit")),
                    ValueUse::Bottom => "java.lang.Void".to_owned(),
                    ValueUse::Bound(binder) => binders.get(binder).cloned().ok_or_else(|| {
                        EmitError::internal("Java value plan refers to an unbound type parameter")
                    })?,
                    ValueUse::Nominal(name) => render_prepared_nominal(
                        name,
                        &[],
                        nominals.ok_or_else(|| {
                            EmitError::internal(
                                "a shaped Java stage must capture independent nominal leaves",
                            )
                        })?,
                        shapes,
                    )?,
                    ValueUse::Apply { .. } => {
                        render_java_application(&children[0], &children[1..], shapes)
                    }
                    ValueUse::Product { .. } | ValueUse::Sum { .. } | ValueUse::Function { .. } => {
                        let carrier = match values.use_at(id) {
                            ValueUse::Product { .. } => "Product",
                            ValueUse::Sum { .. } => "Sum",
                            _ => "Fn1",
                        };
                        let carrier = shapes.names.support(carrier);
                        format!(
                            "Shapes.{carrier}<{}, {}>",
                            boxed_java_type(&children[0]),
                            boxed_java_type(&children[1])
                        )
                    }
                    ValueUse::Forall { .. } => unreachable!("type stages use their shared shape"),
                });
            }
            Task::Application(count) => {
                let children = rendered.split_off(rendered.len() - count - 1);
                rendered.push(render_java_application(
                    &children[0],
                    &children[1..],
                    shapes,
                ));
            }
            Task::Stage(name, count) => {
                let arguments = rendered.split_off(rendered.len() - count);
                rendered.push(format!("Shapes.{name}{}", java_generic_use(&arguments)));
            }
        }
    }
    assert_eq!(rendered.len(), 1, "one Java value root is rendered");
    Ok(rendered.pop().expect("one rendered Java type"))
}

fn render_prepared_nominal(
    name: &QualifiedTypeName,
    args: &[String],
    nominals: &BoundaryNominalDependencies,
    shapes: &JavaShapes<'_>,
) -> Result<String, EmitError> {
    let declaration = nominals.declaration(name).ok_or_else(|| {
        EmitError::internal(format!(
            "prepared Java facade is missing nominal {}.{}",
            name.module_segments().join("."),
            name.name()
        ))
    })?;
    match declaration {
        BoundaryNominalDeclaration::HostType {
            type_params,
            binding: _,
        } => {
            if args.len() > type_params.len() {
                return Err(EmitError::internal("prepared Java host-type arity drift"));
            }
            let binding = shapes.host_binding(name).ok_or_else(|| {
                EmitError::internal("prepared Java host nominal has no exact root binding")
            })?;
            if !type_params.is_empty() {
                let constructor = render_nominal_constructor_marker_use(
                    name,
                    NominalKind::Host { storage: true },
                    shapes,
                );
                return Ok(if args.is_empty() {
                    constructor
                } else {
                    render_java_application(&constructor, args, shapes)
                });
            }
            if args.is_empty() {
                return Ok(if binding.retained_at.is_some() {
                    format!("Shapes.{}", binding.carrier())
                } else {
                    binding.type_parameter().ok_or_else(|| {
                        EmitError::internal("nullary Java host nominal has no root type parameter")
                    })?
                });
            }
            Ok(format!(
                "Shapes.{}{}",
                binding.carrier(),
                java_generic_use(args)
            ))
        }
        BoundaryNominalDeclaration::Newtype { type_params, .. } => {
            if args.len() > type_params.len() {
                return Err(EmitError::internal("prepared Java newtype arity drift"));
            }
            if !type_params.is_empty() {
                let constructor =
                    render_nominal_constructor_marker_use(name, NominalKind::Newtype, shapes);
                return Ok(if args.is_empty() {
                    constructor
                } else {
                    render_java_application(&constructor, args, shapes)
                });
            }
            let mut parameters = shapes.live_root_type_parameters().to_vec();
            parameters.extend(args.iter().cloned());
            Ok(format!(
                "Shapes.{}{}",
                shapes.names.path(name, NominalKind::Newtype).join("."),
                java_generic_use(&parameters)
            ))
        }
    }
}

#[cfg(all(test, feature = "surface"))]
fn java_newtype_carrier(name: &QualifiedTypeName) -> String {
    nominal_name(name, NominalKind::Newtype)
}

fn render_nominal_constructor_marker_use(
    name: &QualifiedTypeName,
    kind: NominalKind,
    shapes: &JavaShapes<'_>,
) -> String {
    let parameters = match kind {
        NominalKind::Host { .. } => Vec::new(),
        NominalKind::Newtype => shapes.live_root_type_parameters().to_vec(),
        NominalKind::Row => unreachable!("a Java row view is never a constructor marker"),
    };
    format!(
        "Shapes.{}{}",
        shapes.names.path(name, kind).join("."),
        java_generic_use(&parameters)
    )
}

fn render_java_application(constructor: &str, args: &[String], shapes: &JavaShapes<'_>) -> String {
    args.iter().fold(boxed_java_type(constructor), |head, arg| {
        format!(
            "Shapes.{}<{head}, {}>",
            shapes.names.support("Apply1"),
            boxed_java_type(arg)
        )
    })
}

fn boxed_java_type(ty: &str) -> String {
    match ty {
        "boolean" => "java.lang.Boolean".to_owned(),
        "byte" => "java.lang.Byte".to_owned(),
        "short" => "java.lang.Short".to_owned(),
        "int" => "java.lang.Integer".to_owned(),
        "long" => "java.lang.Long".to_owned(),
        "float" => "java.lang.Float".to_owned(),
        "double" => "java.lang.Double".to_owned(),
        other => other.to_owned(),
    }
}

#[derive(Clone, Copy)]
enum JavaFfiDirection {
    In,
    Out,
}

// Only the prepared Java type may select the index. Keep it explicit
// even where the enclosing Java invocation could infer a wider type.
fn indexed_boundary_value(ty: &str, expression: &str) -> String {
    format!("KioRuntime.<{ty}>boundaryValue({expression})")
}

fn convert_prepared_use(
    site: PreparedBoundaryCallableSite<'_>,
    id: FacadeUseId,
    binders: &BTreeMap<FacadeBinderId, String>,
    expression: &str,
    direction: JavaFfiDirection,
    shapes: &JavaShapes<'_>,
) -> Result<String, EmitError> {
    match direction {
        JavaFfiDirection::In => Ok(expression.to_owned()),
        JavaFfiDirection::Out => {
            let ty = render_prepared_use(
                site,
                site.plan().facade(),
                site.nominals(),
                id,
                binders,
                shapes,
            )?;
            Ok(if ty == "java.lang.Object" {
                expression.to_owned()
            } else if ty.contains('<')
                || shapes.live_root_type_parameters().contains(&ty)
                || binders.values().any(|bound| *bound == ty)
            {
                indexed_boundary_value(&ty, expression)
            } else {
                // Concrete non-generic carriers retain a checked class cast.
                format!("(({ty}) {expression})")
            })
        }
    }
}

fn pack_prepared_source_arguments(
    shapes: &JavaShapes<'_>,
    layout: Option<&CallableValueStageLayout>,
    converted: &[String],
) -> Result<Vec<String>, EmitError> {
    let Some(layout) = layout else {
        return Ok(converted.to_vec());
    };
    layout
        .source_params()
        .iter()
        .map(|source| {
            let range = source.facade_slots();
            let values = converted
                .get(range)
                .ok_or_else(|| EmitError::internal("prepared Java source range drift"))?;
            Ok(match source.adapter() {
                CallableSourceParamAdapter::UnitValue => {
                    format!("new Shapes.{}()", shapes.names.support("Unit"))
                }
                CallableSourceParamAdapter::Identity => values
                    .first()
                    .cloned()
                    .ok_or_else(|| EmitError::internal("empty Java identity source range"))?,
                CallableSourceParamAdapter::RightNest => {
                    let shell = source.product_shell().ok_or_else(|| {
                        EmitError::internal("Java RightNest source has no prepared product shell")
                    })?;
                    if shell.ordered_keys().len() != values.len() {
                        return Err(EmitError::internal("Java source product arity drift"));
                    }
                    render_internal_product(values, shapes.names.support("Product"))?
                }
            })
        })
        .collect()
}

fn prepared_callable_binders(
    site: PreparedBoundaryCallableSite<'_>,
    shapes: &JavaShapes<'_>,
) -> BTreeMap<FacadeBinderId, String> {
    let entries: Vec<_> = site
        .plan()
        .entry()
        .head_stages
        .into_iter()
        .filter_map(|stage| {
            let BoundaryCallableHeadStage::Type { id, .. } = stage else {
                return None;
            };
            let name = site
                .presentation()
                .type_parameter_label(id)
                .map(host_name_core)
                .unwrap_or_else(|| format!("KioCallType_{}", id.index()));
            Some((id, name))
        })
        .collect();
    let names = crate::backends::public_names::lexical_names(
        &entries,
        BTreeSet::new(),
        |name| shapes.method_parameter_name_unavailable(name),
        |_| Vec::new(),
    );
    entries.into_iter().map(|(id, _)| id).zip(names).collect()
}

fn pack_prepared_callable_arguments(
    shapes: &JavaShapes<'_>,
    site: PreparedBoundaryCallableSite<'_>,
    converted: &[String],
) -> Result<Vec<String>, EmitError> {
    let execution = site.execution().ok_or_else(|| {
        EmitError::internal("retained Java callable cannot own a live invocation adapter")
    })?;
    let mut cursor = 0usize;
    let mut raw = Vec::new();
    for stage in execution.head_stages() {
        let CallableExecutionStage::Value(layout) = stage else {
            continue;
        };
        let end = cursor
            .checked_add(layout.facade_slot_count())
            .ok_or_else(|| EmitError::internal("prepared Java facade slot count overflow"))?;
        let stage_values = converted
            .get(cursor..end)
            .ok_or_else(|| EmitError::internal("prepared Java callable slot range drift"))?;
        raw.extend(pack_prepared_source_arguments(
            shapes,
            Some(layout),
            stage_values,
        )?);
        cursor = end;
    }
    if cursor != converted.len() {
        return Err(EmitError::internal(
            "prepared Java callable left semantic arguments unconsumed",
        ));
    }
    Ok(raw)
}

fn expand_prepared_callable_arguments(
    shapes: &JavaShapes<'_>,
    site: PreparedBoundaryCallableSite<'_>,
) -> Result<Vec<String>, EmitError> {
    let execution = site.execution().ok_or_else(|| {
        EmitError::internal("retained Java callable cannot own a live host adapter")
    })?;
    let mut raw_index = 0usize;
    let mut public = Vec::new();
    for stage in execution.head_stages() {
        let CallableExecutionStage::Value(layout) = stage else {
            continue;
        };
        let raw = (0..layout.body_abi_arity())
            .map(|offset| format!("__a[{}]", raw_index + offset))
            .collect::<Vec<_>>();
        public.extend(expand_prepared_source_arguments(
            shapes,
            Some(layout),
            layout.facade_slot_count(),
            &raw,
        )?);
        raw_index += layout.body_abi_arity();
    }
    Ok(public)
}

fn expand_prepared_source_arguments(
    shapes: &JavaShapes<'_>,
    layout: Option<&CallableValueStageLayout>,
    slot_count: usize,
    raw: &[String],
) -> Result<Vec<String>, EmitError> {
    expand_prepared_source_arguments_in_domain(shapes, layout, slot_count, raw, false)
}

fn expand_prepared_source_arguments_in_domain(
    shapes: &JavaShapes<'_>,
    layout: Option<&CallableValueStageLayout>,
    slot_count: usize,
    raw: &[String],
    _internal_body: bool,
) -> Result<Vec<String>, EmitError> {
    let Some(layout) = layout else {
        return Ok(raw.to_vec());
    };
    let mut expanded = Vec::with_capacity(slot_count);
    for (source, raw) in layout.source_params().iter().zip(raw) {
        match source.adapter() {
            CallableSourceParamAdapter::UnitValue => {}
            CallableSourceParamAdapter::Identity => expanded.push(raw.clone()),
            CallableSourceParamAdapter::RightNest => {
                let shell = source.product_shell().ok_or_else(|| {
                    EmitError::internal("Java RightNest source has no prepared product shell")
                })?;
                expanded.extend(render_internal_product_slots(
                    raw,
                    shell.ordered_keys().len(),
                    shapes.names.support("Product"),
                )?);
            }
        }
    }
    if expanded.len() != slot_count {
        return Err(EmitError::internal(
            "prepared Java source expansion disagrees with semantic slots",
        ));
    }
    Ok(expanded)
}

fn render_internal_product(values: &[String], product: &str) -> Result<String, EmitError> {
    let Some((last, prefix)) = values.split_last() else {
        return Err(EmitError::internal(
            "prepared Java internal product has no values",
        ));
    };
    Ok(prefix.iter().rev().fold(last.clone(), |tail, value| {
        format!("new Shapes.{product}<>({value}, {tail})")
    }))
}

fn render_internal_product_slots(
    raw: &str,
    arity: usize,
    product: &str,
) -> Result<Vec<String>, EmitError> {
    if arity < 2 {
        return Err(EmitError::internal(
            "prepared Java internal RightNest has fewer than two slots",
        ));
    }
    let mut current = raw.to_owned();
    let mut slots = Vec::with_capacity(arity);
    for index in 0..arity {
        if index + 1 == arity {
            slots.push(current.clone());
        } else {
            slots.push(format!("((Shapes.{product}<?, ?>) {current}).left()"));
            current = format!("((Shapes.{product}<?, ?>) {current}).right()");
        }
    }
    Ok(slots)
}

fn export_node<'t>(root: &'t mut ExportNode, module_key: &str) -> &'t mut ExportNode {
    let mut node = root;
    for seg in module_key.split('/') {
        node = node.children.entry(seg.to_owned()).or_default();
    }
    node
}

fn collect_export_tree(
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    names: &JavaFacadeNames,
) -> Result<ExportNode, EmitError> {
    let mut root = ExportNode::default();
    // The prepared transaction is the sole public export inventory; module
    // syntax is private body metadata once these sites have been admitted.
    for site in prepared.sites() {
        let BoundaryFacadeSiteOwner::ExportedFunction { name } = site.site().owner() else {
            continue;
        };
        let callable = render_prepared_callable(site, shapes)?;
        let module_key = site.site().module_segments().join("/");
        export_node(&mut root, &module_key).fns.push(ExportFn {
            leaf: name.clone(),
            method: names.members[&export_method_id(&module_key, name)].clone(),
            argument_builder: names.members.get(&builder_id(&module_key, name)).cloned(),
            param_javas: callable.param_javas,
            ret_java: callable.ret_java,
            site: site.site().clone(),
            param_uses: callable.param_uses,
            ret_use: callable.ret_use,
            method_type_parameters: callable.method_type_parameters,
        });
    }
    Ok(root)
}

// =========================================================================
// Exact host-role operations (literal construction and condition inspection).
// =========================================================================

/// A lexical role value supplied to its exact declaration-owned adapter.
fn from_kio(java_ty: &str, expr: &str) -> String {
    match java_ty {
        "java.lang.String" => format!("((java.lang.String) {expr})"),
        "boolean" => format!("((java.lang.Boolean) {expr})"),
        "byte" => format!("((java.lang.Number) {expr}).byteValue()"),
        "short" => format!("((java.lang.Number) {expr}).shortValue()"),
        "int" => format!("((java.lang.Number) {expr}).intValue()"),
        "long" => format!("((java.lang.Number) {expr}).longValue()"),
        "float" => format!("((java.lang.Number) {expr}).floatValue()"),
        "double" => format!("((java.lang.Number) {expr}).doubleValue()"),
        "java.math.BigInteger" => format!("__big({expr})"),
        other => unreachable!("prepared Java host role has unknown body type {other}"),
    }
}

/// A declaration-owned role adapter's result in the interpreter's scalar form.
fn to_kio(java_ty: &str, expr: &str) -> String {
    match java_ty {
        "java.lang.String" | "java.math.BigInteger" | "boolean" => expr.to_owned(),
        "byte" | "short" | "int" | "long" => format!("java.math.BigInteger.valueOf({expr})"),
        "float" | "double" => format!("java.lang.Double.valueOf({expr})"),
        other => unreachable!("prepared Java host role has unknown body type {other}"),
    }
}

// =========================================================================
// `<Handle>.java`.
// =========================================================================

fn render_handle(
    namespace: &str,
    handle: &str,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &mut JavaShapes<'_>,
    host_names: &JavaHostNames,
    facade_names: &JavaFacadeNames,
    ir_json: &str,
) -> Result<String, EmitError> {
    let tree = collect_export_tree(prepared, shapes, facade_names)?;
    let root_parameters = shapes.live_root_type_parameters().to_vec();
    let root_declaration = java_generic_declaration(&root_parameters);
    let root_inference = if root_parameters.is_empty() { "" } else { "<>" };
    let handle_type = java_applied_type(handle, &root_parameters);
    let host_type = java_applied_type(&format!("{handle}Host"), &root_parameters);
    let calls_host = host_names.owners.values().any(|owner| owner.callable);
    let requires_host = calls_host || shapes.has_live_host_binding();
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n");
    out.push_str(&format!("package {namespace};\n\n"));
    out.push_str("/**\n");
    if requires_host {
        writeln!(out, " * Implement {{@link {namespace}.{handle}Host}} in your application and pass it to {{@link #create({namespace}.{handle}Host)}}.").unwrap();
    } else {
        out.push_str(" * Call {@link #create()} to start using this package. No host implementation is required.\n");
    }
    if !tree.children.is_empty() {
        writeln!(out, " * Follow the module fields to the functions you can call. See {{@link {namespace}.Shapes}} for value types.").unwrap();
    }
    out.push_str(" */\n");
    out.push_str(&format!(
        "public final class {handle}{root_declaration} {{\n"
    ));

    // Namespace fields (root children).
    for seg in tree.children.keys() {
        let selector = FacadeSelector::Module(seg.clone());
        let field = facade_names.field(&[], &selector);
        let class = facade_names
            .class(std::slice::from_ref(&selector))
            .reference(&root_parameters);
        out.push_str(&format!(
            "  /** Access exported calls under {{@code {seg}}}. */\n  public final {} {field};\n",
            java_applied_type(&class, &root_parameters)
        ));
    }
    out.push('\n');

    // Constructor: navigate the interpreter's export tree once.
    out.push_str(&format!(
        "  private {handle}(KioRuntime.KioObject __exports) {{\n"
    ));
    for seg in tree.children.keys() {
        let selector = FacadeSelector::Module(seg.clone());
        let field = facade_names.field(&[], &selector);
        let class = facade_names
            .class(std::slice::from_ref(&selector))
            .reference(&root_parameters);
        let runtime_key = selector.facade_name(true);
        out.push_str(&format!(
            "    this.{field} = new {class}{root_inference}((KioRuntime.KioObject) __exports.get(\"{}\"));\n",
            escape_java(&runtime_key)
        ));
    }
    out.push_str("  }\n\n");

    // Factory.
    if calls_host {
        out.push_str("  /** Create an independent instance. The factory reads each required provider once. */\n");
    } else {
        out.push_str(
            "  /** Create an independent instance. No provider methods are required. */\n",
        );
    }
    out.push_str(&format!(
        "  public static {root_declaration} {handle_type} create({host_type} host) {{\n    return new {handle}{root_inference}(KioRuntime.createPackage(KIO_IR_JSON, __hostRecord(host)));\n  }}\n\n"
    ));
    if !requires_host {
        out.push_str(&format!(
            "  /** Create an independent instance without a host. */\n  public static {root_declaration} {handle_type} create() {{\n    return new {handle}{root_inference}(KioRuntime.createPackage(KIO_IR_JSON, new KioRuntime.KioObject()));\n  }}\n\n"
        ));
    }

    // A shortened class may have to live directly under the handle.
    let mut detached = String::new();
    let mut path: Vec<FacadeSelector> = Vec::new();
    for (seg, child) in &tree.children {
        path.push(FacadeSelector::Module(seg.clone()));
        render_ns_class(
            &mut out,
            child,
            &path,
            &mut detached,
            prepared,
            shapes,
            facade_names,
        )?;
        path.pop();
    }
    out.push_str(&detached);

    out.push_str("  private static final java.lang.String KIO_IR_JSON = buildKioIrJson();\n\n");
    out.push_str("  private static java.lang.String buildKioIrJson() {\n");
    out.push_str(&java_chunked_string_builder(ir_json));
    out.push_str("  }\n\n");

    // Host adapter.
    out.push_str(&render_host_adapter(handle, prepared, shapes, host_names)?);

    out.push_str(
        "  private static java.math.BigInteger __big(java.lang.Object value) {\n    return value instanceof java.math.BigInteger big\n        ? big\n        : java.math.BigInteger.valueOf(((java.lang.Number) value).longValue());\n  }\n\n",
    );

    out.push_str("}\n");
    Ok(out)
}

fn module_owner(path: &[FacadeSelector]) -> String {
    path.iter()
        .map(FacadeSelector::source)
        .collect::<Vec<_>>()
        .join("/")
}

fn java_field_claim(
    path: &[FacadeSelector],
    selector: &FacadeSelector,
) -> crate::backends::public_names::PublicNameClaim {
    use crate::backends::public_names::PublicNameClaim;
    let owner = module_owner(path);
    let preferred = host_name_core(selector.source());
    let forbidden_keys = member_exclusions(
        &preferred,
        owner.is_empty() && shadows_support_package(&preferred),
    );
    PublicNameClaim {
        id: format!("java-export-field:module:{owner}:{}", selector.source()),
        scope: format!("java-export-fields:{owner}"),
        preferred,
        is_module: true,
        is_source: true,
        forbidden_keys,
    }
}

pub(super) fn java_export_projection(
    owner: &str,
    declaration: crate::backends::return_names::SourceDeclaration<'_>,
) -> crate::backends::return_names::ProjectedClaims {
    use crate::backends::return_names::{ProjectedClaims, SourceDeclaration};
    let mut claims = BTreeMap::new();
    let direct = BTreeSet::new();
    if matches!(declaration, SourceDeclaration::Nominal { .. }) {
        return ProjectedClaims { claims, direct };
    }
    let mut path = Vec::new();
    for segment in owner.split('/') {
        let selector = FacadeSelector::Module(segment.to_owned());
        let claim = java_field_claim(&path, &selector);
        let class = namespace_claim(&module_owner(&path), segment);
        claims.insert(class.id.clone(), class);
        claims.insert(claim.id.clone(), claim);
        path.push(selector);
    }
    ProjectedClaims { claims, direct }
}

#[cfg(feature = "cli")]
fn java_export_preferred(_: crate::backends::return_names::ReturnNameRole, source: &str) -> String {
    host_name_core(source)
}
fn java_member_family(name: &str) -> String {
    name.trim_end_matches('_').to_owned()
}
fn java_member_key(name: &str) -> String {
    name.to_owned()
}
fn java_member_fallback(name: &str, index: usize) -> Option<String> {
    Some(format!("{name}{}", "_".repeat(index + 1)))
}
fn java_export_reserved() -> BTreeMap<String, BTreeSet<String>> {
    BTreeMap::from([(
        "java-export-fields:".to_owned(),
        BTreeSet::from(["java".to_owned()]),
    )])
}
#[cfg(feature = "cli")]
pub(super) const JAVA_EXPORT_POLICY: crate::backends::return_names::ReturnNamePolicy =
    crate::backends::return_names::ReturnNamePolicy {
        preferred: java_export_preferred,
        // Include classfile collisions when deciding which histories to replay.
        family: |name| java_member_family(name).to_ascii_lowercase(),
        key: java_member_key,
        fallback: java_member_fallback,
        reserved: java_export_reserved,
    };

fn method_claim(
    id: String,
    scope: String,
    leaf: &str,
    erased: &[bool],
) -> crate::backends::public_names::PublicNameClaim {
    let preferred = host_name_core(leaf);
    let forbidden_keys = member_exclusions(&preferred, conflicts_with_object(&preferred, erased));
    crate::backends::public_names::PublicNameClaim {
        id,
        scope,
        preferred,
        is_module: false,
        is_source: true,
        forbidden_keys,
    }
}

fn export_method_id(owner: &str, leaf: &str) -> String {
    format!("java-export-method:{owner}:{leaf}")
}

fn export_method_scope(owner: &str) -> String {
    format!("java-export-methods:{owner}")
}

#[cfg(feature = "cli")]
pub(super) fn export_method_family(owner: &str, leaf: &str) -> (String, String) {
    (
        export_method_scope(owner),
        java_member_family(&host_name_core(leaf)),
    )
}

fn builder_id(owner: &str, leaf: &str) -> String {
    format!("java-export-builder:{owner}:{leaf}")
}

pub(super) fn builder_claim(
    owner: &str,
    leaf: &str,
) -> crate::backends::public_names::PublicNameClaim {
    crate::backends::public_names::PublicNameClaim {
        id: builder_id(owner, leaf),
        scope: export_method_scope(owner),
        preferred: format!("{}Arguments", host_name_core(leaf)),
        is_module: false,
        is_source: false,
        forbidden_keys: BTreeSet::new(),
    }
}

pub(super) fn export_method_claim(
    owner: &str,
    leaf: &str,
    erased: &[bool],
) -> crate::backends::public_names::PublicNameClaim {
    method_claim(
        export_method_id(owner, leaf),
        export_method_scope(owner),
        leaf,
        erased,
    )
}

struct JavaFacadeNames {
    members: BTreeMap<String, String>,
    classes: BTreeMap<String, NamespaceClass>,
}
impl JavaFacadeNames {
    fn new(
        handle: &str,
        prepared: &PreparedBoundaryCallableSites,
        shapes: &JavaShapes<'_>,
        history: &[crate::backends::public_names::PublicNameDelta],
    ) -> Result<Self, EmitError> {
        use crate::backends::return_names::SourceDeclaration;
        let mut claims = BTreeMap::new();
        for site in prepared.sites().filter(|site| site.execution().is_some()) {
            if let BoundaryFacadeSiteOwner::ExportedFunction { name } = site.site().owner() {
                let owner = site.site().module_segments().join("/");
                let method =
                    export_method_claim(&owner, name, &live_erased_parameters(site, shapes)?);
                claims.insert(method.id.clone(), method);
                if requires_argument_class(site.presentation().head_stages()) {
                    let builder = builder_claim(&owner, name);
                    claims.insert(builder.id.clone(), builder);
                }
                claims.extend(
                    java_export_projection(&owner, SourceDeclaration::Function { leaf: name })
                        .claims,
                );
            }
        }
        let classes = namespace_classes(
            handle,
            claims
                .extract_if(.., |_, claim| claim.scope.starts_with(CLASS_SCOPE))
                .map(|(_, claim)| claim),
            history,
        )
        .map_err(EmitError::internal)?;
        let history = history
            .iter()
            .map(|delta| crate::backends::public_names::PublicNameDelta {
                generation: delta.generation,
                added: delta
                    .added
                    .iter()
                    .filter(|claim| claim.scope.starts_with("java-export-"))
                    .cloned()
                    .collect(),
                removed: delta
                    .removed
                    .iter()
                    .filter(|id| id.starts_with("java-export-"))
                    .cloned()
                    .collect(),
            })
            .collect::<Vec<_>>();
        let names = crate::backends::public_names::allocate_public_names(
            &claims.into_values().collect::<Vec<_>>(),
            &history,
            &java_export_reserved(),
            java_member_family,
            java_member_key,
            java_member_fallback,
        )
        .map_err(EmitError::internal)?;
        Ok(Self {
            members: names,
            classes,
        })
    }
    fn class(&self, path: &[FacadeSelector]) -> &NamespaceClass {
        let owner = module_owner(path);
        &self.classes[&format!("{CLASS_SCOPE}{owner}")]
    }
    fn field(&self, path: &[FacadeSelector], selector: &FacadeSelector) -> &str {
        &self.members[&java_field_claim(path, selector).id]
    }
}

/// Block the illegal spelling itself. The allocator then tries underscores
/// after reserving preferred names such as a sibling's literal `native_`.
fn member_exclusions(preferred: &str, conflicts: bool) -> BTreeSet<String> {
    if conflicts || !crate::backends::namespace::java_member_identifier_ok(preferred) {
        BTreeSet::from([preferred.to_owned()])
    } else {
        BTreeSet::new()
    }
}

fn render_ns_class(
    out: &mut String,
    node: &ExportNode,
    path: &[FacadeSelector],
    detached: &mut String,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    facade_names: &JavaFacadeNames,
) -> Result<(), EmitError> {
    let root_parameters = shapes.live_root_type_parameters();
    let class = facade_names.class(path).name();
    let root_declaration = java_generic_declaration(root_parameters);
    let root_inference = if root_parameters.is_empty() { "" } else { "<>" };
    // Claim child namespace class names before rendering the body.
    let mut child_decls = Vec::new();
    for seg in node.children.keys() {
        let mut child_path = path.to_vec();
        let selector = FacadeSelector::Module(seg.clone());
        child_path.push(selector.clone());
        let child_class = facade_names.class(&child_path).reference(root_parameters);
        child_decls.push((seg.clone(), selector, child_class));
    }

    out.push_str(&format!(
        "  public static final class {class}{root_declaration} {{\n"
    ));
    for (seg, selector, child_class) in &child_decls {
        out.push_str(&format!(
            "    /** Access exported calls under {{@code {}/{seg}}}. */\n    public final {} {};\n",
            module_owner(path),
            java_applied_type(child_class, root_parameters),
            facade_names.field(path, selector)
        ));
    }
    for f in &node.fns {
        out.push_str(&format!(
            "    private final KioRuntime.KioFn __fn_{};\n",
            f.method
        ));
    }
    out.push('\n');
    out.push_str(&format!(
        "    private {class}(KioRuntime.KioObject __node) {{\n"
    ));
    for (_seg, selector, child_class) in &child_decls {
        let field = facade_names.field(path, selector);
        let runtime_key = selector.facade_name(false);
        out.push_str(&format!(
            "      this.{field} = new {child_class}{root_inference}((KioRuntime.KioObject) __node.get(\"{}\"));\n",
            escape_java(&runtime_key)
        ));
    }
    for f in &node.fns {
        let field = &f.method;
        out.push_str(&format!(
            "      this.__fn_{field} = (KioRuntime.KioFn) __node.get(\"{}\");\n",
            escape_java(&f.leaf)
        ));
    }
    out.push_str("    }\n");

    for f in &node.fns {
        let site = prepared_site(prepared, &f.site)?;
        let binders = prepared_callable_binders(site, shapes);
        let method = &f.method;
        let method_generics = java_generic_declaration(&f.method_type_parameters);
        let method_prefix = if method_generics.is_empty() {
            String::new()
        } else {
            format!("{method_generics} ")
        };
        let parameters = JavaParameters::head(site, shapes, &f.param_javas);
        if let Some(wide) = &parameters.wide {
            let builder = f
                .argument_builder
                .as_ref()
                .expect("wide export has an argument builder");
            let types = java_generic_use(&wide.type_arguments(&f.param_javas));
            let name = &wide.name;
            out.push_str(&format!(
                "\n    public {method_prefix}Shapes.{name}.Builder{types} {builder}() {{\n      return Shapes.{name}.builder();\n    }}\n"
            ));
        }
        let params = parameters.declarations(&f.param_javas, "p")?;
        let flat_parameters = parameters.expand("p")?;
        let converted: Vec<String> = f
            .param_uses
            .iter()
            .zip(flat_parameters)
            .map(|(use_id, parameter)| {
                convert_prepared_use(
                    site,
                    *use_id,
                    &binders,
                    &parameter,
                    JavaFfiDirection::In,
                    shapes,
                )
            })
            .collect::<Result<_, _>>()?;
        let args = pack_prepared_callable_arguments(shapes, site, &converted)?;
        let call = format!("__fn_{method}.call({})", args.join(", "));
        out.push('\n');
        push_callable_doc(out, shapes, site, &parameters, "    ");
        if f.ret_java == "void" {
            out.push_str(&format!(
                "    public {method_prefix}void {method}({}) {{\n      {call};\n    }}\n",
                params.join(", ")
            ));
        } else {
            out.push_str(&format!(
                "    public {method_prefix}{ret} {method}({}) {{\n      return {conv};\n    }}\n",
                params.join(", "),
                ret = f.ret_java,
                conv = convert_prepared_use(
                    site,
                    f.ret_use,
                    &binders,
                    &call,
                    JavaFfiDirection::Out,
                    shapes,
                )?
            ));
        }
    }
    for (seg, selector, _) in &child_decls {
        let mut child_path = path.to_vec();
        child_path.push(selector.clone());
        let mut child = String::new();
        render_ns_class(
            &mut child,
            &node.children[seg],
            &child_path,
            detached,
            prepared,
            shapes,
            facade_names,
        )?;
        if facade_names.class(&child_path).detached {
            detached.push_str(&child);
        } else {
            for line in child.lines() {
                if !line.is_empty() {
                    out.push_str("  ");
                    out.push_str(line);
                }
                out.push('\n');
            }
        }
    }
    out.push_str("  }\n\n");
    Ok(())
}

// =========================================================================
// Host interface + adapter.
// =========================================================================

/// Owner-scoped names shared by the host contract and the captured adapter.
struct JavaHostNames {
    owners: BTreeMap<String, JavaHostOwner>,
    names: BTreeMap<String, String>,
}

#[derive(Default)]
struct JavaHostOwner {
    bindings: Vec<JavaHostBinding>,
    sites: Vec<BoundaryFacadeSiteId>,
    callable: bool,
}

impl JavaHostOwner {
    fn has_provider(&self) -> bool {
        self.callable
            || !self.sites.is_empty()
            || self.bindings.iter().any(|binding| binding.role.is_some())
    }
}

pub(super) fn host_claim(role: &str, owner: &str, leaf: &str) -> String {
    format!("{role}:{owner}:{leaf}")
}

pub(super) fn owner_type_stem(source: &str) -> String {
    let mut stem = host_name_core(source);
    if let Some((at, ch)) = stem.char_indices().find(|(_, ch)| ch.is_ascii_alphabetic()) {
        stem.replace_range(at..at + 1, &ch.to_ascii_uppercase().to_string());
    }
    stem
}

fn owner_stem(path: &str) -> String {
    let mut segments = path.split('/');
    let mut stem = host_name_core(segments.next().unwrap_or_default());
    for segment in segments {
        stem.push_str(&owner_type_stem(segment));
    }
    stem
}

fn binding_member(leaf: &str, direction: FfiDir) -> String {
    let mut stem = host_name_core(leaf);
    if let Some((at, ch)) = stem.char_indices().find(|(_, ch)| ch.is_ascii_alphabetic()) {
        stem.replace_range(at..at + 1, &ch.to_ascii_lowercase().to_string());
    }
    format!("{stem}{}", owner_type_stem(role_adapter_suffix(direction)))
}

#[derive(Default)]
pub(super) struct JavaClaimOwner {
    pub(super) bindings: BTreeSet<String>,
    pub(super) functions: BTreeMap<String, Vec<bool>>,
}

pub(super) fn java_host_claims(
    owners: &BTreeMap<String, JavaClaimOwner>,
    handle: &str,
) -> (
    Vec<crate::backends::public_names::PublicNameClaim>,
    BTreeMap<String, BTreeSet<String>>,
) {
    use crate::backends::public_names::PublicNameClaim;
    let mut claims = Vec::new();
    let mut reserved = BTreeMap::<String, BTreeSet<String>>::new();
    reserved.insert(
        "getters".into(),
        OBJECT_NULLARY_METHODS
            .into_iter()
            .map(str::to_owned)
            .collect(),
    );
    for (path, owner) in owners {
        let stem = owner_stem(path);
        for (role, scope, preferred) in [
            ("type", "owner-types", owner_type_stem(&stem)),
            ("getter", "getters", stem),
        ] {
            let forbidden_keys = if scope == "getters" {
                member_exclusions(&preferred, false)
            } else if preferred == format!("{handle}Host")
                || !crate::backends::skin::native_ascii_component_fits(&format!(
                    "{handle}Host${preferred}.class"
                ))
            {
                [preferred.to_ascii_lowercase()].into_iter().collect()
            } else {
                BTreeSet::new()
            };
            claims.push(PublicNameClaim {
                id: host_claim(role, path, ""),
                scope: scope.into(),
                preferred,
                is_module: true,
                is_source: true,
                forbidden_keys,
            });
        }
        let scope = format!("owner:{path}");
        for binding in &owner.bindings {
            for (role, direction) in [("from", FfiDir::Out), ("to", FfiDir::In)] {
                claims.push(PublicNameClaim {
                    id: host_claim(role, path, binding),
                    scope: scope.clone(),
                    preferred: binding_member(binding, direction),
                    is_module: false,
                    is_source: false,
                    forbidden_keys: BTreeSet::new(),
                });
            }
        }
        for (name, erased) in &owner.functions {
            claims.push(method_claim(
                host_claim("fn", path, name),
                scope.clone(),
                name,
                erased,
            ));
        }
    }
    (claims, reserved)
}

/// Widen the owner-type family only when a collision fallback can reach
/// another preferred classfile name under the complete component budget.
pub(super) fn java_owner_wide<'a>(
    claims: impl IntoIterator<Item = &'a crate::backends::public_names::PublicNameClaim>,
    handle: &str,
) -> bool {
    let mut candidates = BTreeMap::<&str, usize>::new();
    for claim in claims
        .into_iter()
        .filter(|claim| claim.scope == "owner-types")
    {
        candidates
            .entry(&claim.id)
            .and_modify(|length| *length = (*length).max(claim.preferred.len()))
            .or_insert(claim.preferred.len());
    }
    let overhead = format!("{handle}Host$.class").len();
    candidates.values().any(|length| {
        overhead
            .checked_add(*length)
            .and_then(|n| n.checked_add(candidates.len()))
            .is_none_or(|n| n > crate::backends::skin::NATIVE_ASCII_COMPONENT_MAX)
    })
}

fn java_owner_fallback(name: &str, index: usize, limit: usize) -> Option<String> {
    let count = index.checked_add(1)?;
    let readable = crate::backends::skin::bounded_stem_ordinal(name, limit, '_', count);
    if limit > 2 || readable.is_some() {
        return readable;
    }
    const FIRST: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ_$";
    const REST: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_$";
    if limit == 1 {
        return FIRST
            .iter()
            .copied()
            .filter(|ch| *ch != b'_')
            .nth(index)
            .map(|ch| (ch as char).to_string());
    }
    if limit == 0 {
        return None;
    }
    let first_tiny_index = limit.saturating_sub(name.len());
    let tiny_index = index.checked_sub(first_tiny_index)?;
    let first = *FIRST.get(tiny_index / REST.len())?;
    let second = REST[tiny_index % REST.len()];
    Some(format!("{}{}", first as char, second as char))
}

impl JavaHostNames {
    fn new(
        handle: &str,
        prepared: &PreparedBoundaryCallableSites,
        shapes: &mut JavaShapes<'_>,
        history: &[crate::backends::public_names::PublicNameDelta],
    ) -> Result<Self, EmitError> {
        use crate::backends::public_names::allocate_public_names;
        let mut owners = BTreeMap::<String, JavaHostOwner>::new();
        for binding in shapes.host_bindings() {
            let owner = binding.name.module_segments().join("/");
            let entry = owners.entry(owner).or_default();
            entry.callable |= binding.retained_at.is_none() && binding.role.is_some();
            entry.bindings.push(binding.clone());
        }
        for site in prepared.sites() {
            if !matches!(
                site.site().owner(),
                BoundaryFacadeSiteOwner::HostFunction { .. }
            ) {
                continue;
            }
            let owner = site.site().module_segments().join("/");
            let entry = owners.entry(owner).or_default();
            entry.callable |= matches!(site.origin(), PreparedBoundaryCallableOriginRef::Live(_));
            entry.sites.push(site.site().clone());
        }
        let mut inventory = BTreeMap::<String, JavaClaimOwner>::new();
        for (path, owner) in &owners {
            if !owner.has_provider() {
                continue;
            }
            let entry = inventory.entry(path.clone()).or_default();
            entry.bindings.extend(
                owner
                    .bindings
                    .iter()
                    .filter(|binding| binding.role.is_some())
                    .map(|binding| binding.name.name().to_owned()),
            );
            for id in &owner.sites {
                let site = prepared_site(prepared, id)?;
                let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
                    unreachable!()
                };
                let erased = live_erased_parameters(site, shapes)?;
                entry.functions.insert(name.clone(), erased);
            }
        }
        let (claims, reserved) = java_host_claims(&inventory, handle);
        let partition = |owner_types: bool| {
            claims
                .iter()
                .filter(|claim| (claim.scope == "owner-types") == owner_types)
                .cloned()
                .collect::<Vec<_>>()
        };
        let history_partition = |owner_types: bool| {
            history
                .iter()
                .map(|delta| crate::backends::public_names::PublicNameDelta {
                    generation: delta.generation,
                    added: delta
                        .added
                        .iter()
                        .filter(|claim| {
                            claim.scope != super::skin::ROOT_PARAMETER_SCOPE
                                && !claim.scope.starts_with("java-shapes:")
                                && !claim.scope.starts_with("java-export-")
                                && (claim.scope == "owner-types") == owner_types
                        })
                        .cloned()
                        .collect(),
                    removed: delta.removed.clone(),
                })
                .collect::<Vec<_>>()
        };
        let mut names = allocate_public_names(
            &partition(false),
            &history_partition(false),
            &reserved,
            java_member_family,
            java_member_key,
            java_member_fallback,
        )
        .map_err(EmitError::internal)?;
        let type_claims = partition(true);
        let type_limit = crate::backends::skin::NATIVE_ASCII_COMPONENT_MAX
            .saturating_sub(format!("{handle}Host$.class").len());
        if type_limit == 0 && !type_claims.is_empty() {
            return Err(EmitError::internal(format!(
                "Java host class `{handle}Host` leaves no room for a provider name in `{handle}Host$<provider>.class` within the native {}-byte filename component limit",
                crate::backends::skin::NATIVE_ASCII_COMPONENT_MAX,
            )));
        }
        let type_history = history_partition(true);
        let wide = java_owner_wide(
            type_history
                .iter()
                .flat_map(|delta| &delta.added)
                .chain(&type_claims),
            handle,
        );
        let type_names = allocate_public_names(
            &type_claims,
            &type_history,
            &reserved,
            |name| {
                if wide {
                    String::new()
                } else {
                    name.trim_end_matches('_').to_ascii_lowercase()
                }
            },
            str::to_ascii_lowercase,
            |name, index| java_owner_fallback(name, index, type_limit),
        )
        .map_err(EmitError::internal)?;
        let mut filenames = BTreeMap::new();
        for (id, name) in &type_names {
            let filename = format!("{handle}Host${name}.class");
            if !crate::backends::skin::native_ascii_component_fits(&filename) {
                return Err(EmitError::internal(format!(
                    "Java owner classfile `{filename}` exceeds the native component limit"
                )));
            }
            if let Some(previous) = filenames.insert(filename.to_ascii_lowercase(), id) {
                return Err(EmitError::internal(format!(
                    "distinct Java owners `{previous}` and `{id}` collide at classfile `{filename}`"
                )));
            }
        }
        if type_names
            .values()
            .any(|ty| shapes.live_root_type_parameters().contains(ty))
        {
            shapes.reserve_provider_names(handle, history, &type_names);
            for owner in owners.values_mut() {
                for binding in &mut owner.bindings {
                    binding.clone_from(
                        shapes
                            .host_binding(&binding.name)
                            .expect("allocated host binding"),
                    );
                }
            }
        }
        names.extend(type_names);
        Ok(Self { owners, names })
    }
    fn name(&self, role: &str, owner: &str, leaf: &str) -> &str {
        &self.names[&host_claim(role, owner, leaf)]
    }
}

fn render_host_interface(
    namespace: &str,
    handle: &str,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &mut JavaShapes<'_>,
    host_names: &JavaHostNames,
) -> Result<String, EmitError> {
    let root_parameters = shapes.live_root_type_parameters().to_vec();
    let root_declaration = java_generic_declaration(&root_parameters);
    let root_use = java_generic_use(&root_parameters);
    let mut out =
        format!("// Generated by Kio — do not edit by hand.\npackage {namespace};\n\n/**\n");
    let calls_host = host_names.owners.values().any(|owner| owner.callable);
    if calls_host || shapes.has_live_host_binding() {
        writeln!(out, " * Implement this interface in your application and pass it to {{@link {namespace}.{handle}#create({namespace}.{handle}Host)}}.").unwrap();
        if calls_host {
            out.push_str(" * Return a provider from each required getter. The host can implement compatible provider interfaces itself.\n");
        } else {
            out.push_str(
                " * An empty implementation is enough. No provider methods are required.\n",
            );
        }
    } else {
        writeln!(
            out,
            " * No host implementation is required. Call {{@link {namespace}.{handle}#create()}}."
        )
        .unwrap();
    }
    for binding in shapes.host_bindings() {
        if let Some(parameter) = binding.type_parameter() {
            writeln!(
                out,
                " * @param <{parameter}> Java type for {{@code {}.{}}}",
                binding.name.module_segments().join("/"),
                binding.name.name()
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        " */\npublic interface {handle}Host{root_declaration} {{"
    )
    .unwrap();
    for (path, owner) in &host_names.owners {
        let indent = if owner.has_provider() { "    " } else { "  " };
        if owner.has_provider() {
            let ty = host_names.name("type", path, "");
            let getter = host_names.name("getter", path, "");
            if owner.callable {
                writeln!(out, "  /** Return the operations for {{@code {path}}}. The factory calls this getter once. */\n  {ty}{root_use} {getter}();\n  /** Implement the operations for {{@code {path}}} and return the provider from {{@link {namespace}.{handle}Host#{getter}()}}. */").unwrap();
            } else {
                out.push_str(&format!("  /** Retained for source compatibility; this owner is not acquired. */\n  @java.lang.Deprecated\n  default {ty}{root_use} {getter}() {{ throw new java.lang.IllegalStateException(\"host owner {path} was removed\"); }}\n"));
            }
            if !owner.callable {
                out.push_str(
                    "  /** Retained only for source compatibility. */\n  @java.lang.Deprecated\n",
                );
            }
            out.push_str(&format!("  interface {ty}{root_declaration} {{\n"));
        }
        for binding in owner
            .bindings
            .iter()
            .filter(|binding| binding.role.is_some())
        {
            let public_type = java_role_binding_public_type(binding);
            let body_type = java_role_binding_body_type(binding);
            let from_kio = host_names.name("from", path, binding.name.name());
            let to_kio = host_names.name("to", path, binding.name.name());
            let qualified = format!(
                "{}.{}",
                binding.name.module_segments().join("/"),
                binding.name.name()
            );
            if let Some(removed_at) = binding.retained_at {
                out.push_str(&format!("{indent}/** Host type `{qualified}` was removed at contract v{removed_at}. */\n{indent}@java.lang.Deprecated\n{indent}default {public_type} {from_kio}({body_type} value) {{ throw new java.lang.IllegalStateException(\"host type {qualified} was removed at contract v{removed_at}\"); }}\n{indent}@java.lang.Deprecated\n{indent}default {body_type} {to_kio}({public_type} value) {{ throw new java.lang.IllegalStateException(\"host type {qualified} was removed at contract v{removed_at}\"); }}\n"));
            } else {
                out.push_str(&format!("{indent}/** Convert the Kio role value for {{@code {qualified}}} to its selected host type. */\n{indent}{public_type} {from_kio}({body_type} value);\n{indent}/** Convert the selected host value for {{@code {qualified}}} to its Kio role value. */\n{indent}{body_type} {to_kio}({public_type} value);\n"));
            }
        }
        for id in &owner.sites {
            let site = prepared_site(prepared, id)?;
            let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
                unreachable!()
            };
            let callable = render_prepared_callable(site, shapes)?;
            let ret = callable.ret_java.clone();
            let method_generics = java_generic_declaration(&callable.method_type_parameters);
            let method_prefix = if method_generics.is_empty() {
                String::new()
            } else {
                format!("{method_generics} ")
            };
            let parameters = JavaParameters::head(site, shapes, &callable.param_javas);
            let decls = parameters.declarations(&callable.param_javas, "p")?;
            let member = host_names.name("fn", path, name);
            push_callable_doc(&mut out, shapes, site, &parameters, indent);
            match site.origin() {
                PreparedBoundaryCallableOriginRef::Live(_) => out.push_str(&format!(
                    "{indent}{method_prefix}{ret} {member}({});\n",
                    decls.join(", ")
                )),
                PreparedBoundaryCallableOriginRef::Retained(metadata) => {
                    let removed_at = metadata.removed_at_version();
                    out.push_str(&format!("{indent}/** Removed at contract v{removed_at}; the package no longer calls it. */\n{indent}@java.lang.Deprecated\n{indent}default {method_prefix}{ret} {member}({}) {{ throw new java.lang.IllegalStateException(\"host fn {path}.{name} was removed at contract v{removed_at}\"); }}\n", decls.join(", ")));
                }
            }
        }
        if owner.has_provider() {
            out.push_str("  }\n");
        }
    }
    out.push_str("}\n");
    Ok(out)
}

fn render_host_adapter(
    handle: &str,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &mut JavaShapes<'_>,
    host_names: &JavaHostNames,
) -> Result<String, EmitError> {
    let root_parameters = shapes.live_root_type_parameters().to_vec();
    let root_declaration = java_generic_declaration(&root_parameters);
    let host_type = java_applied_type(&format!("{handle}Host"), &root_parameters);
    let mut out = String::new();
    out.push_str(&format!(
        "  private static {root_declaration} KioRuntime.KioObject __hostRecord({host_type} __host) {{\n"
    ));
    let mut owner_vars = BTreeMap::new();
    for (index, (path, owner)) in host_names.owners.iter().enumerate() {
        if !owner.callable {
            continue;
        }
        let var = format!("__owner{index}");
        let getter = host_names.name("getter", path, "");
        out.push_str(&format!("    var {var} = java.util.Objects.requireNonNull(__host.{getter}(), \"host owner {path}\");\n"));
        owner_vars.insert(path.clone(), var);
    }
    out.push_str("    KioRuntime.KioObject __r = new KioRuntime.KioObject();\n");
    out.push_str("    KioRuntime.KioObject __fromRole = new KioRuntime.KioObject();\n    KioRuntime.KioObject __toRole = new KioRuntime.KioObject();\n    __r.set(\"__fromRole\", __fromRole);\n    __r.set(\"__toRole\", __toRole);\n");
    for binding in shapes
        .host_bindings()
        .filter(|binding| binding.retained_at.is_none())
    {
        let Some(role) = binding.role else { continue };
        assert_eq!(
            binding.type_arity, 0,
            "literal roles are nullary host types"
        );
        let role_type = role_to_java_type(role);
        let native_type = java_role_binding_public_type(binding);
        let key = escape_java(&java_nominal_runtime_key(&binding.name));
        let owner = binding.name.module_segments().join("/");
        let receiver = &owner_vars[&owner];
        let from_name = host_names.name("from", &owner, binding.name.name());
        let to_name = host_names.name("to", &owner, binding.name.name());
        let from = from_kio(role_type, "__a[0]");
        let native = indexed_boundary_value(&native_type, "__a[0]");
        let to = to_kio(role_type, &format!("{receiver}.{to_name}({native})"));
        out.push_str(&format!(
            "    __fromRole.set(\"{key}\", (KioRuntime.KioFn) __a -> {receiver}.{from_name}({from}));\n    __toRole.set(\"{key}\", (KioRuntime.KioFn) __a -> {to});\n"
        ));
    }
    // Group live prepared sites by the interpreter's exact host-record
    // namespace key. Retained sites have no execution layout and therefore
    // cannot enter this private adapter record.
    let mut by_ns: BTreeMap<String, Vec<PreparedBoundaryCallableSite<'_>>> = BTreeMap::new();
    for site in prepared.sites() {
        let BoundaryFacadeSiteOwner::HostFunction { .. } = site.site().owner() else {
            continue;
        };
        if !matches!(site.origin(), PreparedBoundaryCallableOriginRef::Live(_)) {
            continue;
        }
        let module_path = site.site().module_segments().join("/");
        by_ns
            .entry(host_module_key(&module_path))
            .or_default()
            .push(site);
    }
    for (ns, fns) in &by_ns {
        out.push_str(&format!(
            "    KioRuntime.KioObject __ns_{ns} = new KioRuntime.KioObject();\n    __r.set(\"{ns}\", __ns_{ns});\n"
        ));
        for &site in fns {
            let BoundaryFacadeSiteOwner::HostFunction { name } = site.site().owner() else {
                unreachable!("the Java live host-site group contains only host functions")
            };
            let module_path = site.site().module_segments().join("/");
            let callable = render_prepared_callable(site, shapes)?;
            let ret = callable.ret_java.clone();
            let binders = prepared_callable_binders(site, shapes)
                .into_keys()
                .map(|binder| (binder, "java.lang.Object".to_owned()))
                .collect::<BTreeMap<_, _>>();
            let member = host_names.name("fn", &module_path, name);
            let receiver = &owner_vars[&module_path];
            let boundary_args = expand_prepared_callable_arguments(shapes, site)?;
            let args: Vec<String> = callable
                .param_uses
                .iter()
                .zip(boundary_args)
                .map(|(use_id, expression)| {
                    convert_prepared_use(
                        site,
                        *use_id,
                        &binders,
                        &expression,
                        JavaFfiDirection::Out,
                        shapes,
                    )
                })
                .collect::<Result<_, _>>()?;
            let parameter_types = callable
                .param_uses
                .iter()
                .map(|slot| {
                    render_prepared_use(
                        site,
                        site.plan().facade(),
                        site.nominals(),
                        *slot,
                        &binders,
                        shapes,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            let args = JavaParameters::head(site, shapes, &callable.param_javas)
                .pack(&parameter_types, &args)?;
            let call = format!("{receiver}.{member}({})", args.join(", "));
            let body = if ret == "void" {
                format!(
                    "{{ {call}; return new Shapes.{}(); }}",
                    shapes.names.support("Unit")
                )
            } else {
                convert_prepared_use(
                    site,
                    callable.ret_use,
                    &binders,
                    &call,
                    JavaFfiDirection::In,
                    shapes,
                )?
            };
            out.push_str(&format!(
                "    __ns_{ns}.set(\"{leaf}\", (KioRuntime.KioFn) __a -> {body});\n",
                leaf = escape_java(name),
            ));
        }
    }
    out.push_str("    return __r;\n  }\n\n");
    Ok(out)
}

// =========================================================================
// `Shapes.java` + `KioRuntime.java`.
// =========================================================================

#[path = "rows.rs"]
mod rows;

fn render_shapes_java(
    namespace: &str,
    shapes: &JavaShapes<'_>,
    prepared: &PreparedBoundaryCallableSites,
    body_plans: &[ValuePlan],
    rows: &[rows::Row<'_>],
    widths: &BTreeMap<usize, BoundaryFacadeSupportOrigin>,
) -> Result<String, EmitError> {
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n");
    out.push_str(&format!("package {namespace};\n\n"));
    let runtime = if shapes.names.runtime_shadowed() {
        // The top-level alias resolves the package runtime outside the source holder's scope.
        out.push_str("abstract class KioRuntime_Internal extends KioRuntime {}\n\n");
        "KioRuntime_Internal"
    } else {
        "KioRuntime"
    };
    out.push_str(
        "/** Types for the values your application passes to and receives from the package. */\n",
    );
    out.push_str("public final class Shapes {\n  private Shapes() {}\n");
    for site in prepared.sites() {
        if requires_argument_class(site.presentation().head_stages()) {
            let callable = render_prepared_callable(site, shapes)?;
            let parameters = JavaParameters::head(site, shapes, &callable.param_javas);
            render_argument_class(
                &mut out,
                parameters.wide.as_ref().expect("wide method"),
                site.support_origin(),
            );
        }
    }
    render_canonical_value_support(&mut out, &shapes.names, widths)?;
    render_prepared_forall_interfaces(&mut out, prepared, shapes, body_plans, rows)?;
    render_body_stage_factories(&mut out, body_plans, shapes, runtime)?;
    let mut nominals = JavaNominalTree::default();
    render_nominal_constructor_markers(&mut nominals, prepared, shapes)?;
    render_parameterized_host_carriers(&mut nominals, prepared, shapes)?;
    render_prepared_newtype_carriers(&mut out, &mut nominals, prepared, shapes, runtime)?;
    rows::render(&mut nominals, prepared, shapes, rows)?;
    nominals.render(&mut out, 1);
    out.push_str("}\n");
    Ok(out)
}

fn prepared_newtype_payload_owner<'a>(
    prepared: &'a PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    name: &QualifiedTypeName,
) -> Result<
    Option<(
        &'a BoundaryNewtypePayloadPlan,
        PreparedBoundaryCallableSite<'a>,
        BoundaryFacadeSupportOrigin,
    )>,
    EmitError,
> {
    let Some(owner) = shapes.newtype_payload_owner(name) else {
        return Ok(None);
    };
    let site = prepared.site(&owner.site).ok_or_else(|| {
        EmitError::internal(format!(
            "public Java newtype {}.{} has a missing indexed payload site",
            name.module_segments().join("."),
            name.name()
        ))
    })?;
    let Some(BoundaryNominalDeclaration::Newtype {
        transparent_payload: Some(payload),
        ..
    }) = site.nominals().declaration(name)
    else {
        return Err(EmitError::internal(format!(
            "public Java newtype {}.{} has an indexed site without its payload",
            name.module_segments().join("."),
            name.name()
        )));
    };
    Ok(Some((payload, site, owner.origin)))
}

fn render_prepared_forall_interfaces(
    out: &mut String,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    body_plans: &[ValuePlan],
    rows: &[rows::Row<'_>],
) -> Result<(), EmitError> {
    let mut interfaces = BTreeMap::<String, (String, String, BoundaryFacadeSupportOrigin)>::new();
    for site in prepared.sites() {
        for stage in site.plan().entry().head_stages {
            match stage {
                BoundaryCallableHeadStage::Type { .. } => {}
                BoundaryCallableHeadStage::Value { slots } => {
                    for slot in slots {
                        collect_java_forall_interfaces(
                            &mut interfaces,
                            site,
                            site.plan().facade(),
                            *slot,
                            site.support_origin(),
                            shapes,
                        )?;
                    }
                }
            }
        }
        collect_java_forall_interfaces(
            &mut interfaces,
            site,
            site.plan().facade(),
            site.plan().entry().returned,
            site.support_origin(),
            shapes,
        )?;
    }

    for (entry, origin) in prepared
        .public_newtypes()
        .map(|entry| (entry, BoundaryFacadeSupportOrigin::Live))
        .chain(prepared.retained_public_newtypes().map(|entry| {
            let removed_at_version = prepared
                .retained_public_newtype_removed_at(entry.name())
                .unwrap_or_else(|| {
                    unreachable!("a retained Java public newtype has removal provenance")
                });
            (
                entry,
                BoundaryFacadeSupportOrigin::Retained { removed_at_version },
            )
        }))
    {
        let Some((payload, site, _)) =
            prepared_newtype_payload_owner(prepared, shapes, entry.name())?
        else {
            continue;
        };
        collect_java_forall_interfaces(
            &mut interfaces,
            site,
            payload.facade(),
            payload.payload_root(),
            origin,
            shapes,
        )?;
    }

    for row in rows {
        let alias = row.alias;
        collect_java_value_forall_interfaces(
            &mut interfaces,
            &alias.values,
            Some(&alias.nominals),
            alias.values.root(),
            BoundaryFacadeSupportOrigin::Live,
            shapes,
        )?;
    }

    for values in body_plans {
        collect_java_value_forall_interfaces(
            &mut interfaces,
            values,
            None,
            values.root(),
            BoundaryFacadeSupportOrigin::Live,
            shapes,
        )?;
    }

    let public_origin = interfaces
        .values()
        .filter(|(identity, _, _)| shapes.callbacks.contains_key(identity))
        .map(|(_, _, origin)| *origin)
        .reduce(BoundaryFacadeSupportOrigin::join);
    for public in [false, true] {
        if public {
            let Some(origin) = public_origin else {
                continue;
            };
            let holder = shapes.names.support("Callbacks");
            out.push('\n');
            push_java_deprecation(out, origin, "  ");
            out.push_str(&format!(
                "  public static final class {holder} {{\n    private {holder}() {{}}\n"
            ));
        }
        for (identity, declaration, origin) in interfaces.values() {
            if shapes.callbacks.contains_key(identity) != public {
                continue;
            }
            let mut body = String::new();
            push_java_deprecation(&mut body, *origin, "  ");
            body.push_str(&declaration.replace(
                "__KIO_MEMBER_DEPRECATION__",
                java_deprecation_annotation(*origin),
            ));
            out.push('\n');
            for line in body.lines() {
                if public {
                    out.push_str("  ");
                }
                out.push_str(line);
                out.push('\n');
            }
        }
        if public {
            out.push_str("  }\n");
        }
    }
    Ok(())
}

fn collect_java_forall_interfaces(
    interfaces: &mut BTreeMap<String, (String, String, BoundaryFacadeSupportOrigin)>,
    site: PreparedBoundaryCallableSite<'_>,
    plan: &BoundaryFacadePlan,
    id: FacadeUseId,
    origin: BoundaryFacadeSupportOrigin,
    shapes: &JavaShapes<'_>,
) -> Result<(), EmitError> {
    let values = java_value_plan(site, plan, shapes)?;
    collect_java_value_forall_interfaces(
        interfaces,
        values,
        Some(site.nominals()),
        values.source(id),
        origin,
        shapes,
    )
}

fn collect_java_value_forall_interfaces(
    interfaces: &mut BTreeMap<String, (String, String, BoundaryFacadeSupportOrigin)>,
    values: &ValuePlan,
    nominals: Option<&BoundaryNominalDependencies>,
    root: ValueUseId,
    origin: BoundaryFacadeSupportOrigin,
    shapes: &JavaShapes<'_>,
) -> Result<(), EmitError> {
    let mut seen = vec![false; values.uses().len()];
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        if std::mem::replace(&mut seen[id.index()], true) {
            continue;
        }
        match values.use_at(id) {
            ValueUse::Unit | ValueUse::Bottom | ValueUse::Bound(_) | ValueUse::Nominal(_) => {}
            ValueUse::Apply { constructor, args } => {
                pending.push(*constructor);
                pending.extend(args.iter().copied());
            }
            ValueUse::Product { left, right } | ValueUse::Sum { left, right } => {
                pending.extend([*left, *right]);
            }
            ValueUse::Function { domain, result, .. } => {
                pending.extend([*domain, *result]);
            }
            ValueUse::Forall { result, .. } => {
                let shape = java_value_stage_shape(values, id, nominals, shapes)?;
                let identity = shape
                    .plan
                    .identity(shape.plan.root(), shape.plan.ambient_binders());
                let name = java_value_forall_name(&identity, shapes);
                let mut nested = shape
                    .plan
                    .ambient_binders()
                    .iter()
                    .enumerate()
                    .map(|(index, binder)| (*binder, format!("KioCaptured_{index}")))
                    .collect::<BTreeMap<_, _>>();
                let parameters = shape
                    .plan
                    .ambient_binders()
                    .iter()
                    .map(|binder| nested[binder].clone())
                    .collect::<Vec<_>>();
                let ValueUse::Forall {
                    binder,
                    result: shaped_result,
                } = shape.plan.use_at(shape.plan.root())
                else {
                    unreachable!("a stage shape preserves its leading type binder")
                };
                nested.insert(*binder, "KioType".to_owned());
                let ret =
                    render_java_value_use(&shape.plan, None, *shaped_result, &nested, shapes)?;
                let (visibility, leaf) = shapes
                    .callbacks
                    .get(&identity)
                    .map_or(("", name.as_str()), |leaf| ("public ", leaf.as_str()));
                let declaration = format!(
                    "  @java.lang.FunctionalInterface\n  {visibility}interface {leaf}{} {{\n    __KIO_MEMBER_DEPRECATION__public <KioType> {ret} advance();\n  }}\n",
                    java_generic_declaration(&parameters),
                );
                // A live body can need the same implementation as a deprecated
                // public signature. Only public uses determine its deprecation.
                if nominals.is_some() || !shapes.callbacks.contains_key(&identity) {
                    register_java_forall_interface(
                        interfaces,
                        name,
                        identity,
                        declaration,
                        origin,
                    )?;
                }
                pending.push(*result);
            }
        }
    }
    Ok(())
}

fn register_java_forall_interface(
    interfaces: &mut BTreeMap<String, (String, String, BoundaryFacadeSupportOrigin)>,
    name: String,
    identity: String,
    declaration: String,
    origin: BoundaryFacadeSupportOrigin,
) -> Result<(), EmitError> {
    if let Some((previous_identity, previous_declaration, previous_origin)) =
        interfaces.get_mut(&name)
    {
        if *previous_identity != identity || *previous_declaration != declaration {
            return Err(EmitError::internal(format!(
                "distinct prepared Java forall interfaces collide at bounded name `{name}`"
            )));
        }
        *previous_origin = previous_origin.join(origin);
    } else {
        interfaces.insert(name, (identity, declaration, origin));
    }
    Ok(())
}

fn stage_factory_name(identity: &str) -> String {
    format!("Factory_H{}", fnv1a_64_hex(identity))
}

fn render_body_stage_factories(
    out: &mut String,
    plans: &[ValuePlan],
    shapes: &JavaShapes<'_>,
    runtime: &str,
) -> Result<(), EmitError> {
    let mut factories = BTreeMap::<String, (String, String)>::new();
    let mut registrations = Vec::new();
    for (plan_index, plan) in plans.iter().enumerate() {
        for (node_index, node) in plan.uses().iter().enumerate() {
            let ValueUse::Forall { .. } = node else {
                continue;
            };
            let id = plan.use_id(node_index);
            let shape = java_value_stage_shape(plan, id, None, shapes)?;
            let identity = shape
                .plan
                .identity(shape.plan.root(), shape.plan.ambient_binders());
            let name = java_value_forall_name(&identity, shapes);
            let factory_name = stage_factory_name(&identity);
            let mut binders = shape
                .plan
                .ambient_binders()
                .iter()
                .map(|binder| (*binder, "java.lang.Object".to_owned()))
                .collect::<BTreeMap<_, _>>();
            let ValueUse::Forall { binder, result } = shape.plan.use_at(shape.plan.root()) else {
                unreachable!("a factored Java stage retains its leading binder")
            };
            binders.insert(*binder, "KioType".to_owned());
            let result = render_java_value_use(&shape.plan, None, *result, &binders, shapes)?;
            let parameters = vec!["java.lang.Object".to_owned(); shape.captures.len()];
            let carrier = java_applied_type(&name, &parameters);
            // The shared binder-dependent skeleton fixes the actual interface.
            // Its independent captures are erased only inside this private factory.
            let factory = format!(
                "  private static final class {factory_name} implements {runtime}.StageFactory {{\n\
                 \x20   static final {runtime}.StageFactory INSTANCE = new {factory_name}();\n\
                 \x20   public java.lang.Object create(java.util.function.Supplier<java.lang.Object> body) {{\n\
                 \x20     return new {carrier}() {{\n\
                 \x20       @java.lang.SuppressWarnings(\"unchecked\")\n\
                 \x20       public <KioType> {result} advance() {{ return ({result}) body.get(); }}\n\
                 \x20     }};\n\
                 \x20   }}\n\
                 \x20   @java.lang.SuppressWarnings(\"unchecked\")\n\
                 \x20   public java.lang.Object advance(java.lang.Object value) {{ return (({carrier}) value).<java.lang.Object>advance(); }}\n\
                 \x20 }}\n"
            );
            if let Some((previous, declaration)) = factories.get(&factory_name) {
                if previous != &identity || declaration != &factory {
                    return Err(EmitError::internal(format!(
                        "distinct Java stage factories collide at `{factory_name}`"
                    )));
                }
            } else {
                factories.insert(factory_name.clone(), (identity, factory));
            }
            registrations.push(format!(
                "    stages.put({runtime}.stageKey({plan_index}, {node_index}), {factory_name}.INSTANCE);\n"
            ));
        }
    }
    for (_, declaration) in factories.values() {
        out.push_str(declaration);
    }
    out.push_str(&format!("  static java.util.Map<java.lang.Long, {runtime}.StageFactory> stageFactories() {{\n    var stages = new java.util.HashMap<java.lang.Long, {runtime}.StageFactory>();\n"));
    for index in 0..registrations.len().div_ceil(128) {
        out.push_str(&format!("    registerStages{index}(stages);\n"));
    }
    out.push_str("    return java.util.Map.copyOf(stages);\n  }\n");
    for (index, chunk) in registrations.chunks(128).enumerate() {
        out.push_str(&format!(
            "  private static void registerStages{index}(java.util.Map<java.lang.Long, {runtime}.StageFactory> stages) {{\n"
        ));
        for line in chunk {
            out.push_str(line);
        }
        out.push_str("  }\n");
    }
    Ok(())
}

fn render_argument_class(
    out: &mut String,
    arguments: &WideArguments<'_>,
    origin: BoundaryFacadeSupportOrigin,
) {
    let name = &arguments.name;
    let shell = arguments.shell;
    let arity = shell.ordered_keys().len();
    let parameters = (0..arguments.representatives.len())
        .map(|index| format!("T{index}"))
        .collect::<Vec<_>>();
    let declaration = java_generic_declaration(&parameters);
    let use_ = java_generic_use(&parameters);
    let member_deprecated = java_deprecation_annotation(origin);
    let members = shell
        .ordered_keys()
        .iter()
        .map(java_semantic_member)
        .collect::<Vec<_>>();
    out.push('\n');
    push_java_deprecation(out, origin, "  ");
    out.push_str(&format!(
                "  public static final class {name}{declaration} {{\n    private final java.lang.Object[] values;\n\n    private {name}(java.lang.Object[] values) {{ this.values = values; }}\n"
            ));
    for (index, member) in members.iter().enumerate() {
        let parameter = arguments.slot_parameters[index];
        out.push_str(&format!(
                    "\n    @java.lang.SuppressWarnings(\"unchecked\")\n    {member_deprecated}public T{parameter} {member}() {{ return (T{parameter}) values[{index}]; }}\n"
                ));
    }
    out.push_str(&format!(
                "\n    {member_deprecated}public static {declaration} Builder{use_} builder() {{ return new Builder<>(); }}\n\n"
            ));
    push_java_deprecation(out, origin, "    ");
    out.push_str(&format!(
                "    public static final class Builder{declaration} {{\n      private final java.lang.Object[] values = new java.lang.Object[{arity}];\n"
            ));
    for (index, member) in members.iter().enumerate() {
        let parameter = arguments.slot_parameters[index];
        out.push_str(&format!(
                    "\n      {member_deprecated}public Builder{use_} {member}(T{parameter} value) {{\n        values[{index}] = value;\n        return this;\n      }}\n"
                ));
    }
    out.push_str(&format!(
                "\n      {member_deprecated}public {name}{use_} build() {{ return new {name}<>(values.clone()); }}\n    }}\n  }}\n"
            ));
}

fn render_java_support_template(
    mut template: &str,
    names: &super::naming::JavaNominalNames,
) -> String {
    let mut output = String::with_capacity(template.len());
    while let Some((before, slot)) = template.split_once("@kio(") {
        let (support, after) = slot
            .split_once(')')
            .expect("Java support template has a closed name slot");
        output.push_str(before);
        output.push_str(names.support(support));
        template = after;
    }
    output.push_str(template);
    output
}

fn render_canonical_value_support(
    out: &mut String,
    names: &super::naming::JavaNominalNames,
    widths: &BTreeMap<usize, BoundaryFacadeSupportOrigin>,
) -> Result<(), EmitError> {
    let unit = names.support("Unit");
    let product = names.support("Product");
    writeln!(
        out,
        "  /** The canonical unit value. */\n  public record {unit}() {{}}\n"
    )
    .unwrap();
    out.push_str("  /** The first field and the remaining value of a Kio product.");
    if let Some((width, _)) = widths
        .range(3..)
        .find(|(_, origin)| origin.removed_at_version().is_none())
    {
        write!(out, "\n   * Use {{@code {product}.asTuple{width}(value)}} to read {width} fields together\n   * and {{@code {product}.of(...)}} to build a product from its fields.").unwrap();
    }
    writeln!(
        out,
        " */\n  public record {product}<L, R>(L left, R right) {{"
    )
    .unwrap();
    rows::render_tuple_views(out, product, widths)?;
    out.push_str("  }\n\n");
    out.push_str(&render_java_support_template(
        "  public sealed interface @kio(Sum)<L, R> permits @kio(Left), @kio(Right) {}\n\
         \x20 public record @kio(Left)<L, R>(L value) implements @kio(Sum)<L, R> {}\n\
         \x20 public record @kio(Right)<L, R>(R value) implements @kio(Sum)<L, R> {}\n\n\
         \x20 @java.lang.FunctionalInterface\n  public interface @kio(Fn1)<A, R> { R apply(A value); }\n\n\
         \x20 /** A canonical application index; storage is owned by its exact declaration. */\n\
         \x20 public static final class @kio(Apply1)<F, A> {\n\
         \x20   private final java.lang.String identity;\n    private final java.lang.Object payload;\n\
         \x20   private @kio(Apply1)(java.lang.String identity, java.lang.Object payload) { this.identity = identity; this.payload = payload; }\n\
         \x20 }\n\n\
         \x20 private static java.lang.Object applicationPayload(@kio(Apply1)<?, ?> value, java.lang.String identity) {\n\
         \x20   if (!value.identity.equals(identity)) throw new java.lang.IllegalArgumentException(\"wrong nominal application identity\");\n\
         \x20   return value.payload;\n  }\n\n\
         \x20 static java.lang.Object createAppliedNominal(java.lang.String identity, java.lang.Object payload) {\n\
         \x20   return new @kio(Apply1)<>(identity, payload);\n  }\n\n\
         \x20 static java.lang.Object projectAppliedNominal(java.lang.String identity, java.lang.Object value) {\n\
         \x20   return applicationPayload((@kio(Apply1)<?, ?>) value, identity);\n  }\n",
        names,
    ));
    Ok(())
}

fn java_binary_product_type(types: &[String], product: &str) -> Result<String, EmitError> {
    let Some((last, prefix)) = types.split_last() else {
        return Err(EmitError::internal(
            "a grouped Java product has at least one slot",
        ));
    };
    Ok(prefix
        .iter()
        .rev()
        .fold(boxed_java_type(last), |right, left| {
            format!("Shapes.{product}<{}, {right}>", boxed_java_type(left))
        }))
}

fn java_nominal_runtime_key(name: &QualifiedTypeName) -> String {
    format!("{}\0{}", name.module_segments().join("/"), name.name())
}

#[derive(Default)]
struct JavaNominalTree {
    name: String,
    children: BTreeMap<String, JavaNominalTree>,
    declaration: Option<JavaNominalDeclaration>,
    origin: Option<BoundaryFacadeSupportOrigin>,
}

struct JavaNominalDeclaration {
    identity: (QualifiedTypeName, NominalKind),
    docs: String,
    header: String,
    body: String,
}

impl JavaNominalTree {
    fn insert(
        &mut self,
        path: &[String],
        declaration: JavaNominalDeclaration,
        origin: BoundaryFacadeSupportOrigin,
    ) -> Result<(), EmitError> {
        let mut node = self;
        for component in path {
            node = node
                .children
                .entry(component.to_ascii_lowercase())
                .or_insert_with(|| Self {
                    name: component.clone(),
                    ..Self::default()
                });
            if node.name != *component {
                return Err(EmitError::internal(format!(
                    "distinct Java nominal paths collide under case folding at Shapes.{}",
                    path.join("."),
                )));
            }
            node.origin = Some(node.origin.map_or(origin, |current| current.join(origin)));
        }
        if let Some(existing) = &node.declaration {
            return Err(EmitError::internal(format!(
                "distinct Java nominal declarations collide at Shapes.{}: {:?} and {:?}",
                path.join("."),
                existing.identity,
                declaration.identity,
            )));
        }
        node.declaration = Some(declaration);
        Ok(())
    }

    fn render(&self, out: &mut String, depth: usize) {
        let indent = "  ".repeat(depth);
        for node in self.children.values() {
            let leaf = &node.name;
            if let Some(declaration) = &node.declaration {
                for line in declaration.docs.lines() {
                    out.push_str(&format!("{indent}{line}\n"));
                }
                out.push_str(&format!("{indent}{} {{\n", declaration.header));
                for line in declaration.body.lines() {
                    out.push_str(&format!("{indent}  {line}\n"));
                }
            } else {
                push_java_deprecation(
                    out,
                    node.origin
                        .expect("a nominal holder has descendant provenance"),
                    &indent,
                );
                out.push_str(&format!(
                    "{indent}public static final class {leaf} {{\n{indent}  private {leaf}() {{}}\n"
                ));
            }
            node.render(out, depth + 1);
            out.push_str(&format!("{indent}}}\n"));
        }
    }
}

fn render_nominal_constructor_marker(
    shapes: &JavaShapes<'_>,
    tree: &mut JavaNominalTree,
    identity: (&QualifiedTypeName, NominalKind),
    parameters: &[BoundaryNominalTypeParam],
    origin: BoundaryFacadeSupportOrigin,
    doc: Option<&crate::ast::DocComment>,
    body: String,
) -> Result<(), EmitError> {
    if parameters.is_empty() {
        return Ok(());
    }
    let (name, kind) = identity;
    let marker_parameters = match kind {
        NominalKind::Newtype => shapes.live_root_type_parameters(),
        _ => &[],
    };
    let qualified = format!("{}.{}", name.module_segments().join("/"), name.name());
    let inputs = parameters
        .iter()
        .map(|parameter| parameter.kind().to_string())
        .collect::<Vec<_>>()
        .join(", then ");
    let note = format!("Identifies the Kio type constructor `{qualified}`, which takes {inputs}.");
    let mut docs = String::new();
    push_nominal_doc(&mut docs, doc, &note, origin, "");
    let path = shapes.names.path(name, kind);
    tree.insert(
        path,
        JavaNominalDeclaration {
            identity: (name.clone(), kind),
            docs,
            header: format!(
                "public interface {}{}",
                path.last().unwrap(),
                java_generic_declaration(marker_parameters)
            ),
            body,
        },
        origin,
    )
}

fn render_nominal_constructor_markers(
    tree: &mut JavaNominalTree,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
) -> Result<(), EmitError> {
    for binding in prepared.host_bindings() {
        let origin = BoundaryFacadeSupportOrigin::from(binding.origin());
        render_nominal_constructor_marker(
            shapes,
            tree,
            (
                binding.name(),
                NominalKind::Host {
                    storage: !binding.type_params().is_empty(),
                },
            ),
            binding.type_params(),
            origin,
            crate::backends::boundary_docs::host_type(shapes.package(), binding),
            String::new(),
        )?;
    }
    for entry in prepared.public_newtypes() {
        render_nominal_constructor_marker(
            shapes,
            tree,
            (entry.name(), NominalKind::Newtype),
            entry.type_params(),
            BoundaryFacadeSupportOrigin::Live,
            crate::backends::boundary_docs::newtype(shapes.package(), entry),
            if entry.type_params().is_empty() {
                String::new()
            } else {
                render_nominal_operations(prepared, shapes, entry)?
            },
        )?;
    }
    for entry in prepared.retained_public_newtypes() {
        let removed_at_version = prepared
            .retained_public_newtype_removed_at(entry.name())
            .unwrap_or_else(|| {
                unreachable!("a retained Java public newtype has removal provenance")
            });
        render_nominal_constructor_marker(
            shapes,
            tree,
            (entry.name(), NominalKind::Newtype),
            entry.type_params(),
            BoundaryFacadeSupportOrigin::Retained { removed_at_version },
            None,
            String::new(),
        )?;
    }
    Ok(())
}

fn render_parameterized_host_carriers(
    tree: &mut JavaNominalTree,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
) -> Result<(), EmitError> {
    for binding in shapes
        .host_bindings()
        .filter(|binding| binding.type_arity > 0 || binding.retained_at.is_some())
    {
        let parameters = java_host_binding_parameters(binding);
        let origin = binding
            .retained_at
            .map_or(BoundaryFacadeSupportOrigin::Live, |removed_at_version| {
                BoundaryFacadeSupportOrigin::Retained { removed_at_version }
            });
        let doc = prepared.host_binding(&binding.name).and_then(|binding| {
            crate::backends::boundary_docs::host_type(shapes.package(), binding)
        });
        let mut docs = String::new();
        push_nominal_doc(
            &mut docs,
            doc,
            "Storage operations for this exact host declaration.",
            origin,
            "",
        );
        let mut path = shapes
            .names
            .path(
                &binding.name,
                NominalKind::Host {
                    storage: binding.type_arity > 0,
                },
            )
            .to_vec();
        if parameters.is_empty() {
            tree.insert(
                &path,
                JavaNominalDeclaration {
                    identity: (
                        binding.name.clone(),
                        NominalKind::Host {
                            storage: binding.type_arity > 0,
                        },
                    ),
                    docs,
                    header: format!("public interface {}", path.last().unwrap()),
                    body: String::new(),
                },
                origin,
            )?;
            continue;
        }
        let marker = render_nominal_constructor_marker_use(
            &binding.name,
            NominalKind::Host { storage: true },
            shapes,
        );
        let apply = shapes.names.support("Apply1");
        let ty = render_java_application(&marker, &parameters, shapes);
        let generics = java_generic_declaration(&parameters);
        let key = escape_java(&java_nominal_runtime_key(&binding.name));
        let attribute = java_deprecation_annotation(origin);
        let carrier = super::naming::storage_component(&path, None);
        path.push(carrier.clone());
        tree.insert(&path, JavaNominalDeclaration {
            identity: (binding.name.clone(), NominalKind::Host { storage: binding.type_arity > 0 }),
            docs,
            header: format!("public static final class {carrier}"),
            body: format!(
                "private {carrier}() {{}}\n\
                 {attribute}public static {generics} {ty} fromNative(java.lang.Object value) {{ return new Shapes.{apply}<>(\"{key}\", value); }}\n\
                 {attribute}public static {generics} java.lang.Object toNative({ty} value) {{ return Shapes.applicationPayload(value, \"{key}\"); }}\n"
            ),
        }, origin)?;
    }
    Ok(())
}

pub(super) fn nominal_member_value_stage(values: &ValuePlan) -> (ValueUseId, ValueUseId) {
    let mut current = values.root();
    loop {
        match values.use_at(current) {
            ValueUse::Forall { result, .. } => current = *result,
            ValueUse::Function { domain, result, .. } => return (*domain, *result),
            _ => unreachable!("a public nominal member has a value stage"),
        }
    }
}

/// Public members operate on the canonical payload stored by the declaration's
/// private factory. Their value plans also specify every CPS application stage.
fn render_nominal_operations(
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    entry: &BoundaryPublicNewtypeInventoryEntry,
) -> Result<String, EmitError> {
    let (constructor, projector) = match entry.surface() {
        BoundaryNewtypeSurface::Opaque => return Ok(String::new()),
        BoundaryNewtypeSurface::Constructor { member } => (Some(member), None),
        BoundaryNewtypeSurface::Projector { member } => (None, Some(member)),
        BoundaryNewtypeSurface::Both {
            constructor,
            projector,
        } => (Some(constructor), Some(projector)),
        BoundaryNewtypeSurface::Unexposed => {
            unreachable!("public newtypes have an exposed surface")
        }
    };
    let name = entry.name();
    let leaf = shapes
        .names
        .path(name, NominalKind::Newtype)
        .last()
        .unwrap();
    let applied = !entry.type_params().is_empty();
    let key = escape_java(&java_nominal_runtime_key(name));
    let mut body = String::new();
    for (constructs, member) in [(true, constructor), (false, projector)] {
        let Some(member) = member else { continue };
        let newtype = name.name().to_owned();
        let member = member.clone();
        let owner = if constructs {
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
        } else {
            BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member }
        };
        let id = BoundaryFacadeSiteId::new(name.module_segments().to_vec(), owner)
            .expect("prepared public nominal member has an exact site");
        let site = prepared_site(prepared, &id)?;
        let binders = prepared_callable_binders(site, shapes);
        let mut parameters = if applied {
            shapes.live_root_type_parameters().to_vec()
        } else {
            Vec::new()
        };
        parameters.extend(site.plan().entry().head_stages.into_iter().filter_map(
            |stage| match stage {
                BoundaryCallableHeadStage::Type { id, .. } => Some(binders[&id].clone()),
                _ => None,
            },
        ));
        let generics = java_generic_declaration(&parameters);
        let prefix = if generics.is_empty() {
            String::new()
        } else {
            format!("{generics} ")
        };
        let values = site.plan().value_plan();
        let (domain, result) = nominal_member_value_stage(values);
        let ty = |id| render_java_value_use(values, Some(site.nominals()), id, &binders, shapes);
        let argument = ty(domain)?;
        let returned = ty(result)?;
        if constructs {
            let (param, value) = if matches!(values.use_at(domain), ValueUse::Unit) {
                (
                    String::new(),
                    format!("new Shapes.{}()", shapes.names.support("Unit")),
                )
            } else {
                (format!("{argument} value"), "value".to_owned())
            };
            if applied {
                let apply = shapes.names.support("Apply1");
                body.push_str(&format!("public static {prefix}{returned} of({param}) {{ return new Shapes.{apply}<>(\"{key}\", {value}); }}\n"));
            } else {
                body.push_str(&format!(
                    "public {prefix}{leaf}({param}) {{ this.payload = {value}; }}\n"
                ));
            }
        } else {
            let (head, payload) = if applied {
                (
                    format!("public static {prefix}{returned} value({argument} value)"),
                    format!("Shapes.applicationPayload(value, \"{key}\")"),
                )
            } else {
                (
                    format!("public {returned} value()"),
                    "this.payload".to_owned(),
                )
            };
            let value = if entry.existential_params().is_empty() {
                payload
            } else {
                render_existential_opening(site, shapes, result, &payload)?
            };
            body.push_str(&format!("@java.lang.SuppressWarnings(\"unchecked\")\n{head} {{ return ({returned}) {value}; }}\n"));
        }
    }
    Ok(body)
}

fn render_existential_opening(
    site: PreparedBoundaryCallableSite<'_>,
    shapes: &JavaShapes<'_>,
    result: ValueUseId,
    payload: &str,
) -> Result<String, EmitError> {
    let values = site.plan().value_plan();
    let factory = |id| -> Result<String, EmitError> {
        let shape = java_value_stage_shape(values, id, Some(site.nominals()), shapes)?;
        let identity = shape
            .plan
            .identity(shape.plan.root(), shape.plan.ambient_binders());
        Ok(format!("Shapes.{}.INSTANCE", stage_factory_name(&identity)))
    };
    let mut cursor = result;
    let mut stages = Vec::new();
    while let ValueUse::Forall { result, .. } = values.use_at(cursor) {
        stages.push(factory(cursor)?);
        cursor = *result;
    }
    let ValueUse::Function { domain, .. } = values.use_at(cursor) else {
        unreachable!("an existential projector returns a continuation stage")
    };
    cursor = *domain;
    let mut continuation = "continuation".to_owned();
    while let ValueUse::Forall { result, .. } = values.use_at(cursor) {
        continuation = format!("{}.advance({continuation})", factory(cursor)?);
        cursor = *result;
    }
    let function = format!(
        "Shapes.{}<java.lang.Object, java.lang.Object>",
        shapes.names.support("Fn1")
    );
    let mut opening =
        format!("({function}) continuation -> (({function}) {continuation}).apply({payload})");
    for stage in stages.into_iter().rev() {
        opening = format!("{stage}.create(() -> {opening})");
    }
    Ok(opening)
}

fn render_prepared_newtype_carriers(
    out: &mut String,
    tree: &mut JavaNominalTree,
    prepared: &PreparedBoundaryCallableSites,
    shapes: &JavaShapes<'_>,
    runtime: &str,
) -> Result<(), EmitError> {
    let apply = shapes.names.support("Apply1");
    let mut registrations = Vec::new();
    for (entry, origin) in prepared
        .public_newtypes()
        .map(|entry| (entry, BoundaryFacadeSupportOrigin::Live))
        .chain(prepared.retained_public_newtypes().map(|entry| {
            let removed_at_version = prepared
                .retained_public_newtype_removed_at(entry.name())
                .expect("retained newtype has removal provenance");
            (
                entry,
                BoundaryFacadeSupportOrigin::Retained { removed_at_version },
            )
        }))
    {
        let name = entry.name();
        let key = escape_java(&java_nominal_runtime_key(name));
        if !entry.type_params().is_empty() {
            registrations.push(format!(
                "    factories.put(\"{key}\", new {runtime}.NominalFactory() {{\n\
                 \x20     public java.lang.Object create(java.lang.Object payload) {{ return new {apply}<>(\"{key}\", payload); }}\n\
                 \x20     public java.lang.Object project(java.lang.Object value) {{ return applicationPayload(({apply}<?, ?>) value, \"{key}\"); }}\n    }});\n"
            ));
            continue;
        }
        let path = shapes.names.path(name, NominalKind::Newtype);
        let carrier = path.join(".");
        let leaf = path.last().unwrap();
        let parameters = shapes.live_root_type_parameters();
        let declaration = java_generic_declaration(parameters);
        let inference = if parameters.is_empty() { "" } else { "<>" };
        let transparent = matches!(entry.surface(), BoundaryNewtypeSurface::Both { .. })
            && entry.existential_params().is_empty();
        let doc = matches!(origin, BoundaryFacadeSupportOrigin::Live)
            .then(|| crate::backends::boundary_docs::newtype(shapes.package(), entry))
            .flatten();
        let mut docs = String::new();
        push_doc(&mut docs, doc, None, "");
        push_java_deprecation(&mut docs, origin, "");
        let mut body = format!(
            "private final java.lang.Object payload;\n\
             private {leaf}(java.lang.Object payload, boolean internal) {{ this.payload = payload; }}\n"
        );
        if matches!(origin, BoundaryFacadeSupportOrigin::Live) {
            body.push_str(&render_nominal_operations(prepared, shapes, entry)?);
        } else if transparent {
            let (payload, site, _) = prepared_newtype_payload_owner(prepared, shapes, name)?
                .ok_or_else(|| {
                    EmitError::internal("transparent Java newtype has a prepared payload")
                })?;
            let payload_ty = render_prepared_use(
                site,
                payload.facade(),
                site.nominals(),
                payload.payload_root(),
                &BTreeMap::new(),
                shapes,
            )?;
            let (param, value) = if matches!(
                payload.facade().use_at(payload.payload_root()),
                FacadeUse::Unit { .. }
            ) {
                (
                    String::new(),
                    format!("new Shapes.{}()", shapes.names.support("Unit")),
                )
            } else {
                (format!("{payload_ty} value"), "value".to_owned())
            };
            let attribute = java_deprecation_annotation(origin);
            body.push_str(&format!(
                "{attribute}public {leaf}({param}) {{ this.payload = {value}; }}\n\
                 @java.lang.SuppressWarnings(\"unchecked\")\n{attribute}public {payload_ty} value() {{ return ({payload_ty}) payload; }}\n"
            ));
        }
        tree.insert(
            path,
            JavaNominalDeclaration {
                identity: (name.clone(), NominalKind::Newtype),
                docs,
                header: format!("public static final class {leaf}{declaration}"),
                body,
            },
            origin,
        )?;
        let erased = java_applied_type(&carrier, &vec!["?".to_owned(); parameters.len()]);
        registrations.push(format!(
            "    factories.put(\"{key}\", new {runtime}.NominalFactory() {{\n\
             \x20     public java.lang.Object create(java.lang.Object payload) {{ return new {carrier}{inference}(payload, true); }}\n\
             \x20     public java.lang.Object project(java.lang.Object value) {{ return (({erased}) value).payload; }}\n    }});\n"
        ));
    }
    out.push_str(&format!("  static java.util.Map<java.lang.String, {runtime}.NominalFactory> nominalFactories() {{\n    var factories = new java.util.HashMap<java.lang.String, {runtime}.NominalFactory>();\n"));
    for index in 0..registrations.len().div_ceil(128) {
        out.push_str(&format!("    registerNominals{index}(factories);\n"));
    }
    out.push_str("    return java.util.Map.copyOf(factories);\n  }\n");
    for (index, chunk) in registrations.chunks(128).enumerate() {
        out.push_str(&format!("  private static void registerNominals{index}(java.util.Map<java.lang.String, {runtime}.NominalFactory> factories) {{\n"));
        for registration in chunk {
            out.push_str(registration);
        }
        out.push_str("  }\n");
    }
    Ok(())
}

fn push_callable_doc(
    out: &mut String,
    shapes: &JavaShapes<'_>,
    site: PreparedBoundaryCallableSite<'_>,
    parameters: &JavaParameters<'_>,
    indent: &str,
) {
    if site.retained().is_some() {
        return;
    }
    let mut notes = Vec::new();
    for (source, java) in site
        .presentation()
        .parameter_labels()
        .zip(&parameters.source_names)
    {
        if let Some(source) = source
            && host_name_core(source) != *java
        {
            notes.push(format!(
                "The Kio parameter <code>{source}</code> is <code>{java}</code> in Java."
            ));
        }
    }
    if let Some(width) = site
        .plan()
        .returned_product_width()
        .filter(|&width| width >= 3)
    {
        let product = shapes.names.support("Product");
        if matches!(
            site.site().owner(),
            BoundaryFacadeSiteOwner::HostFunction { .. }
        ) {
            notes.push(format!(
                "Build the result with <code>Shapes.{product}.of(...)</code>."
            ));
            if width > JAVA_INSTANCE_REFERENCE_SLOT_LIMIT + 1 {
                notes.push(
                    "Pass the first 254 values individually and the rest as one product."
                        .to_owned(),
                );
            }
        } else {
            notes.push(format!(
                "Read the {width} fields with <code>Shapes.{product}.asTuple{width}(result)</code>."
            ));
        }
    }
    let note = (!notes.is_empty()).then(|| format!("<p>{}</p>", notes.join(" ")));
    push_doc(
        out,
        crate::backends::boundary_docs::callable(shapes.package(), site),
        note.as_deref(),
        indent,
    );
}

fn push_nominal_doc(
    out: &mut String,
    doc: Option<&crate::ast::DocComment>,
    note: &str,
    origin: BoundaryFacadeSupportOrigin,
    indent: &str,
) {
    if let Some(removed_at) = origin.removed_at_version() {
        let deprecation = java_deprecation_note(removed_at);
        // Javadoc attaches only the nearest comment to the declaration.
        out.push_str(&format!(
            "{indent}/** {note}\n{indent} * @deprecated {deprecation}\n{indent} */\n{indent}@java.lang.Deprecated\n"
        ));
    } else {
        push_doc(out, doc, Some(note), indent);
    }
}

fn push_doc(
    out: &mut String,
    doc: Option<&crate::ast::DocComment>,
    note: Option<&str>,
    indent: &str,
) {
    let Some(doc) = doc else {
        if let Some(note) = note {
            out.push_str(&format!("{indent}/** {note} */\n"));
        }
        return;
    };
    let mut body = crate::backends::doc::render(doc, crate::backends::doc::Dialect::JavadocHtml);
    if let Some(note) = note {
        body.push_str("\n\n");
        body.push_str(note);
    }
    for line in crate::backends::doc::javadoc(&body).lines() {
        out.push_str(indent);
        out.push_str(line);
        out.push('\n');
    }
}

fn render_runtime(namespace: &str, names: &super::naming::JavaNominalNames) -> String {
    let mut out = String::new();
    out.push_str("// Generated by Kio — do not edit by hand.\n");
    out.push_str(&format!("package {namespace};\n\n"));
    for name in [
        "Boolean",
        "Character",
        "Double",
        "FunctionalInterface",
        "IllegalArgumentException",
        "IllegalStateException",
        "Integer",
        "Long",
        "Number",
        "Object",
        "Override",
        "String",
        "StringBuilder",
        "SuppressWarnings",
    ] {
        writeln!(out, "import java.lang.{name};").unwrap();
    }
    out.push_str("import java.math.BigInteger;\n");
    out.push_str("import java.util.ArrayList;\n");
    out.push_str("import java.util.Arrays;\n");
    out.push_str("import java.util.Collections;\n");
    out.push_str("import java.util.HashMap;\n");
    out.push_str("import java.util.LinkedHashMap;\n");
    out.push_str("import java.util.LinkedHashSet;\n");
    out.push_str("import java.util.List;\n");
    out.push_str("import java.util.Map;\n");
    out.push_str("import java.util.Set;\n\n");
    out.push_str(
        "/** The serialized-IR interpreter body — internal to the package's\n * emit, not part of the host contract. */\n",
    );
    if names.runtime_shadowed() {
        out.push_str("abstract class KioRuntime {\n  KioRuntime() {}\n\n");
    } else {
        out.push_str("final class KioRuntime {\n  private KioRuntime() {}\n\n");
    }
    out.push_str(
        "  static KioObject createPackage(String irJson, Object host) {\n    return new CompiledPackage(Json.parseObject(irJson)).create(host);\n  }\n\n",
    );
    out.push_str(&render_java_support_template(RUNTIME, names));
    out.push_str("\n}\n");
    out
}

fn escape_java(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(all(test, feature = "surface"))]
mod tests {
    use super::*;
    use crate::ast::Type;
    use crate::pass::parser::{parse, parse_package_file, parse_signature_file};
    use crate::pass::resolve::PackageFileEntry;
    use crate::pass::structural_recovery;
    use std::path::{Path, PathBuf};

    fn java_forall_exact_identity(
        site: PreparedBoundaryCallableSite<'_>,
        plan: &BoundaryFacadePlan,
        root: FacadeUseId,
        shapes: &JavaShapes<'_>,
    ) -> Result<String, EmitError> {
        let values = java_value_plan(site, plan, shapes)?;
        let shape =
            java_value_stage_shape(values, values.source(root), Some(site.nominals()), shapes)?;
        Ok(shape
            .plan
            .identity(shape.plan.root(), shape.plan.ambient_binders()))
    }

    fn java_forall_interface_name(
        site: PreparedBoundaryCallableSite<'_>,
        plan: &BoundaryFacadePlan,
        root: FacadeUseId,
        shapes: &JavaShapes<'_>,
    ) -> Result<String, EmitError> {
        let values = java_value_plan(site, plan, shapes)?;
        let shape =
            java_value_stage_shape(values, values.source(root), Some(site.nominals()), shapes)?;
        let identity = shape
            .plan
            .identity(shape.plan.root(), shape.plan.ambient_binders());
        Ok(java_value_forall_name(&identity, shapes))
    }

    #[test]
    fn facade_and_host_names_preserve_semantic_components() {
        assert_eq!(
            java_field_claim(&[], &FacadeSelector::Module("child".to_owned())).preferred,
            "child"
        );
    }

    #[test]
    fn java_owner_small_native_budgets_are_bounded() {
        assert_eq!(java_owner_fallback("Long", 0, 0), None);
        assert_eq!(java_owner_fallback("Long", 0, 1).as_deref(), Some("A"));
        assert_eq!(java_owner_fallback("Long", 26, 1).as_deref(), Some("$"));
        assert_eq!(java_owner_fallback("Long", 27, 1), None);
        assert_eq!(java_owner_fallback("Long", 0, 2).as_deref(), Some("Aa"));
        assert_eq!(java_owner_fallback("X", 0, 2).as_deref(), Some("X_"));
        assert_eq!(java_owner_fallback("X", 1, 2).as_deref(), Some("Aa"));
        assert_eq!(java_owner_fallback("Long", 28 * 38, 2), None);
        assert_eq!(java_owner_fallback("Long", 0, 3).as_deref(), Some("L_1"));
    }

    #[test]
    fn nested_sum_input_preserves_canonical_value_and_exact_indices() {
        let package = build_package(
            &[
                "mod api; host type Str role(str); pub type { Red: . { pub mk; pub get; }; }; pub type { Black: . { pub mk; pub get; }; }; pub type { Nested: . | ((Red | Black) & Str) { pub mk; pub get; }; };",
            ],
            "bridge { api; }",
        );
        let prepared = PreparedBoundaryCallableSites::collect(&package, None)
            .expect("prepare nested public-sum facade");
        let site = prepared
            .sites()
            .find(|site| {
                matches!(
                    site.site().owner(),
                    BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member }
                        if newtype == "Nested" && member == "mk"
                )
            })
            .expect("nested public-sum constructor site");
        let entry = site.plan().entry();
        let [BoundaryCallableHeadStage::Value { slots }] = entry.head_stages.as_slice() else {
            panic!("nested public-sum constructor has one value stage")
        };
        let [outer] = *slots else {
            panic!("nested public-sum constructor has one payload slot")
        };
        let outer = *outer;
        let FacadeUse::Sum {
            args: outer_args, ..
        } = site.plan().facade().use_at(outer)
        else {
            panic!("constructor payload is the outer sum")
        };
        let FacadeUse::Product {
            args: product_args, ..
        } = site.plan().facade().use_at(outer_args[1])
        else {
            panic!("outer sum's right arm is the carrier product")
        };
        let inner = product_args[0];
        assert!(matches!(
            site.plan().facade().use_at(inner),
            FacadeUse::Sum { .. }
        ));

        let shapes = JavaShapes::new(&package, &prepared);
        let rendered = convert_prepared_use(
            site,
            outer,
            &BTreeMap::new(),
            "value",
            JavaFfiDirection::In,
            &shapes,
        )
        .expect("render nested public-sum input conversion");
        assert_eq!(
            rendered, "value",
            "canonical input must not traverse either sum"
        );
        let native = render_prepared_use(
            site,
            site.plan().facade(),
            site.nominals(),
            outer,
            &BTreeMap::new(),
            &shapes,
        )
        .expect("canonical nested sum index");
        assert_eq!(native.matches("Shapes.Sum<").count(), 2, "{native}");
        assert_eq!(native.matches("Shapes.Product<").count(), 1, "{native}");
        assert!(
            native.contains("Api.Red") && native.contains("Api.Black"),
            "{native}"
        );
    }

    fn check_sources(
        srcs: &[&str],
        package_file_src: &str,
    ) -> crate::prime::typer::ValidatedPrimePackage {
        use crate::pass::full::FullPipeline;
        use crate::pass::typecheck_full::check_package;
        use crate::pipeline::Pipeline;

        let parsed = srcs
            .iter()
            .map(|src| {
                let parsed = parse(src).expect("parse");
                let module = parsed
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.name.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                (PathBuf::from(format!("{module}.kio")), parsed)
            })
            .collect();
        let parsed_package_file =
            parse_package_file(&format!("pkg pkg;\n{package_file_src}"), None)
                .expect("parse package file");
        let (lowered_modules, lowered_package_file) =
            FullPipeline::lower_package(parsed, Some(parsed_package_file)).expect("lower_package");
        let package_file_entry = lowered_package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package =
            Package::build(Path::new(""), lowered_modules, package_file_entry).expect("build");
        package.resolve_imports().expect("resolve_imports");
        package.check_in_body_resolution().expect("body resolution");
        check_package(&package).expect("typecheck")
    }

    fn build_package(srcs: &[&str], package_file_src: &str) -> Package<Routed> {
        let prime = check_sources(srcs, package_file_src);
        let enriched = structural_recovery::recover_package(&prime);
        crate::pass::route::route_package(&enriched)
    }

    fn exact_newtype_carrier(module: &str, name: &str) -> String {
        java_newtype_carrier(
            &QualifiedTypeName::new(
                module.split('/').map(str::to_owned).collect(),
                name.to_owned(),
            )
            .expect("test newtype has a qualified identity"),
        )
    }

    #[test]
    fn support_package_reservation_applies_to_module_fields_not_methods() {
        let module = FacadeSelector::Module("java".to_owned());
        assert!(
            java_field_claim(&[], &module)
                .forbidden_keys
                .contains("java")
        );
        assert_eq!(module.facade_name(true), "java");
        assert!(
            java_field_claim(&[FacadeSelector::Module("parent".to_owned())], &module)
                .forbidden_keys
                .is_empty()
        );
        assert!(
            export_method_claim("java", "java", &[])
                .forbidden_keys
                .is_empty()
        );
        let package = build_package(&["mod java; pub fn java() -> . { () }"], "bridge { java; }");
        let emitted = lower_package(&package, "pkg", None).expect("module and method java");
        assert!(emitted.handle_java.contains("Java java_;"));
        assert!(emitted.handle_java.contains("__exports.get(\"java\")"));
        assert!(emitted.handle_java.contains("public void java()"));
        assert!(emitted.handle_java.contains("__fn_java.call("));
    }

    #[test]
    fn oversized_namespace_reports_the_native_component_limit() {
        let package = build_package(&["mod api; pub fn run() { () }"], "bridge { api; }");
        let mut namespace = "a".repeat(255);
        lower_package(&package, &namespace, None)
            .expect("a 255-byte namespace directory component must fit");
        namespace.push('a');
        let error = match lower_package(&package, &namespace, None) {
            Ok(_) => panic!("an oversized configured namespace must be rejected"),
            Err(error) => error,
        };
        assert!(error.message.contains("namespace"), "{}", error.message);
        assert!(error.message.contains("filename"), "{}", error.message);
        assert!(error.message.contains("limit"), "{}", error.message);
    }

    #[test]
    fn nominal_tree_rejects_identity_collisions_and_omits_fallback_ancestors() {
        let owner = QualifiedTypeName::new(vec!["a".to_owned(); 256], "Token".to_owned())
            .expect("nominal identity");
        let path = nominal_path(&owner, NominalKind::Newtype);
        assert_eq!(path.len(), 1);
        let declaration = |name: QualifiedTypeName| JavaNominalDeclaration {
            identity: (name, NominalKind::Newtype),
            docs: String::new(),
            header: format!("public interface {}", path[0]),
            body: String::new(),
        };
        let mut tree = JavaNominalTree::default();
        tree.insert(&path, declaration(owner), BoundaryFacadeSupportOrigin::Live)
            .expect("first identity");
        let other = QualifiedTypeName::new(vec!["different".to_owned()], "Token".to_owned())
            .expect("other nominal identity");
        assert!(
            tree.insert(&path, declaration(other), BoundaryFacadeSupportOrigin::Live)
                .is_err()
        );
        let folded = path
            .iter()
            .map(|part| part.to_ascii_lowercase())
            .collect::<Vec<_>>();
        let other = QualifiedTypeName::new(vec!["another".to_owned()], "Token".to_owned()).unwrap();
        assert!(
            tree.insert(
                &folded,
                declaration(other),
                BoundaryFacadeSupportOrigin::Live
            )
            .is_err()
        );
        let mut rendered = String::new();
        tree.render(&mut rendered, 1);
        assert_eq!(rendered.matches("public interface ").count(), 1);
        assert!(!rendered.contains("class a") && !rendered.contains("KioModule_"));
    }

    #[test]
    fn nominal_holder_provenance_joins_descendants_with_live_dominance() {
        let add = |tree: &mut JavaNominalTree, module: &[&str], leaf: &str, origin| {
            let name = QualifiedTypeName::new(
                module.iter().map(|part| (*part).to_owned()).collect(),
                leaf.to_owned(),
            )
            .unwrap();
            let path = nominal_path(&name, NominalKind::Host { storage: true });
            tree.insert(
                &path,
                JavaNominalDeclaration {
                    identity: (name, NominalKind::Host { storage: true }),
                    docs: String::new(),
                    header: format!("public interface {leaf}"),
                    body: String::new(),
                },
                origin,
            )
            .unwrap();
        };
        for live_first in [false, true] {
            let mut tree = JavaNominalTree::default();
            if live_first {
                add(
                    &mut tree,
                    &["shared"],
                    "Current",
                    BoundaryFacadeSupportOrigin::Live,
                );
            }
            add(
                &mut tree,
                &["shared", "removed"],
                "Gone",
                BoundaryFacadeSupportOrigin::Retained {
                    removed_at_version: 2,
                },
            );
            if !live_first {
                let mut retained = String::new();
                tree.render(&mut retained, 1);
                assert!(
                    retained.contains("@java.lang.Deprecated\n  public static final class Shared")
                );
                add(
                    &mut tree,
                    &["shared"],
                    "Current",
                    BoundaryFacadeSupportOrigin::Live,
                );
            }
            let mut joined = String::new();
            tree.render(&mut joined, 1);
            assert!(joined.starts_with("  public static final class Shared"));
            assert!(
                joined.contains("@java.lang.Deprecated\n    public static final class Removed")
            );
        }
    }

    #[test]
    fn native_docs_follow_selected_public_declarations() {
        let package = build_package(
            &["mod api;
/// HOST-GENERIC-DOC
host type Box[A];
/// HOST-FN-DOC
host fn effect() -> .;
/// OPAQUE-DOC
pub type { Token: . { pub mk; get; }; };
/// EXPORT-DOC
pub fn call() -> . { effect() }
/// PRIVATE-DOC
fn hidden() -> . { () }"],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit documented Java");
        assert!(emitted.host_java.contains("HOST-FN-DOC"));
        assert!(emitted.handle_java.contains("EXPORT-DOC"));
        assert!(emitted.shapes_java.contains("HOST-GENERIC-DOC"));
        assert!(emitted.shapes_java.contains("OPAQUE-DOC"));
        for source in [
            &emitted.host_java,
            &emitted.handle_java,
            &emitted.shapes_java,
        ] {
            assert!(!source.contains("PRIVATE-DOC"));
        }
    }

    fn compound_input_conversion(return_type: &str, expression: &str) -> String {
        prepared_return_conversion(return_type, expression, JavaFfiDirection::In)
    }

    fn prepared_return_conversion(
        return_type: &str,
        expression: &str,
        direction: JavaFfiDirection,
    ) -> String {
        let source = format!(
            "mod api; host type Text role(str); pub type {{ Inner: Text & Text {{ pub mk; pub get; }}; }}; host fn receive() -> {return_type};"
        );
        let package = build_package(&[&source], "bridge { api; }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None)
            .expect("prepare host-return facade");
        let site = prepared
            .sites()
            .find(|site| {
                matches!(site.site().owner(),
                    BoundaryFacadeSiteOwner::HostFunction { name } if name == "receive")
            })
            .expect("host-return site");
        let shapes = JavaShapes::new(&package, &prepared);
        convert_prepared_use(
            site,
            site.plan().entry().returned,
            &BTreeMap::new(),
            expression,
            direction,
            &shapes,
        )
        .expect("convert host-return facade")
    }

    #[test]
    fn compound_input_binds_direct_host_product_producer_once() {
        let source = "__host.receive()";
        let rendered = compound_input_conversion("Text & Text", source);
        assert_eq!(rendered.matches(source).count(), 1, "{rendered}");
    }

    #[test]
    fn compound_callback_input_does_not_invoke_or_wrap_the_producer() {
        let rendered = compound_input_conversion(". -> (Text & Text)", "callback");
        assert_eq!(rendered, "callback");
        let output =
            prepared_return_conversion(". -> (Text & Text)", "produce()", JavaFfiDirection::Out);
        assert!(
            output.contains("Shapes.Fn1<Shapes.Unit, Shapes.Product<"),
            "{output}"
        );
        assert_eq!(output.matches("produce()").count(), 1);
        assert!(!output.contains(".apply("), "{output}");
    }
    #[test]
    fn compound_input_nested_product_preserves_one_source() {
        let source = "__host.receive()";
        let rendered = compound_input_conversion("Text & Inner", source);
        assert_eq!(rendered.matches(source).count(), 1, "{rendered}");
    }

    #[test]
    fn compound_input_atomic_preserves_existing_adapter() {
        let source = "__host.receive()";
        let rendered = compound_input_conversion("Text", source);
        assert_eq!(rendered.matches(source).count(), 1, "{rendered}");
        assert!(!rendered.contains("__convert("), "{rendered}");
    }

    #[test]
    fn function_transport_evaluates_the_producer_once_without_invoking_it() {
        for direction in [JavaFfiDirection::In, JavaFfiDirection::Out] {
            for ty in [". -> Text", "Text -> .", "Text -> Text"] {
                let rendered = prepared_return_conversion(ty, "produce()", direction);
                assert_eq!(rendered.matches("produce()").count(), 1, "{rendered}");
                assert!(
                    !rendered.contains(" -> ")
                        && !rendered.contains(".apply(")
                        && !rendered.contains(".call("),
                    "{rendered}"
                );
                match direction {
                    JavaFfiDirection::In => assert_eq!(rendered, "produce()"),
                    JavaFfiDirection::Out => {
                        assert!(
                            rendered.starts_with("KioRuntime.<Shapes.Fn1<"),
                            "{rendered}"
                        )
                    }
                }
            }
        }
    }
    #[test]
    fn returned_functions_keep_both_value_stages_without_eager_adaptation() {
        let input =
            prepared_return_conversion("Text -> Text -> Text", "produce()", JavaFfiDirection::In);
        assert_eq!(input, "produce()");
        let output =
            prepared_return_conversion("Text -> Text -> Text", "produce()", JavaFfiDirection::Out);
        assert_eq!(output.matches("Shapes.Fn1<").count(), 2, "{output}");
        assert_eq!(output.matches("produce()").count(), 1, "{output}");
        assert!(
            !output.contains(" -> ") && !output.contains(".apply("),
            "{output}"
        );
    }
    fn polymorphic_payload_source(payload: &str) -> JavaPackage {
        let source =
            format!("mod api; pub type {{ Dictionary[*F]: {payload} {{ pub mk; pub get; }}; }};");
        let package = build_package(&[&source], "bridge { api; }");
        lower_package(&package, "pkg", None).expect("canonical polymorphic payload")
    }

    #[test]
    fn forall_factories_defer_body_execution_until_each_advance() {
        let emitted = polymorphic_payload_source("[A][B] ((A -> B) & F[A]) -> F[B]");
        let factories: Vec<_> = emitted
            .shapes_java
            .split("private static final class Factory_")
            .skip(1)
            .collect();
        assert!(
            !factories.is_empty(),
            "actual serialized body stages require factories"
        );
        for factory in factories {
            let create = factory
                .split_once("public java.lang.Object create(")
                .expect("factory creates a stage")
                .1;
            let (construction, advance) =
                create.split_once(" advance()").expect("one generic stage");
            assert!(!construction.contains("body.get()"), "{construction}");
            let advance = advance.split_once("\n    }").expect("create method end").0;
            assert_eq!(advance.matches("body.get()").count(), 1, "{advance}");
            assert!(!advance.contains(".advance()"), "{advance}");
        }
        assert!(emitted.shapes_java.contains("KioRuntime.stageKey("));
    }

    #[test]
    fn forall_payload_stages_are_one_binder_methods_with_exact_residuals() {
        let emitted = polymorphic_payload_source("[A][B] ((A -> B) & F[A]) -> F[B]");
        let public_stages: Vec<_> = emitted
            .shapes_java
            .lines()
            .filter(|line| {
                line.trim_start().starts_with("public <KioType>") && line.ends_with("advance();")
            })
            .collect();
        assert!(
            public_stages
                .iter()
                .any(|line| line.contains("Shapes.Callbacks.")),
            "{public_stages:?}"
        );
        assert!(
            public_stages
                .iter()
                .any(|line| line.contains("Shapes.Fn1<")),
            "{public_stages:?}"
        );
        assert!(
            public_stages.iter().all(|line| !line.contains("Object")),
            "{public_stages:?}"
        );
        assert!(!emitted.shapes_java.contains("KioPolyType_"));
    }

    #[test]
    fn forall_after_a_value_stage_stays_inside_its_function_result() {
        let emitted = polymorphic_payload_source("[A] (A -> A) -> [B] B -> B");
        assert!(
            emitted.shapes_java.lines().any(|line| line
                .contains("Shapes.Fn1<Shapes.Fn1<KioType, KioType>, KioCaptured_0>")
                && line.ends_with("advance();")),
            "{}",
            emitted.shapes_java
        );
        assert!(
            emitted
                .shapes_java
                .contains("Shapes.Fn1<KioType, KioType> advance();")
        );
        let dictionary = emitted
            .shapes_java
            .split_once("public interface Dictionary {")
            .expect("the declared higher-kinded type owns its public operations")
            .1;
        let constructor = dictionary
            .lines()
            .find(|line| line.contains(" of("))
            .expect("public Dictionary constructor");
        let (payload, _) = constructor
            .split_once(" of(")
            .unwrap()
            .1
            .split_once(" value)")
            .expect("typed constructor parameter");
        assert!(
            payload
                == "Shapes.Callbacks.DictionaryPayload<Shapes.Callbacks.DictionaryPayloadResult>",
            "{constructor}"
        );
        assert!(
            dictionary
                .lines()
                .any(|line| line.contains(&format!(" {payload} value("))),
            "the projector must return the same nested polymorphic value"
        );
    }

    #[test]
    fn boundary_forall_transport_does_not_advance_runtime_type_stages() {
        for direction in [JavaFfiDirection::In, JavaFfiDirection::Out] {
            let rendered =
                prepared_return_conversion("[A][B] (A & B) -> A", "produce()", direction);
            assert_eq!(rendered.matches("produce()").count(), 1, "{rendered}");
            assert!(
                !rendered.contains(".advance(") && !rendered.contains(" -> "),
                "{rendered}"
            );
        }
    }

    fn direct_payload_member_conversions(existentials: &str, payload: &str) -> Vec<String> {
        let source = format!(
            "mod api; pub type {{ Dictionary[*F] {existentials}: {payload} {{ pub mk; pub get; }}; }};"
        );
        let package = build_package(&[&source], "bridge { api; }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None)
            .expect("prepare newtype member facades");
        let shapes = JavaShapes::new(&package, &prepared);
        let mut conversions = Vec::new();
        for site in prepared.sites() {
            let entry = site.plan().entry();
            let (payload, direction) = match site.site().owner() {
                BoundaryFacadeSiteOwner::NewtypeConstructor { .. } => (
                    entry
                        .head_stages
                        .iter()
                        .find_map(|stage| match stage {
                            BoundaryCallableHeadStage::Value { slots } => slots.first().copied(),
                            _ => None,
                        })
                        .expect("constructor payload"),
                    JavaFfiDirection::In,
                ),
                BoundaryFacadeSiteOwner::NewtypeProjector { .. } => {
                    (entry.returned, JavaFfiDirection::Out)
                }
                _ => continue,
            };
            let rendered = convert_prepared_use(
                site,
                payload,
                &prepared_callable_binders(site, &shapes),
                "value",
                direction,
                &shapes,
            )
            .expect("convert member payload");
            conversions.push(rendered);
        }
        assert_eq!(conversions.len(), 2, "both members are exercised");
        conversions
    }

    #[test]
    fn direct_polymorphic_newtype_members_preserve_canonical_payloads() {
        for rendered in direct_payload_member_conversions("", "[A][B] ((A -> B) & F[A]) -> F[B]") {
            assert!(!rendered.contains("KioRuntime.map("), "{rendered}");
            assert!(!rendered.contains("java.util.Map"), "{rendered}");
        }
    }

    #[test]
    fn existential_polymorphic_payload_preserves_canonical_continuation() {
        for rendered in
            direct_payload_member_conversions("<U>", "[A][B] ((U -> A) & (A -> B)) -> B")
        {
            assert!(!rendered.contains("KioRuntime.map("), "{rendered}");
            assert!(!rendered.contains("java.util.Map"), "{rendered}");
        }
    }

    #[test]
    fn polymorphic_payload_keeps_a_single_canonical_callback_domain() {
        let emitted = polymorphic_payload_source("[A][B] (((A & B) -> A) & F[A]) -> F[A]");
        assert!(
            emitted.shapes_java.contains("Shapes.Fn1<Shapes.Product<"),
            "{}",
            emitted.shapes_java
        );
        for rendered in
            direct_payload_member_conversions("", "[A][B] (((A & B) -> A) & F[A]) -> F[A]")
        {
            assert_eq!(rendered.matches("value").count(), 1, "{rendered}");
            assert!(
                !rendered.contains(" -> ") && !rendered.contains("KioRuntime.map("),
                "{rendered}"
            );
        }
    }
    #[test]
    fn ordinary_forall_and_monomorphic_members_share_canonical_callable_indices() {
        assert_eq!(
            compound_input_conversion("[A][B] (A & B) -> A", "value"),
            "value"
        );
        let converted = direct_payload_member_conversions("", "(F[.] & F[.]) -> F[.]");
        assert!(converted.iter().any(|value| value == "value"));
        assert!(
            converted
                .iter()
                .any(|value| value.starts_with("KioRuntime.<Shapes.Fn1<Shapes.Product<")),
            "{converted:?}"
        );
        for rendered in converted {
            assert!(
                !rendered.contains("java.util.Map") && !rendered.contains(" -> "),
                "{rendered}"
            );
        }
    }
    fn payload_owner_index_measurement(
        width: usize,
    ) -> super::super::skin::JavaPayloadOwnerIndexMeasurement {
        let declarations = (0..width)
            .map(|index| format!("pub type {{ N{index:02}: [A] A -> A {{ pub mk; pub get; }}; }};"))
            .collect::<Vec<_>>()
            .join("\n");
        let parameters = (0..width)
            .map(|index| format!("n{index:02}: N{index:02}"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!("mod api;\n{declarations}\nhost fn inspect({parameters}) -> .;");
        let package = build_package(&[source.as_str()], "bridge { api; }");
        let prepared = PreparedBoundaryCallableSites::collect(&package, None)
            .expect("prepare Java payload-owner width fixture");
        let shapes = JavaShapes::new(&package, &prepared);
        shapes.measure_newtype_payload_plan_owner_index(&prepared)
    }

    #[test]
    fn payload_owner_reverse_index_bounds_structural_operations() {
        let narrow = payload_owner_index_measurement(8);
        let wide = payload_owner_index_measurement(32);

        for (width, measurement) in [(8, narrow), (32, wide)] {
            assert_eq!(measurement.owner_count, width);
            assert_eq!(measurement.index_construction_visits, width);
            assert_eq!(measurement.indexed_lookups, width);
            assert_eq!(measurement.identity_parity_checks, width);
            assert!(measurement.indexed_lookups > 0, "the reverse index fired");
            assert_eq!(measurement.legacy_candidate_visits, width * (width + 1) / 2);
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
            "the exact legacy scan grows superlinearly"
        );
    }

    fn lower_with_sig(package: &Package<Routed>, source: &str) -> JavaPackage {
        let signature = parse_signature_file(source, Some("pkg")).expect("parse Java test sig");
        crate::sig::replay(&signature).expect("validate complete Java test sig");
        let version = signature.version.saturating_sub(1);
        let replayed =
            crate::sig::replay_through(&signature, version).expect("replay sealed Java test sig");
        lower_package(package, "pkg", Some(&(version, replayed))).expect("emit Java with sig")
    }

    #[test]
    fn recursive_nominal_transport_uses_the_exact_factory_without_a_type_walk() {
        let package = build_package(
            &["mod api; pub rec type { Chain: . | Chain { pub mk; pub get; }; };"],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("recursive nominal");
        assert!(
            emitted
                .shapes_java
                .contains("public Shapes.Sum<Shapes.Unit, Shapes.Api.Chain> value()"),
            "{}",
            emitted.shapes_java
        );
        assert!(
            emitted
                .shapes_java
                .contains("return new Api.Chain(payload, true);")
        );
        assert!(
            emitted
                .shapes_java
                .contains("return ((Api.Chain) value).payload;")
        );
        assert!(!RUNTIME.contains("newtypeIsRecursive") && !RUNTIME.contains("substType"));
        assert!(!RUNTIME.contains("new LinkedHashSet<>(visited)"));
    }
    #[test]
    fn internal_applied_nominal_storage_does_not_add_public_capabilities() {
        let package = build_package(
            &[
                "mod api; pub fn unit() -> . { () }",
                "mod internal; type { Hidden[A]: . { mk; get; }; };",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("internal applied nominal");
        assert!(emitted.shapes_java.contains(
            "\n  static java.lang.Object createAppliedNominal(java.lang.String identity, java.lang.Object payload) {\n    return new Apply1<>(identity, payload);"
        ));
        assert!(emitted.shapes_java.contains(
            "\n  static java.lang.Object projectAppliedNominal(java.lang.String identity, java.lang.Object value) {\n    return applicationPayload((Apply1<?, ?>) value, identity);"
        ));
        assert!(emitted.shapes_java.contains(
            "if (!value.identity.equals(identity)) throw new java.lang.IllegalArgumentException(\"wrong nominal application identity\");"
        ));
        assert!(!emitted.shapes_java.contains("public interface Hidden"));
        assert!(
            !emitted
                .shapes_java
                .contains("public static final class Hidden")
        );
        assert_eq!(
            RUNTIME
                .matches("!asList(declaration.get(\"type_params\")).isEmpty()")
                .count(),
            2
        );
        assert!(RUNTIME.contains("return new PrivateNominal(key, payload);"));
        assert!(RUNTIME.contains("if (!nominal.identity().equals(key))"));
    }

    #[test]
    fn public_existential_newtype_transport_never_exposes_its_payload() {
        let package = build_package(
            &["mod api; pub type { Pack <U>: U { pub mk; pub get; }; };"],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("existential nominal");
        let carrier = emitted
            .shapes_java
            .split_once("public static final class Pack {")
            .unwrap()
            .1
            .split_once("\n    }")
            .unwrap()
            .0;
        assert!(
            carrier.contains("private final java.lang.Object payload;"),
            "{carrier}"
        );
        assert!(
            carrier.contains("private Pack(java.lang.Object payload, boolean internal)"),
            "{carrier}"
        );
        assert!(
            carrier.contains("public <KioCallType_0> Pack(") && carrier.contains(" value()"),
            "{carrier}"
        );
        assert!(!emitted.handle_java.contains("NtH_"));
    }
    #[test]
    fn exact_existential_newtype_factories_preserve_the_payload_without_conversion() {
        let package = build_package(
            &[
                "mod api; pub type { Pack <U>: U { pub mk; pub get; }; }; pub type { Loaded <U>: U & U { pub mk; pub get; }; };",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        for name in ["Pack", "Loaded"] {
            assert!(
                emitted
                    .shapes_java
                    .contains(&format!("return new Api.{name}(payload, true);")),
                "{}",
                emitted.shapes_java
            );
            assert!(
                emitted
                    .shapes_java
                    .contains(&format!("return ((Api.{name}) value).payload;")),
                "{}",
                emitted.shapes_java
            );
            assert!(!emitted.shapes_java.contains(&format!("public {name}(")));
        }
        assert!(!emitted.handle_java.contains("__newtype_body_"));
        let loaded = emitted
            .shapes_java
            .split_once("class Loaded {")
            .expect("Loaded owner")
            .1
            .split_once("\n  }")
            .expect("Loaded class end")
            .0;
        assert!(
            loaded
                .lines()
                .any(|line| line.contains(" value()") && line.contains("Shapes.Callbacks."))
        );
    }
    #[test]
    fn existential_projector_retains_result_binder_after_head_binders() {
        let package = build_package(
            &["mod api; pub type { Packed[A] <U>: U & A { pub mk; pub get; }; };"],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        let declaration = emitted
            .shapes_java
            .lines()
            .find(|line| line.contains(" value(Shapes.Apply1"))
            .expect("public projector method");
        assert!(
            declaration.contains("public static <KioCallType_0> Shapes.Callbacks.")
                && declaration
                    .contains(" value(Shapes.Apply1<Shapes.Api.Packed, KioCallType_0> value)"),
            "{declaration}"
        );
        assert!(
            !declaration.split('{').next().unwrap().contains("Object"),
            "{declaration}"
        );
    }

    #[test]
    fn unchecked_java_recovery_is_local_to_the_erased_value() {
        let package = build_package(
            &[
                "mod api; host type Flag role(bool); host fn relay[T](value: T) -> T; pub fn keep(value: Flag) -> Flag { relay[Flag](value) }",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        let handle = &emitted.handle_java;
        assert!(!handle.contains("SuppressWarnings"));
        assert!(handle.contains(".relay(__a[0])"));
        assert!(handle.contains(".flagToKio(KioRuntime.<Flag>boundaryValue(__a[0]))"));
        assert!(handle.contains("return KioRuntime.<Flag>boundaryValue(__fn_keep.call(value));"));
        assert!(emitted.runtime_java.contains(
            "static <T> T boundaryValue(Object value) {\n    @SuppressWarnings(\"unchecked\")\n    T indexed = (T) value;\n    return indexed;\n  }"
        ));
    }

    #[test]
    fn bottom_values_cast_from_the_erased_body_at_java_boundaries() {
        let package = build_package(
            &[
                "mod api; pub fn keep(value: !) -> ! { value } host fn round(value: ! & !) -> ! & !;",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");

        assert!(
            emitted
                .handle_java
                .contains("return ((java.lang.Void) __fn_keep.call(value));")
                && emitted.handle_java.matches("((java.lang.Void)").count() >= 3,
            "{}",
            emitted.handle_java
        );
    }

    #[test]
    fn wide_argument_slots_keep_independent_binders_after_erasure() {
        let shell = FacadeShellId::new(
            FacadeKind::Product,
            (0..255)
                .map(|index| SemanticKey::Positional { index })
                .collect(),
        );
        let mut declaration = vec!["A".to_owned(); 255];
        declaration[1] = "B".into();
        let wide = WideArguments::new("ChooseArguments", &shell, &declaration);
        let erased = vec!["Object".to_owned(); 255];
        assert_eq!(wide.type_arguments(&erased), ["Object", "Object"]);
        let mut source = String::new();
        render_argument_class(&mut source, &wide, BoundaryFacadeSupportOrigin::Live);
        for expected in [
            "ChooseArguments<T0, T1>",
            "public T1 _1()",
            "public T0 _254()",
            " _254(T0 value)",
            "values.clone()",
            "new java.lang.Object[255]",
        ] {
            assert!(source.contains(expected), "{expected}");
        }
    }

    #[cfg(feature = "cli")]
    #[test]
    fn argument_builders_and_exported_methods_keep_their_sealed_names() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(check_builder_history)
            .expect("start Java history test")
            .join()
            .expect("finish Java history test");
    }

    #[cfg(feature = "cli")]
    fn check_builder_history() {
        let slots = (0..254)
            .map(|i| format!("p{i}: A"))
            .collect::<Vec<_>>()
            .join(", ");
        let wide = format!("pub fn select[A][B]({slots}, last: B) -> B");
        let plain = "pub fn select_arguments()";
        let prime = check_sources(
            &[
                &format!(
                    "mod api; {wide} {{ last }} {plain} {{ () }} pub fn near[A]({slots}) -> A {{ p0 }}"
                ),
                &format!("mod alt; {wide} {{ last }}"),
            ],
            "bridge { api; alt; }",
        );
        let enriched = structural_recovery::recover_package(&prime);
        let package = crate::pass::route::route_package(&enriched);
        let add = |method: &str| format!("nonbreaking {{ add {{ mod api {{ {method}; }} }} }}");
        let replace = format!("breaking {{ remove {{ api.select; }} }}; {}", add(&wide));
        for (first, second, builder, method) in [
            (
                add(&wide),
                add(plain),
                "selectArguments",
                "selectArguments_",
            ),
            (
                add(plain),
                add(&wide),
                "selectArguments_",
                "selectArguments",
            ),
            (add(&wide), replace, "selectArguments", "selectArguments_"),
        ] {
            let signature = format!("sig pkg v(3); v(1) {{ {first} }} v(2) {{ {second} }}");
            let file = parse_signature_file(&signature, Some("pkg")).expect("builder history");
            let mut index = crate::backends::java::JavaHistoryIndex::new(prime.package(), &file);
            let prefix =
                crate::sig::validate_signature_prefix_observed(&file, &mut |generation, epoch| {
                    index.observe(generation, epoch)
                })
                .expect("replay");
            prefix.validate(&file).expect("valid history");
            let history = index.finish().expect("Java names");
            let java =
                lower_package_with_history(&package, "pkg", Some(&(2, prefix.sealed())), &history)
                    .expect("emit with sealed names");
            let handle = java.handle_java;
            let factory = format!("Shapes.SelectArguments.Builder<A, B> {builder}()");
            assert!(handle.contains(&factory), "missing {factory}");
            // The unsealed alt.select sorts first but cannot take api.select's class.
            assert!(
                handle.contains("Shapes.AltSelectArguments.Builder<A, B> selectArguments()"),
                "unsealed method displaced a sealed argument class"
            );
            assert!(handle.contains(&format!("public void {method}()")));
            assert!(handle.contains(" near(A p0, "));
            assert!(!java.shapes_java.contains("NearArguments"));
            assert!(java.shapes_java.contains(" _254(T1 value)"));
        }
    }

    #[test]
    fn wide_callable_and_callback_use_exact_prepared_shells() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let parameters = (0..=JAVA_INSTANCE_REFERENCE_SLOT_LIMIT)
                    .map(|index| format!("p{index}: Str"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let arguments = (0..=JAVA_INSTANCE_REFERENCE_SLOT_LIMIT)
                    .map(|index| format!("p{index}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let callback = (0..=JAVA_INSTANCE_REFERENCE_SLOT_LIMIT)
                    .map(|_| "Str")
                    .collect::<Vec<_>>()
                    .join(" & ");
                let source = format!(
                    "mod api; host type Str role(str); host fn receive({parameters}) -> .; host fn round_callback(callback: ({callback}) -> Str) -> Str; pub fn send({parameters}) -> . {{ receive({arguments}) }}"
                );
                let package = build_package(&[&source], "bridge { api; }");
                let emitted = lower_package(&package, "pkg", None).expect("emit wide Java facade");

                let wide_method = "receive(Shapes.ReceiveArguments<Str> p0)";
                assert!(
                    emitted.host_java.contains(wide_method)
                        && emitted.handle_java.contains("public void send(Shapes.SendArguments<Str> p0)")
                        && emitted.handle_java.contains("Shapes.SendArguments.Builder<Str> sendArguments()")
                        && emitted.handle_java.contains("Shapes.ReceiveArguments.<Str>builder()")
                        && emitted.handle_java.contains("builder()")
                        && emitted.host_java.contains("Shapes.Fn1<Shapes.Product<")
                        && !emitted.host_java.contains("Shapes.Fn255<")
                        && !emitted.shapes_java.contains("interface Fn255<"),
                    "host:\n{}\nhandle:\n{}\nshapes:\n{}",
                    emitted.host_java,
                    emitted.handle_java,
                    emitted.shapes_java
                );
            })
            .expect("spawn wide Java source-shape test")
            .join()
            .expect("run wide Java source-shape test");
    }

    #[test]
    fn retained_host_binding_is_optional_and_keeps_deprecated_nominal_defaults() {
        let package = build_package(&["mod api; pub fn unit() -> . { () }"], "bridge { api; }");
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Gone role(i32);
        host fn archived(value: Gone) -> Gone;
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub fn unit();
      };
    };
  };
}

v(2) {
  nonbreaking {
    remove {
      api.Gone;
      api.archived;
    };
  };
}
",
        );

        assert!(
            emitted.host_java.contains("public interface PkgHost {")
                && !emitted.host_java.contains("PkgHost<Gone>"),
            "{}",
            emitted.host_java
        );
        assert!(
            emitted
                .host_java
                .contains("default Shapes.Api.Gone goneFromKio(java.lang.Integer value)")
                && emitted
                    .host_java
                    .contains("default java.lang.Integer goneToKio(Shapes.Api.Gone value)")
                && emitted
                    .host_java
                    .contains("default Shapes.Api.Gone archived(Shapes.Api.Gone value)"),
            "{}",
            emitted.host_java
        );
        assert!(
            emitted
                .shapes_java
                .contains("/** Storage operations for this exact host declaration.\n     * @deprecated Retained only for source compatibility after removal at contract v2.\n     */\n    @java.lang.Deprecated\n    public interface Gone {"),
            "{}",
            emitted.shapes_java
        );
        assert_eq!(
            emitted
                .host_java
                .matches("host type api.Gone was removed at contract v2")
                .count(),
            2,
            "{}",
            emitted.host_java
        );
        assert!(
            !emitted.handle_java.contains("goneFromKio(")
                && !emitted.handle_java.contains("goneToKio("),
            "{}",
            emitted.handle_java
        );
    }

    #[test]
    fn retained_host_signature_keeps_its_frozen_newtype_carrier() {
        let package = build_package(&["mod api; pub fn unit() -> . { () }"], "bridge { api; }");
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host fn archived(value: Token[.]);
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Token[A]: A { pub mk; get } };
        pub fn unit();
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
      api.archived;
    };
  };
}
",
        );

        assert!(
            !emitted.shapes_java.contains("class Token<"),
            "{}",
            emitted.shapes_java
        );
        assert!(
            emitted.shapes_java.contains(
                "/** Identifies the Kio type constructor `api.Token`, which takes an ordinary type.\n     * @deprecated Retained only for source compatibility after removal at contract v2.\n     */\n    @java.lang.Deprecated\n    public interface Token {"
            ),
            "{}",
            emitted.shapes_java
        );
        assert!(
            emitted
                .host_java
                .contains("archived(Shapes.Apply1<Shapes.Api.Token, Shapes.Unit> value)"),
            "{}",
            emitted.host_java
        );
        assert!(
            !emitted.handle_java.contains(" mk(") && !emitted.handle_java.contains(" get("),
            "{}",
            emitted.handle_java
        );
    }

    #[test]
    fn retained_equal_payload_epochs_ignore_spans_and_close_forall_support() {
        let package = build_package(&["mod api; pub fn unit() -> . { () }"], "bridge { api; }");
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(4);

v(1) {
  breaking {
    add {
      mod api {
        host fn first(value: Box[.]);
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Box[A]: [T] T -> A { pub mk; pub get } };
        pub fn unit();
      };
    };
  };
}

v(2) {
  breaking {
    add {
      mod api {
        host fn second(value: Box[.]);
      };
    };
  };
  nonbreaking {
    modify {
      mod api {
        pub type { Box[A]: [T] T -> A { pub mk; pub get } };
      };
    };
    remove {
      api.first;
    };
  };
}

v(3) {
  breaking {
    remove {
      api.Box;
    };
  };
  nonbreaking {
    remove {
      api.second;
    };
  };
}
",
        );
        assert_eq!(
            emitted
                .shapes_java
                .matches("public interface Box {")
                .count(),
            1
        );
        let stages: Vec<_> = emitted
            .shapes_java
            .lines()
            .enumerate()
            .filter(|(_, line)| {
                line.trim_start()
                    .starts_with("public interface BoxPayload<")
            })
            .collect();
        assert_eq!(
            stages.len(),
            1,
            "equal payload epochs share one stage: {}",
            emitted.shapes_java
        );
        let lines: Vec<_> = emitted.shapes_java.lines().collect();
        let (index, _) = stages[0];
        assert_eq!(lines[index - 2].trim(), "@java.lang.Deprecated");
        assert!(lines[index + 1].contains(
            "@java.lang.Deprecated public <KioType> Shapes.Fn1<KioType, KioCaptured_0> advance();"
        ));
        assert!(!emitted.shapes_java.contains("public record Box"));
    }

    #[test]
    fn retained_only_host_history_keeps_hostless_factory_and_no_runtime_adapter() {
        let package = build_package(&["mod api; pub fn unit() -> . { () }"], "bridge { api; }");
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Gone role(i32);
        host fn archived(value: Gone) -> Gone;
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub fn unit();
      };
    };
  };
}

v(2) {
  nonbreaking {
    remove {
      api.Gone;
      api.archived;
    };
  };
}
",
        );

        assert!(
            emitted.host_java.contains("default Shapes.Api.Gone")
                && emitted.handle_java.contains("Pkg create() {")
                && emitted
                    .handle_java
                    .contains("KioRuntime.createPackage(KIO_IR_JSON, new KioRuntime.KioObject()))"),
            "retained-only Java host history made a current host/factory argument mandatory:\nhost:\n{}\nhandle:\n{}",
            emitted.host_java,
            emitted.handle_java
        );
        assert!(
            !emitted.handle_java.contains("__ns_API.set(\"archived\"")
                && !emitted.handle_java.contains("goneFromKio")
                && !emitted.handle_java.contains("goneToKio"),
            "retained-only Java host history entered the live runtime adapter:\n{}",
            emitted.handle_java
        );
    }

    #[test]
    fn retained_wide_host_method_keeps_one_exact_prepared_shell() {
        // The CLI uses a dedicated stack for recursive compiler passes; keep
        // this retained-wide fixture in the same context as the live-wide test.
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let parameters = (0..=JAVA_INSTANCE_REFERENCE_SLOT_LIMIT)
                    .map(|index| format!("p{index}: Gone"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let package =
                    build_package(&["mod api; pub fn unit() -> . { () }"], "bridge { api; }");
                let signature = format!(
                    "sig pkg v(3);
v(1) {{
  breaking {{
    add {{
      mod api {{
        host type Gone role(str);
        host fn archived({parameters}) -> .;
      }}
    }}
  }};
  nonbreaking {{
    add {{
      mod api {{
        pub fn unit() -> .;
      }}
    }}
  }}
}}
v(2) {{
  nonbreaking {{
    remove {{
        api.archived;
        api.Gone;

    }}
  }}
}}
"
                );
                let emitted = lower_with_sig(&package, &signature);
                let declaration = emitted
                    .host_java
                    .lines()
                    .find(|line| line.contains("default void archived("))
                    .expect("retained wide Java host declaration");

                assert!(
                    declaration.contains("Shapes.ArchivedArguments<")
                        && declaration.contains(" p0)")
                        && !declaration.contains(" p1")
                        && emitted
                            .shapes_java
                            .contains("private final java.lang.Object[] values;")
                        && emitted.shapes_java.contains("builder()"),
                    "host:\n{}\nshapes:\n{}",
                    emitted.host_java,
                    emitted.shapes_java
                );
                let shell = declaration
                    .split_once("Shapes.")
                    .and_then(|(_, tail)| tail.split_once('<'))
                    .map(|(name, _)| name)
                    .expect("retained wide method names its exact shell");
                assert!(
                    emitted.shapes_java.contains(&format!(
                        "@java.lang.Deprecated\n  public static final class {shell}<"
                    )) && emitted
                        .shapes_java
                        .contains("@java.lang.Deprecated public static <")
                        && emitted.shapes_java.contains(
                            "@java.lang.Deprecated\n    public static final class Builder"
                        )
                        && emitted
                            .shapes_java
                            .contains("@java.lang.Deprecated public T0 _254()")
                        && emitted
                            .shapes_java
                            .contains("@java.lang.Deprecated public Builder<")
                        && emitted
                            .shapes_java
                            .contains(&format!("@java.lang.Deprecated public {shell}<")),
                    "retained wide shell and helpers are not visibly deprecated:\n{}",
                    emitted.shapes_java
                );
            })
            .expect("spawn retained-wide Java source-shape test")
            .join()
            .expect("run retained-wide Java source-shape test");
    }

    #[test]
    fn live_support_identity_dominates_retained_history() {
        let package = build_package(
            &[
                "mod api; host type Str role(str); host fn current(callback: Str -> .) -> .; pub fn unit() -> . { () }",
            ],
            "bridge { api; }",
        );
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type Str role(str);
        host fn removed(callback: Str -> .);
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub fn unit();
      };
    };
  };
}

v(2) {
  nonbreaking {
    remove {
      api.removed;
    };
  };
}
",
        );
        assert!(
            emitted.shapes_java.contains("public interface Fn1<")
                && !emitted.shapes_java.contains(
                    "@java.lang.Deprecated\n  @FunctionalInterface\n  public interface Fn1<"
                ),
            "live Java callable support inherited retained deprecation:\n{}",
            emitted.shapes_java
        );
    }

    #[test]
    fn live_newtype_payload_dominates_retained_same_identity() {
        let package = build_package(
            &[
                "mod api; host type Str role(str); pub type { Token: Str { pub mk; pub get; }; }; host fn current(value: Token) -> .; pub fn unit() -> . { () }",
            ],
            "bridge { api; }",
        );
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(3);

v(1) {
  breaking {
    add {
      mod api {
        host type I32 role(i32);
        host fn old(value: Token);
      };
    };
  };
  nonbreaking {
    add {
      mod api {
        pub type { Token: I32 { pub mk; pub get } };
        pub fn unit();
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
      api.I32;
      api.old;
    };
  };
}
",
        );
        let carrier = exact_newtype_carrier("api", "Token");
        let leaf = carrier.rsplit('.').next().unwrap();
        assert!(
            emitted
                .shapes_java
                .contains(&format!("public static final class {leaf}<Str>"))
                && emitted
                    .shapes_java
                    .contains(&format!("public {leaf}(Str value)"))
                && emitted.shapes_java.contains("public Str value()")
                && !emitted
                    .shapes_java
                    .contains(&format!("public {leaf}(Shapes.Api.I32 value)")),
            "retained payload replaced the live Java newtype carrier:\n{}",
            emitted.shapes_java
        );
    }

    #[test]
    fn source_parameters_group_native_heads_without_changing_semantic_slots() {
        let package = build_package(
            &[
                "mod api; host type A; host type B; host type C; pub type Pair = A & B; host fn split(x: A, y: B) -> A; host fn grouped(pair: Pair) -> Pair; host fn mixed(x: A, pair: B & C) -> A; host fn generic[T](value: T) -> T; host fn unit(value: .) -> .;",
            ],
            "bridge { api; }",
        );
        let prepared = PreparedBoundaryCallableSites::collect(&package, None).expect("prepare");
        let shapes = JavaShapes::new(&package, &prepared);
        for (name, semantic, native) in [
            ("split", 2, 2),
            ("grouped", 2, 1),
            ("mixed", 3, 2),
            ("generic", 1, 1),
            ("unit", 0, 0),
        ] {
            let site = prepared.sites().find(|site| {
                matches!(site.site().owner(), BoundaryFacadeSiteOwner::HostFunction { name: leaf } if leaf == name)
            }).expect("host site");
            let callable = render_prepared_callable(site, &shapes).expect("render");
            let public = JavaParameters::head(site, &shapes, &callable.param_javas);
            assert_eq!(callable.param_uses.len(), semantic, "{name}");
            assert_eq!(
                public.types(&callable.param_javas).expect("types").len(),
                native,
                "{name}"
            );
            assert_eq!(
                public.expand("p").expect("expand").len(),
                semantic,
                "{name}"
            );
            let values = (0..semantic)
                .map(|index| format!("value{index}"))
                .collect::<Vec<_>>();
            assert_eq!(
                public
                    .pack(&callable.param_javas, &values)
                    .expect("pack")
                    .len(),
                native,
                "{name}"
            );
        }
    }

    #[test]
    fn grouped_callbacks_returned_stages_and_generic_unit_keep_their_cut() {
        let package = build_package(
            &[
                "mod api; host type A; host type B; pub fn first(x: A, y: B) -> A { x } pub fn second(pair: A & B) -> A & B { pair } pub fn generic[T](value: T) -> T { value } pub fn unit(value: .) -> . { value } pub fn returned(x: A) -> B -> A { .(y: B) { x } } pub fn callback(step: (A & B) -> A, pair: A & B) -> A { step(pair) }",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit grouped Java");
        for signature in [
            "first(A x, B y)",
            "second(Shapes.Product<A, B> pair)",
            "<T> T generic(T value)",
            "void unit()",
            "Shapes.Fn1<B, A> returned(A x)",
            "callback(Shapes.Fn1<Shapes.Product<A, B>, A> step, Shapes.Product<A, B> pair)",
        ] {
            assert!(
                emitted.handle_java.contains(signature),
                "missing {signature}:\n{}",
                emitted.handle_java
            );
        }
    }

    #[test]
    fn retained_host_parameters_keep_grouping_without_execution() {
        let package = build_package(
            &["mod api; host type A; host type B; pub fn unit() -> . { () }"],
            "bridge { api; }",
        );
        let emitted = lower_with_sig(
            &package,
            "sig pkg v(3); v(1) { breaking { add { mod api { host type A; host type B; host fn archived(pair: A & B) -> A; }; }; }; nonbreaking { add { mod api { pub fn unit(); }; }; }; } v(2) { nonbreaking { remove { api.archived; }; }; }",
        );
        assert!(
            emitted
                .host_java
                .contains("default A archived(Shapes.Product<A, B> pair)"),
            "{}",
            emitted.host_java
        );
        assert!(
            !emitted.handle_java.contains(".set(\"archived\""),
            "{}",
            emitted.handle_java
        );
    }

    #[test]
    fn type_variables_keep_ordered_head_and_generic_rank_n_scope() {
        let package = build_package(
            &[
                "mod main; host type Str role(str); pub type { T: Str { pub mk; pub get; }; }; host fn apply_poly(f: [T] T -> T) -> Str; pub fn ordered(value: T)[T](later: T) -> T { later }",
            ],
            "bridge { main; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");

        assert!(
            emitted
                .host_java
                .contains("Str applyPoly(Shapes.Callbacks.ApplyPolyF f);"),
            "{}",
            emitted.host_java
        );
        assert!(
            emitted
                .shapes_java
                .contains("public <KioType> Shapes.Fn1<KioType, KioType> advance();")
        );
        assert!(!emitted.host_java.contains("Fn1<Object, Object>"));
        assert!(
            emitted
                .handle_java
                .contains("public <T> T ordered(Shapes.Main.T<Str> value, T later)"),
            "{}",
            emitted.handle_java
        );
    }

    #[test]
    fn unrelated_source_sites_share_a_canonical_callback_interface() {
        let package = build_package(
            &[
                "mod testapi; host type String role(str);",
                "mod testapi/arith; import testapi {type String} host fn apply_poly(f: [T] T -> T) -> String; host fn apply_polymorphic_identity_with_a_deliberately_long_public_name( f: [U] U -> U ) -> String;",
            ],
            "bridge { testapi; testapi/arith; }",
        );
        let prepared = PreparedBoundaryCallableSites::collect(&package, None)
            .expect("prepare Java rank-N site");
        let shapes = JavaShapes::new(&package, &prepared);
        let site = prepared
            .sites()
            .find(|site| {
                site.site().module_segments() == ["testapi", "arith"]
                    && matches!(
                        site.site().owner(),
                        BoundaryFacadeSiteOwner::HostFunction { name } if name == "apply_poly"
                    )
            })
            .expect("rank-N host site");
        let BoundaryCallableHeadStage::Value { slots } = site.plan().entry().head_stages[0] else {
            panic!("rank-N host site starts with one value stage")
        };
        let rank_n = java_forall_interface_name(site, site.plan().facade(), slots[0], &shapes)
            .expect("name rank-N interface");
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        assert!(emitted.host_java.contains(&format!("Shapes.{rank_n} f")));
        assert!(emitted.shapes_java.contains(&format!(
            "public interface {} {{",
            rank_n.rsplit('.').next().unwrap()
        )));
        let long_site = prepared
            .sites()
            .find(|site| {
                matches!(
                    site.site().owner(),
                    BoundaryFacadeSiteOwner::HostFunction { name }
                        if name
                            == "apply_polymorphic_identity_with_a_deliberately_long_public_name"
                )
            })
            .expect("long rank-N host site");
        let BoundaryCallableHeadStage::Value { slots } = long_site.plan().entry().head_stages[0]
        else {
            panic!("long rank-N host site starts with one value stage")
        };
        let exact =
            java_forall_exact_identity(long_site, long_site.plan().facade(), slots[0], &shapes)
                .expect("identify long rank-N interface");
        let bounded =
            java_forall_interface_name(long_site, long_site.plan().facade(), slots[0], &shapes)
                .expect("name long rank-N interface");
        assert_eq!(
            bounded, rank_n,
            "alpha-renaming and source-site names do not change the stage"
        );
        assert_eq!(exact, "e0;q*fb0;b0;", "exact shape identity is unchanged");
        assert_eq!(bounded, "Callbacks.Callback");
        assert_eq!(
            emitted
                .shapes_java
                .matches(&format!(
                    "public interface {} {{",
                    bounded.rsplit('.').next().unwrap()
                ))
                .count(),
            1
        );
    }

    #[test]
    fn wide_dependent_rank_n_shapes_keep_bounded_native_names() {
        for width in [30, 128] {
            let domain = vec!["T"; width].join(" & ");
            let source = format!("mod api; host fn use_stage(f: [T] ({domain}) -> T) -> .;");
            let package = build_package(&[&source], "bridge { api; }");
            let emitted = lower_package(&package, "pkg", None).expect("emit wide Java stage");
            assert!(emitted.shapes_java.contains("public interface UseStageF {"));
            assert!(emitted.host_java.contains("Shapes.Callbacks.UseStageF f"));
        }
    }

    #[test]
    fn bounded_forall_registry_compares_full_identity_and_declaration() {
        let mut interfaces = BTreeMap::new();
        let name = "KioStage_H0000000000000000".to_owned();
        let retained = BoundaryFacadeSupportOrigin::Retained {
            removed_at_version: 2,
        };
        register_java_forall_interface(
            &mut interfaces,
            name.clone(),
            "complete first identity".to_owned(),
            "exact declaration".to_owned(),
            retained,
        )
        .unwrap();
        register_java_forall_interface(
            &mut interfaces,
            name.clone(),
            "complete first identity".to_owned(),
            "exact declaration".to_owned(),
            BoundaryFacadeSupportOrigin::Live,
        )
        .unwrap();
        let before = interfaces.clone();
        for (identity, declaration) in [
            ("complete different identity", "exact declaration"),
            ("complete first identity", "different declaration"),
        ] {
            assert!(
                register_java_forall_interface(
                    &mut interfaces,
                    name.clone(),
                    identity.to_owned(),
                    declaration.to_owned(),
                    retained,
                )
                .is_err()
            );
            assert_eq!(interfaces, before);
        }
        assert_eq!(interfaces[&name].2, BoundaryFacadeSupportOrigin::Live);
    }

    #[test]
    fn unsaturated_and_saturated_nominals_share_the_exact_application_index() {
        let package = build_package(
            &[
                "mod api; pub type { Box[A]: A { pub mk; pub get; }; }; pub type { Functor[*F]: [A] F[A] -> F[A] { pub mk; pub get; }; }; host fn round(value: Functor[Box]) -> Functor[Box];",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        assert!(
            emitted
                .shapes_java
                .contains("`api.Box`, which takes an ordinary type.")
        );
        assert!(
            emitted.shapes_java.contains(
                "`api.Functor`, which takes a type constructor taking one ordinary type."
            )
        );
        let functor = "Shapes.Apply1<Shapes.Api.Functor, Shapes.Api.Box>";
        assert!(
            emitted
                .host_java
                .contains(&format!("{functor} round({functor} value);")),
            "{}",
            emitted.host_java
        );
        for name in ["Box", "Functor"] {
            assert!(
                emitted
                    .shapes_java
                    .contains(&format!("public interface {name} {{"))
            );
            assert!(!emitted.shapes_java.contains(&format!("class {name}<")));
        }
        assert!(
            emitted
                .shapes_java
                .contains("private Apply1(java.lang.String identity, java.lang.Object payload)")
        );
        assert!(!emitted.shapes_java.contains("public Apply1("));
        assert!(
            !emitted.handle_java.contains("_lift(") && !emitted.handle_java.contains("_project(")
        );
        assert!(
            emitted
                .shapes_java
                .contains("Shapes.Apply1<Shapes.Api.Box, KioCallType_0> of("),
            "{}",
            emitted.handle_java
        );
    }
    #[test]
    fn nominal_application_indices_do_not_grant_generic_payload_access() {
        let package = build_package(
            &[
                "mod api; pub type { Box[A]: A & . { pub mk; pub get; }; }; pub type { Hidden[A]: A & . { mk; get; }; };",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        let visible = emitted
            .shapes_java
            .split_once("interface Box {")
            .expect("Box owner")
            .1
            .split_once("\n    }")
            .expect("Box class end")
            .0;
        assert!(visible.contains(" of(") && visible.contains(" value("));
        let hidden = emitted
            .shapes_java
            .split_once("interface Hidden {")
            .unwrap()
            .1
            .split_once("\n    }")
            .unwrap()
            .0;
        assert!(
            !hidden.contains(" of(") && !hidden.contains(" value("),
            "{hidden}"
        );
        assert!(
            !emitted.handle_java.contains("_lift(") && !emitted.handle_java.contains("_project(")
        );
        assert!(
            !emitted.shapes_java.contains("fromNative(")
                && !emitted.shapes_java.contains("toNative(")
        );
        let application = emitted
            .shapes_java
            .split_once("public static final class Apply1<F, A> {")
            .unwrap()
            .1
            .split_once("\n  }")
            .unwrap()
            .0;
        assert!(
            application.contains("private final java.lang.Object payload;")
                && !application.contains("public "),
            "{application}"
        );
        assert!(
            emitted
                .shapes_java
                .contains("wrong nominal application identity")
        );
    }
    #[test]
    fn parameterized_host_type_storage_helpers_are_declaration_specific() {
        let package = build_package(
            &["mod api; host type Box[A]; host fn round[A](value: Box[A]) -> Box[A];"],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        let index = "Shapes.Apply1<Shapes.Api.Box, KioHostArg_0>";
        assert!(emitted.shapes_java.contains("public interface Box {"));
        assert!(
            emitted.shapes_java.contains(&format!(
                "public static <KioHostArg_0> {index} fromNative(java.lang.Object value)"
            )),
            "{}",
            emitted.shapes_java
        );
        assert!(emitted.shapes_java.contains(&format!(
            "public static <KioHostArg_0> java.lang.Object toNative({index} value)"
        )));
        assert!(
            emitted
                .shapes_java
                .contains("applicationPayload(value, \"api\\u0000Box\")")
        );
        assert!(
            !emitted.handle_java.contains("_lift(") && !emitted.handle_java.contains("_project(")
        );
        assert!(!emitted.host_java.contains("Apply1<Object"));
    }
    #[test]
    fn procedure_callbacks_keep_explicit_unit_results_in_both_directions() {
        let package = build_package(
            &[
                "mod api; host type Str role(str); pub fn invoke(callback: Str -> .) -> . { callback(\"called\"[Str]) } pub fn supply() -> Str -> . { .(_value: Str) { () } }",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        assert!(
            emitted
                .handle_java
                .contains("public void invoke(Shapes.Fn1<Str, Shapes.Unit> callback)")
        );
        assert!(
            emitted
                .handle_java
                .contains("public Shapes.Fn1<Str, Shapes.Unit> supply()")
        );
        assert!(emitted.handle_java.contains("__fn_invoke.call(callback);"));
        assert_eq!(emitted.handle_java.matches("__fn_supply.call()").count(), 1);
        assert!(!emitted.handle_java.contains("__convert("));
        assert!(
            emitted
                .runtime_java
                .contains("((Shapes.Fn1<Object, Object>) value).apply(domain)")
        );
    }
    #[test]
    fn public_opaque_newtypes_are_nameable_without_public_payload_access() {
        let package = build_package(
            &[
                "mod api; import __comptime__; type { Hidden_payload: . { mk; get; }; }; pub type { Opaque_a: Hidden_payload { mk; get; }; }; pub type { Opaque_b: Hidden_payload { mk; get; }; }; pub type { Constructor_only[A]: A { pub mk; get; }; }; pub type { Projector_only[A]: A { mk; pub get; }; }; pub type { Existential <U>: U { mk; pub get; }; }; pub type { Transparent_both: . { pub mk; pub get; }; }; pub type Unit_alias = .; pub type { Constructor_unit_alias: Unit_alias { pub mk; get; }; }; pub type { Unit: . { mk; get; }; }; rec { pub type { Outer: Hidden { pub mk; pub get; }; }; pub type { Hidden: Outer { mk; get; }; }; } pub rec type { Direct_recursive: . | Direct_recursive { pub mk; pub get; }; }; pub rec type { Recursive_constructor: . | Recursive_constructor { pub mk; get; }; }; pub rec type { Recursive_projector: . | Recursive_projector { mk; pub get; }; }; pub type { Comptime_both: __Type__ { pub mk; pub get; }; }; pub type { Comptime_opaque: __Type__ { mk; get; }; }; pub type { Comptime_constructor: __Type__ { pub mk; get; }; }; pub type { Packed_function: (Opaque_a & Projector_only[.]) -> Opaque_a { pub mk; pub get; }; }; pub type { Spread_function: [A] (Opaque_a & A) -> Opaque_a { pub mk; pub get; }; }; pub fn keep_a(value: Opaque_a) -> Opaque_a { value } pub fn keep_b(value: Opaque_b) -> Opaque_b { value } host fn echo_outer(value: Outer) -> Outer; host fn echo_direct(value: Direct_recursive) -> Direct_recursive; host fn nested_partial(value: Opaque_a & Projector_only[.]) -> Opaque_a | Projector_only[.]; host fn nested_both(value: Transparent_both & Transparent_both) -> Transparent_both & Transparent_both;",
            ],
            "bridge { api; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");

        let class_body = |name: &str| {
            let name = host_name_core(name);
            let header = format!("public static final class {name} {{");
            emitted
                .shapes_java
                .split_once(&header)
                .expect("public nominal carrier")
                .1
                .split_once("\n    }")
                .expect("carrier end")
                .0
        };
        for name in ["Opaque_a", "Opaque_b", "Hidden", "Comptime_opaque"] {
            let body = class_body(name);
            assert!(
                body.contains("private final java.lang.Object payload;"),
                "{name}: {body}"
            );
            assert!(
                !body.contains("public ") && !body.contains(" value()"),
                "{name}: {body}"
            );
        }
        for name in [
            "Transparent_both",
            "Outer",
            "Direct_recursive",
            "Comptime_both",
            "Packed_function",
            "Spread_function",
        ] {
            let body = class_body(name);
            assert!(
                body.contains("private final java.lang.Object payload;")
                    && body.contains("public ")
                    && body.contains(" value()"),
                "{name}: {body}"
            );
            assert!(
                body.lines()
                    .filter(|line| line.trim_start().starts_with("public "))
                    .all(|line| !line.contains("Object")),
                "{name}: {body}"
            );
        }
        for name in ["Constructor_only", "Projector_only"] {
            let name = host_name_core(name);
            assert!(
                emitted
                    .shapes_java
                    .contains(&format!("public interface {name} {{"))
            );
            assert!(!emitted.shapes_java.contains(&format!("class {name}<")));
        }
        assert!(emitted.shapes_java.contains("public record Unit() {}"));
        let marker = |name| {
            emitted
                .shapes_java
                .split_once(&format!("public interface {name} {{"))
                .unwrap()
                .1
                .split_once("\n    }")
                .unwrap()
                .0
        };
        assert!(
            marker("ConstructorOnly").contains(" of(")
                && !marker("ConstructorOnly").contains(" value(")
        );
        assert!(
            !marker("ProjectorOnly").contains(" of(")
                && marker("ProjectorOnly").contains(" value(")
        );
        assert!(class_body("Existential").contains(" value()"));
        assert!(class_body("Constructor_unit_alias").contains("public ConstructorUnitAlias("));
        assert!(
            emitted
                .host_java
                .contains("Shapes.Api.Outer echoOuter(Shapes.Api.Outer value)")
        );
        assert!(
            emitted.host_java.contains(
                "Shapes.Api.DirectRecursive echoDirect(Shapes.Api.DirectRecursive value)"
            )
        );
        let constructor = class_body("Recursive_constructor")
            .lines()
            .find(|line| line.contains("public RecursiveConstructor("))
            .unwrap();
        let projector = class_body("Recursive_projector")
            .lines()
            .find(|line| line.contains(" value()"))
            .unwrap();
        assert!(
            constructor.contains("Shapes.Sum<Shapes.Unit, Shapes.Api.RecursiveConstructor>"),
            "{constructor}"
        );
        assert!(
            projector.contains("Shapes.Sum<Shapes.Unit, Shapes.Api.RecursiveProjector>"),
            "{projector}"
        );
        assert!(class_body("Comptime_both").contains("public java.lang.Void value()"));
        assert!(class_body("Packed_function").contains("Shapes.Fn1<Shapes.Product<Shapes.Api.OpaqueA, Shapes.Apply1<Shapes.Api.ProjectorOnly, Shapes.Unit>>, Shapes.Api.OpaqueA>"));
        assert!(!emitted.shapes_java.contains("Api.HiddenPayload"));
        assert!(
            !emitted
                .shapes_java
                .contains("public static final class HiddenPayload")
        );
        assert!(
            !emitted
                .shapes_java
                .contains("public interface HiddenPayload")
        );
        for line in emitted.shapes_java.lines().filter(|line| {
            line.starts_with("  public ")
                || line.trim_start().starts_with("public static final class ")
                || line.trim_start().starts_with("public interface ")
        }) {
            assert!(
                !line.contains("Object"),
                "erased payload leaks into public carrier API: {line}"
            );
        }
    }

    #[test]
    fn comptime_prefixed_user_types_keep_exact_boundary_identity() {
        let package = build_package(
            &[
                "mod visible; host type I32 role(i32); pub type { Comptime_bool: I32 { pub mk; pub get; }; }; pub fn round_visible(value: Comptime_bool) -> Comptime_bool { value }",
                "mod hidden; host type I32 role(i32); pub type { Comptime_bool: I32 { mk; get; }; }; pub fn round_hidden(value: Comptime_bool) -> Comptime_bool { value }",
                "mod generic; pub fn keep[Comptime_bool](value: Comptime_bool) -> Comptime_bool { value }",
                "mod hostish; host type Comptime_bool role(i32); pub type { Wrapped: Comptime_bool { pub mk; pub get; }; }; pub fn round_host(value: Comptime_bool) -> Comptime_bool { value } pub fn round_wrapped(value: Wrapped) -> Wrapped { value }",
                "mod aliasing; host type I32 role(i32); pub type Comptime_bool = I32; pub fn round_alias(value: Comptime_bool) -> Comptime_bool { value }",
            ],
            "bridge { visible; hidden; generic; hostish; aliasing; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        let visible = exact_newtype_carrier("visible", "Comptime_bool");
        let hidden = exact_newtype_carrier("hidden", "Comptime_bool");
        let wrapped = exact_newtype_carrier("hostish", "Wrapped");

        assert_eq!(
            emitted
                .shapes_java
                .matches("public static final class ComptimeBool<")
                .count(),
            2,
            "{}",
            emitted.shapes_java
        );
        assert!(
            emitted.handle_java.contains(&format!(
                "Shapes.{visible}<I32, HiddenI32, ComptimeBool, VisibleI32> roundVisible(Shapes.{visible}<I32, HiddenI32, ComptimeBool, VisibleI32> value)"
            )) && emitted.handle_java.contains(&format!(
                "Shapes.{hidden}<I32, HiddenI32, ComptimeBool, VisibleI32> roundHidden(Shapes.{hidden}<I32, HiddenI32, ComptimeBool, VisibleI32> value)"
            ))
                && emitted
                    .handle_java
                    .contains("public <ComptimeBoolN2> ComptimeBoolN2 keep(ComptimeBoolN2 value)")
                && emitted
                    .handle_java
                    .contains("public ComptimeBool roundHost(ComptimeBool value)")
                && emitted
                    .handle_java
                    .contains("public I32 roundAlias(I32 value)")
                && emitted
                    .handle_java
                    .contains(&format!("Shapes.{wrapped}<"))
                && emitted
                    .shapes_java
                    .contains("public static final class Wrapped<"),
            "{}",
            emitted.handle_java
        );
    }

    #[test]
    fn same_leaf_host_types_keep_exact_roles() {
        let package = build_package(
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
            crate::host_descriptor::exact_host_type_role(&package, &ty(&["left", "Shared"]),),
            Some(crate::ast::Role::I32),
        );
        assert_eq!(
            crate::host_descriptor::exact_host_type_role(&package, &ty(&["right", "Shared"]),),
            Some(crate::ast::Role::Str),
        );
        assert_eq!(
            crate::host_descriptor::exact_host_type_role(&package, &ty(&["Shared"])),
            None,
        );
    }

    #[test]
    fn same_leaf_public_newtypes_keep_exact_carrier_identities() {
        let package = build_package(
            &[
                "mod left; pub type { Token: . { mk; get; }; }; host fn round_token(value: Token) -> Token;",
                "mod right; pub type { Token: . { mk; get; }; }; host fn round_token(value: Token) -> Token;",
            ],
            "bridge { left; right; }",
        );
        let emitted = lower_package(&package, "pkg", None).expect("emit Java");
        let left = emitted
            .host_java
            .lines()
            .find(|line| line.contains("roundToken") && line.contains("Left.Token"))
            .expect("left host method");
        let right = emitted
            .host_java
            .lines()
            .find(|line| line.contains("roundToken") && line.contains("Right.Token"))
            .expect("right host method");

        assert_ne!(left, right, "{}", emitted.host_java);
        assert!(
            !left.contains("Object") && !right.contains("Object"),
            "{}",
            emitted.host_java
        );
        let left_carrier = exact_newtype_carrier("left", "Token");
        let right_carrier = exact_newtype_carrier("right", "Token");
        assert_ne!(left_carrier, right_carrier);
        assert!(
            emitted
                .shapes_java
                .matches("public static final class Token")
                .count()
                == 2,
            "{}",
            emitted.shapes_java
        );
    }

    #[test]
    fn partial_carrier_name_is_stable_when_an_unrelated_host_surface_claims_its_readable_base() {
        let target = "mod zed; pub type { Token: . { mk; get; }; }; host fn round_token(value: Token) -> Token;";
        let baseline = build_package(&[target], "bridge { zed; }");
        let with_earlier_shape = build_package(
            &[
                "mod aaa; pub type { Token: . { pub mk; pub get; }; }; host fn unrelated(value: Token) -> Token;",
                target,
            ],
            "bridge { aaa; zed; }",
        );
        let baseline = lower_package(&baseline, "pkg", None).expect("emit baseline Java");
        let with_earlier_shape =
            lower_package(&with_earlier_shape, "pkg", None).expect("emit augmented Java");
        let target_method = |host_java: &str| {
            host_java
                .lines()
                .find(|line| line.contains("roundToken") && line.contains("Zed.Token"))
                .expect("target host method")
                .trim()
                .to_owned()
        };

        assert_eq!(
            target_method(&baseline.host_java),
            target_method(&with_earlier_shape.host_java),
            "baseline:\n{}\nwith unrelated earlier shape:\n{}",
            baseline.host_java,
            with_earlier_shape.host_java,
        );
    }
}

fn java_string_literal(s: &str) -> String {
    format!("\"{}\"", escape_java(s))
}

fn java_chunked_string_builder(s: &str) -> String {
    const CHUNK_CHARS: usize = 4000;
    let mut out = format!("    var out = new java.lang.StringBuilder({});\n", s.len());
    let mut chunk = String::new();
    for ch in s.chars() {
        chunk.push(ch);
        if chunk.chars().count() >= CHUNK_CHARS {
            out.push_str("    out.append(");
            out.push_str(&java_string_literal(&chunk));
            out.push_str(");\n");
            chunk.clear();
        }
    }
    out.push_str("    out.append(");
    out.push_str(&java_string_literal(&chunk));
    out.push_str(");\n");
    out.push_str("    return out.toString();\n");
    out
}
