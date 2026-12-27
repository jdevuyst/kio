use super::*;

pub(super) fn check(w: &Workspace<'_>) -> Result {
    let code = definitions(
        &w.source("backends/boolean.rs")?,
        &[
            "pub(crate) enum NativeBoolean",
            "pub(crate) fn native_boolean",
            "fn same_bound_value(",
        ],
    )?;
    w.compare("boolean", "boolean", "classifier.rs", &code, &[])?;
    let swift = w.source("backends/swift/rows.rs")?;
    let code = constant(&swift, "const FIELD_SCOPE:")?
        + "#[derive(Clone, Copy, Eq, PartialEq)]\n"
        + &definitions(
            &swift,
            &["struct Location {", "impl Location {", "fn tail_suffix("],
        )?
        + "#[derive(Clone)]\n"
        + &definition(
            &w.source("backends/boundary_facade.rs")?,
            "pub enum SemanticKey {",
        )?
        + "impl Field {\n"
        + &methods(
            &swift,
            &[
                "fn has_projection(&self)",
                "fn claim(&self, path: Location)",
            ],
        )?
        + "}\n"
        + &definition(&swift, "fn fields_can_overlap(")?;
    w.compare("receivers", "receivers", "getter.rs", &code, &[])?;
    let hs = w.source("backends/haskell/native.rs")?;
    let effects = method(&hs, "fn compute_effects(&mut self)")?;
    let start = split(&effects, "let mut effectful: BTreeSet<String> = direct")?
        .0
        .len();
    let code = "#[derive(Clone, Copy, PartialEq, Eq)]\n".to_owned()
        + &definition(&hs, "enum Effect {")?
        + "impl Context { fn fill(&mut self, direct: HashMap<String,bool>, callees: HashMap<String,BTreeSet<String>>) {\n"
        + &effects[start..]
        + "}\n"
        + &definition(&hs, "fn propagate_exact_constraints(")?;
    w.compare("propagation", "propagation", "closure.rs", &code, &[])?;
    let public = w.source("backends/public_names.rs")?;
    allocation(w, &public)?;
    spelling(w, &public)?;
    bounded(w)?;
    carriers(w)?;
    strings(w)
}

fn strings(w: &Workspace<'_>) -> Result {
    let mut code = String::new();
    for (file, signature) in [
        ("go/emit.rs", "fn go_string_lit("),
        ("haskell/native.rs", "fn haskell_string_lit("),
        ("java/emit.rs", "fn escape_java("),
        ("java/emit.rs", "fn java_string_literal("),
        ("java/emit.rs", "fn java_chunked_string_builder("),
        ("js/emit.rs", "fn push_js_escaped("),
        ("python/emit.rs", "fn python_string_literal("),
        ("python/emit.rs", "fn python_chunked_string_literal("),
        ("rust/emit.rs", "fn rust_str_borrowed("),
        ("swift/emit.rs", "pub(crate) fn swift_string_lit("),
    ] {
        code += &definition(&w.source(&format!("backends/{file}"))?, signature)?;
    }
    w.compare("strings", "", "encode.rs", &code, &["-O"])
}

fn allocation(w: &Workspace<'_>, src: &str) -> Result {
    let claims = "#[derive(Clone, Eq, PartialEq)]\n".to_owned()
        + &definitions(
            src,
            &[
                "pub(crate) struct PublicNameClaim {",
                "pub(crate) struct PublicNameDelta {",
            ],
        )?;
    let replay = definitions(
        src,
        &[
            "pub(crate) fn allocate_public_names_by_claim(",
            "fn allocate_generation(",
            "fn allocate_public_name_epoch_overlapping<'a>(",
        ],
    )?;
    let history = "#[derive(Default)]\n".to_owned()
        + &definitions(
            src,
            &[
                "pub(crate) struct PublicNameHistory {",
                "impl PublicNameHistory {",
            ],
        )?;
    w.compare(
        "allocation",
        "allocations",
        "allocator.rs",
        &format!("{claims}{replay}"),
        &[],
    )?;
    w.compare(
        "recorded",
        "recorded",
        "allocator.rs",
        &format!("{claims}{history}{replay}"),
        &[],
    )
}

fn spelling(w: &Workspace<'_>, public: &str) -> Result {
    let facade = w.source("backends/boundary_facade.rs")?;
    let nominal = definition(&facade, "impl QualifiedTypeName {")?;
    let code = "#[derive(Clone, Copy, PartialEq)]\n".to_owned()
        + &definitions(
            &w.source("naming.rs")?,
            &[
                "pub(crate) enum NameRole",
                "pub(crate) enum NameViolation",
                "fn validate_shape(",
                "pub(crate) fn validate_user_name(",
            ],
        )?
        + &definitions(
            public,
            &[
                "pub(crate) fn host_name_core(",
                "pub(crate) fn encode_source_identity(",
                "pub(crate) fn encode_host_identity(",
                "pub(crate) fn host_module_key(",
            ],
        )?
        + &definition(&facade, "pub struct QualifiedTypeName {")?
        + "impl QualifiedTypeName {\n"
        + &methods(
            &nominal,
            &["pub fn new(", "pub fn module_segments(", "pub fn name("],
        )?
        + "}\nmod backends { pub mod public_names { pub(crate) use crate::host_name_core; } }\n"
        + &definition(
            &w.source("backends/serialized_runtime_ir.rs")?,
            "pub(crate) fn exact_nominal_identity_frame(",
        )?;
    w.compare("spelling", "spelling", "names.rs", &code, &[])
}

fn bounded(w: &Workspace<'_>) -> Result {
    let skin = w.source("backends/skin.rs")?;
    let hs = w.source("backends/haskell/path_plan.rs")?;
    let code = "mod backends { pub mod skin {\n".to_owned()
        + &constant(&skin, "pub(crate) const NATIVE_ASCII_COMPONENT_MAX:")?
        + &definitions(
            &skin,
            &[
                "pub(crate) fn native_ascii_component_fits(",
                "pub(crate) fn bounded_stem_ordinal(",
            ],
        )?
        + "} }\nmod java {\n"
        + &definition(
            &w.source("backends/java/naming.rs")?,
            "pub(super) fn class_name_fallback(",
        )?
        + "}\n"
        + &definition(
            &w.source("backends/java/emit.rs")?,
            "fn java_owner_fallback(",
        )?
        + section(
            &hs,
            "const MODULE_FILE_SUFFIXES:",
            "fn module_filename_overhead(",
        )?
        + &definitions(
            &hs,
            &["fn module_filename_overhead(", "fn module_leaf_fits("],
        )?;
    w.compare("bounded", "bounded", "leaves.rs", &code, &[])
}

fn carriers(w: &Workspace<'_>) -> Result {
    let plan = w.source("backends/value_plan.rs")?;
    let rank = w.source("backends/rust/rank_n.rs")?;
    let mut code = definitions(
        &plan,
        &[
            "pub(crate) fn canonical_stage_symbol(",
            "fn write_kind_identity(",
        ],
    )?;
    for item in [
        "enum ValueCapture",
        "struct ValueStageShape",
        "enum ValueUse",
        "struct ValuePlan",
    ] {
        code += "#[derive(Clone, Debug, Eq, PartialEq)]\n";
        code += &definition(&plan, &format!("pub(crate) {item} {{"))?;
    }
    code = code
        + "impl ValuePlan {\n"
        + &methods(
            &plan,
            &[
                "pub(crate) fn stage_shape<E>(",
                "pub(crate) fn kind<E>(",
                "pub(crate) fn free_binders(",
                "pub(crate) fn identity(",
                "pub(crate) fn use_at(",
                "pub(crate) fn binder(",
                "fn push(",
            ],
        )?
        + "}\nmod rust_stage {\n#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n"
        + &definition(&rank, "enum Kind {")?
        + "#[derive(Clone)]\n"
        + &definitions(&rank, &["enum Marker {", "impl Marker {"])?
        + "#[derive(Clone, Debug, Eq, PartialEq)]\n"
        + &definition(&rank, "pub(super) struct Family {")?
        + "impl Builder<'_> {\n"
        + &method(&rank, "fn marker(")?
        + "}\n"
        + &w.harness("rust_stage.rs")?
        + "}\n";
    w.compare("carriers", "carriers", "planner.rs", &code, &[])
}
