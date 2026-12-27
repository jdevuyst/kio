//! Kio' → Python lowering.

use crate::ast::Routed;

const RUNTIME: &str = include_str!("runtime.py");

#[cfg(test)]
mod runtime_tests {
    use super::RUNTIME;

    #[test]
    fn statement_spine_does_not_reenter_the_evaluator() {
        let spine = RUNTIME
            .split_once("    def eval(")
            .unwrap()
            .1
            .split_once("        if tag == \"Unit\":")
            .unwrap()
            .0;
        assert!(spine.contains("while True:"));
        assert!(spine.contains("local = dict(env)"));
        assert_eq!(spine.matches("expr = data[\"body\"]").count(), 2);
        assert!(!spine.contains("self.eval(module_key, data[\"body\"]"));
    }

    #[test]
    fn product_projection_does_not_collect_argument_slots() {
        let projection = RUNTIME
            .split_once("def _product_slot(")
            .unwrap()
            .1
            .split_once("def _sum_inject(")
            .unwrap()
            .0;
        assert!(!projection.contains("_product_slots("));
    }

    #[test]
    fn guest_binding_does_not_collect_argument_slots() {
        let callable = RUNTIME
            .split_once("class _KioFunction(KioFn):")
            .unwrap()
            .1
            .split_once("class _KioPoly(")
            .unwrap()
            .0;
        let guest = RUNTIME
            .split_once("    def _make_fn(")
            .unwrap()
            .1
            .split_once("    def eval(")
            .unwrap()
            .0;
        assert!(!callable.contains("_product_slots("));
        assert!(!guest.contains("_product_slots("));

        let host = RUNTIME
            .split_once("    def _host_fn_value(")
            .unwrap()
            .1
            .split_once("    def _call_prepared_host(")
            .unwrap()
            .0;
        assert!(host.contains("_product_slots("));
    }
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

/// Lower a typed (post-recovery) Kio package to a single Python module.
/// The Kio package declaration supplies the facade type names. The
/// namespace is the fallback for a package without a manifest.
pub fn lower_package_to_module(
    package: &crate::pass::resolve::Package<Routed>,
    namespace: &str,
) -> Result<String, EmitError> {
    lower_package_to_module_with_signature(package, namespace, None)
}

/// Lower using a replayed interface for boundary preparation. A replayed
/// interface does not carry name chronology; use `lower_package_with_changelog`
/// when the original changelog is available.
pub fn lower_package_to_module_with_signature(
    package: &crate::pass::resolve::Package<Routed>,
    namespace: &str,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
) -> Result<String, EmitError> {
    let stub = super::stub::render_stub_artifact(package, namespace, sig)
        .map_err(|error| EmitError::internal(error.message))?;
    lower_runtime_module(package, sig, &stub, false)
}

/// Render runtime and checker views together. The stub records the exact stage
/// bases while rendering; the runtime publishes that same inventory without
/// parsing generated annotations or repeating stub preparation.
pub fn lower_package(
    package: &crate::pass::resolve::Package<Routed>,
    namespace: &str,
) -> Result<(String, super::stub::PythonStubPackage), EmitError> {
    lower_package_with_export_history(package, namespace, &[])
}

/// Render both Python artifacts using a validated signature changelog for
/// export-name chronology. The entire changelog, including its draft, is
/// parsed and checked before the sealed history is used.
pub fn lower_package_with_changelog(
    package: &crate::pass::resolve::Package<Routed>,
    namespace: &str,
    source: &str,
) -> Result<(String, super::stub::PythonStubPackage), EmitError> {
    let package_name = package
        .package_file()
        .map(|file| file.package_name.as_str());
    let file =
        crate::pass::parser::parse_signature_file(source, package_name).map_err(|error| {
            EmitError {
                message: format!("cannot parse signature changelog: {}", error.diag().1),
            }
        })?;
    let mut names = super::PythonNameHistory::new(package, &file);
    let prefix = crate::sig::validate_signature_prefix_observed(&file, &mut |generation, epoch| {
        names.observe(generation, epoch);
    })
    .map_err(|error| EmitError {
        message: format!("cannot replay signature changelog: {}", error.diag().1),
    })?;
    prefix.validate(&file).map_err(|error| EmitError {
        message: format!("cannot replay signature changelog: {}", error.diag().1),
    })?;
    let (output, host) = names.finish().map_err(EmitError::internal)?;
    lower_package_with_histories(package, namespace, &output, &host, false)
}

pub(crate) fn lower_package_with_export_history(
    package: &crate::pass::resolve::Package<Routed>,
    namespace: &str,
    history: &[crate::backends::public_names::PublicNameDelta],
) -> Result<(String, super::stub::PythonStubPackage), EmitError> {
    lower_package_with_histories(package, namespace, history, &[], false)
}

pub(crate) fn lower_package_with_histories(
    package: &crate::pass::resolve::Package<Routed>,
    namespace: &str,
    history: &[crate::backends::public_names::PublicNameDelta],
    host_history: &[crate::backends::public_names::PublicNameDelta],
    host_checks: bool,
) -> Result<(String, super::stub::PythonStubPackage), EmitError> {
    let stub = super::stub::render_stub_artifact_with_histories(
        package,
        namespace,
        None,
        history,
        host_history,
    )
    .map_err(|error| EmitError::internal(error.message))?;
    let module = lower_runtime_module(package, None, &stub, host_checks)?;
    let stub = stub
        .into_package()
        .map_err(|error| EmitError::internal(error.message))?;
    Ok((module, stub))
}

fn lower_runtime_module(
    package: &crate::pass::resolve::Package<Routed>,
    sig: Option<&(u32, crate::sig::ReplayedInterface)>,
    stub: &super::stub::RenderedPythonStub,
    host_checks: bool,
) -> Result<String, EmitError> {
    let ir = crate::backends::serialized_runtime_ir::python_package_ir(
        package,
        sig.map(|(_, replayed)| replayed),
    )
    .map_err(EmitError::internal)?;
    let ir_json = serde_json::to_string(&ir)
        .map_err(|e| EmitError::internal(format!("cannot encode Python IR: {e}")))?;

    let mut out = String::new();
    out.push_str("# Generated by Kio — do not edit by hand.\n");
    out.push_str(
        "# Import create and use help(create) to see the host requirements.\nimport json\n\n",
    );
    out.push_str(RUNTIME);
    if host_checks {
        let sites =
            super::super::boundary_facade::PreparedBoundaryCallableSites::collect(package, None)
                .map_err(|e| EmitError::internal(e.to_string()))?;
        let aliases = sites
            .public_aliases(package, None)
            .map_err(|e| EmitError::internal(e.to_string()))?;
        let rows = stub
            .row_views
            .iter()
            .map(|row| (row.path.join("."), &aliases[&row.name]))
            .collect();
        let plan = super::super::serialized_runtime_ir::host_check_plan(
            &sites,
            rows,
            super::stub::row_field_key,
        );
        out.push_str("\n_KIO_CHECKS = json.loads(");
        out.push_str(&python_chunked_string_literal(&plan));
        out.push_str(")\n");
        out.push_str(include_str!("host_checks.py"));
    }
    let return_paths = serde_json::to_string(&stub.return_paths)
        .map_err(|e| EmitError::internal(format!("cannot encode Python return paths: {e}")))?;
    out.push_str("\n_KIO_RETURN_PATHS = json.loads(");
    out.push_str(&python_chunked_string_literal(&return_paths));
    out.push_str(")\n");
    let host_paths = serde_json::to_string(&stub.host_paths)
        .map_err(|e| EmitError::internal(format!("cannot encode Python host paths: {e}")))?;
    out.push_str("_KIO_HOST_PATHS = json.loads(");
    out.push_str(&python_chunked_string_literal(&host_paths));
    out.push_str(")\n");
    let role_adapters = serde_json::to_string(&stub.role_adapters)
        .map_err(|e| EmitError::internal(format!("cannot encode Python role adapters: {e}")))?;
    out.push_str("_KIO_ROLE_ADAPTERS = json.loads(");
    out.push_str(&python_chunked_string_literal(&role_adapters));
    out.push_str(")\n");
    let row_views = serde_json::to_string(&stub.row_views)
        .map_err(|e| EmitError::internal(format!("cannot encode Python row views: {e}")))?;
    out.push_str("_KIO_ROW_VIEWS = json.loads(");
    out.push_str(&python_chunked_string_literal(&row_views));
    out.push_str(")\n");
    out.push_str("\n_KIO_DECLARATIONS = {}\n");
    for name in &stub.stage_bases {
        out.push_str(&format!(
            "_KIO_DECLARATIONS[{key}] = type({key}, (_KioTypeStage,), {{}})\n_KIO_DECLARATIONS[{source}] = _KIO_DECLARATIONS[{key}]\n",
            key=python_string_literal(name), source=python_string_literal(&format!("{name}Source")),
        ));
    }
    out.push_str("\n\n_KIO_IR = json.loads(");
    out.push_str(&python_chunked_string_literal(&ir_json));
    out.push_str(")\n");
    out.push_str("_KIO_PACKAGE = _CompiledPackage(_KIO_IR)\n\n");
    out.push_str("_KIO_PACKAGE.install_declarations(_KIO_DECLARATIONS)\n\n");
    for (alias, target) in &stub.public_aliases {
        out.push_str(&format!(
            "{alias} = _KIO_DECLARATIONS[{}]\n",
            python_string_literal(target)
        ));
    }
    out.push('\n');
    out.push_str(if stub.host_required {
        "def create(host):\n"
    } else {
        "def create(host=None):\n"
    });
    out.push_str(&stub.factory_doc);
    if host_checks {
        out.push_str("    return _CheckedRuntime(_KIO_PACKAGE, host).exports()\n\n");
    } else {
        out.push_str("    return _KIO_PACKAGE.create(host)\n\n");
    }
    for view in &stub.tuple_views {
        out.push_str(&format!(
            "def {}(value, /):\n{}    return tuple(_product_slots(value, {}))\n\n\
             def {}(fields, /):\n{}    return _from_tuple(fields, {})\n\n",
            view.read, view.read_doc, view.width, view.pack, view.pack_doc, view.width,
        ));
    }
    let exports = ["create", "KioApply1", "KioFn", "kio_lift_stage"]
        .into_iter()
        .chain(stub.public_aliases.keys().map(String::as_str))
        .chain(
            stub.tuple_views
                .iter()
                .flat_map(|view| [view.read.as_str(), view.pack.as_str()]),
        );
    super::write_public_exports(&mut out, exports);
    Ok(out)
}

fn python_string_literal(s: &str) -> String {
    let mut out = String::from("'");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn python_chunked_string_literal(s: &str) -> String {
    const CHUNK_CHARS: usize = 1000;
    let mut out = String::from("(\n");
    let mut chunk = String::new();
    for ch in s.chars() {
        chunk.push(ch);
        if chunk.chars().count() >= CHUNK_CHARS {
            out.push_str("    ");
            out.push_str(&python_string_literal(&chunk));
            out.push('\n');
            chunk.clear();
        }
    }
    if !chunk.is_empty() {
        out.push_str("    ");
        out.push_str(&python_string_literal(&chunk));
        out.push('\n');
    }
    out.push(')');
    out
}
