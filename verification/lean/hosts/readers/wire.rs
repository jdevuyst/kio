//! Validate the connection between published declarations, plans and bodies.
use super::*;

pub(in super::super) struct Serialized {
    pub functions: BTreeMap<String, Value>,
    pub plans: Vec<Value>,
    pub paths: Value,
    by_name: BTreeMap<String, usize>,
}

impl Serialized {
    fn new(ir: &Value, plans: Vec<Value>, paths: Value) -> Result<Self> {
        let mut functions = BTreeMap::new();
        let mut by_name = BTreeMap::new();
        let [module] = array(&ir["modules"])? else {
            return Err("expected one module".into());
        };
        require(
            ir["bridged"] == json!(["api"]) && module["key"] == "api",
            "unexpected bridge",
        )?;
        for item in array(&module["module"]["items"])? {
            let f = &item["FnDef"];
            let name = f["name"].as_str().ok_or("missing function name")?;
            require(f["vis"] == "Public", "non-public probe")?;
            require(
                functions.insert(name.to_owned(), f.clone()).is_none(),
                "duplicate function",
            )?;
            if let Some(index) = f.get("value_plan").filter(|_| paths.is_null()) {
                by_name.insert(name.to_owned(), number(index)?);
            }
        }
        Ok(Self {
            functions,
            plans,
            paths,
            by_name,
        })
    }

    pub(in super::super) fn plan(&self, name: &str, width: usize, q: usize) -> Result<Plan<'_>> {
        Plan::new(
            self.plans
                .get(
                    *self
                        .by_name
                        .get(name)
                        .ok_or("missing serialized value plan")?,
                )
                .ok_or("value plan index out of range")?,
            width,
            q,
        )
    }
}

pub(in super::super) fn array(value: &Value) -> Result<&[Value]> {
    Ok(value.as_array().ok_or("expected an array")?.as_slice())
}

pub(in super::super) fn number(v: &Value) -> Result<usize> {
    Ok(usize::try_from(
        v.as_u64().ok_or("expected an unsigned index")?,
    )?)
}

pub(in super::super) struct Plan<'a> {
    uses: &'a [Value],
    pub result: &'a Value,
    pub args: Vec<&'a Value>,
}

fn at<'a>(uses: &'a [Value], index: &Value) -> Result<&'a Value> {
    uses.get(number(index)?)
        .ok_or_else(|| "bad node reference".into())
}
impl<'a> Plan<'a> {
    pub(in super::super) fn node(&self, index: &Value) -> Result<&'a Value> {
        at(self.uses, index)
    }

    // Java represents the input slots as a right-associated product.
    fn new(plan: &'a Value, width: usize, q: usize) -> Result<Self> {
        let uses = array(&plan["uses"])?;
        let mut f = at(uses, &plan["root"])?;
        for i in 0..q {
            require(
                f["kind"] == "forall" && f["binder"] == i,
                "wrong type binder",
            )?;
            f = at(uses, &f["result"])?;
        }
        require(f["kind"] == "function", "expected function")?;
        let args = if let Some(slots) = f.get("slots") {
            array(slots)?.iter().collect()
        } else {
            let mut args = Vec::new();
            let mut tail = &f["domain"];
            for _ in 1..width {
                let pair = at(uses, tail)?;
                require(pair["kind"] == "product", "expected product")?;
                args.push(&pair["left"]);
                tail = &pair["right"];
            }
            args.push(tail);
            args
        };
        require(args.len() == width, "plan argument count")?;
        Ok(Self {
            uses,
            result: &f["result"],
            args,
        })
    }
}

fn python_ir(ir: &Value, paths: &Value) -> Result<Serialized> {
    let mut api = Serialized::new(ir, Vec::new(), paths.clone())?;
    for site in array(&ir["boundary"]["sites"])? {
        let owner = &site["owner"];
        let name = owner["name"].as_str().ok_or("missing site name")?;
        require(
            site["module"] == json!(["api"]) && owner["kind"] == "exported_function",
            "python site owner",
        )?;
        let key: Value = serde_json::from_str(site["key"].as_str().ok_or("site key")?)?;
        require(
            key == json!([["api"], ["export", name]])
                && api
                    .by_name
                    .insert(name.to_owned(), api.plans.len())
                    .is_none(),
            "python export key",
        )?;
        let head = array(&site["execution"]["head"])?;
        let signature = array(&site["callable"]["head"])?;
        require(
            !head.is_empty()
                && head
                    .iter()
                    .map(|s| &s["kind"])
                    .eq(signature.iter().map(|s| &s["kind"])),
            "python head",
        )?;
        let layout = &head.last().unwrap()["layout"];
        let params = array(&layout["source_params"])?;
        require(
            layout["source_param_count"] == params.len()
                && layout["facade_slot_count"] == params.len()
                && params.iter().enumerate().all(|(i, p)| {
                    p["adapter"] == "identity" && p["start"] == i && p["end"] == i + 1
                }),
            "python argument order",
        )?;
        let facade = &site["callable"]["facade"];
        let q = signature.len() - 1;
        let plan = Plan::new(facade, params.len(), q)?;
        let mut expected = (0..q)
            .map(|i| json!({"kind":"type","binder":i}))
            .collect::<Vec<_>>();
        expected.push(json!({"kind":"value","slots":plan.args}));
        require(
            layout["body_abi_arity"] == params.len()
                && signature == expected
                && site["callable"]["returned"] == *plan.result,
            "python plan handoff",
        )?;
        api.plans.push(facade.clone());
    }
    Ok(api)
}

pub(super) fn python_entry<'a>(
    w: &Workspace<'_>,
    files: &'a Files,
    names: &[String],
) -> Result<(Serialized, &'a str)> {
    let config = files.get("python/pyproject.toml");
    one::<0>(
        config,
        r#"^\[tool\.setuptools\]\npackage-dir = \{"" = "src"\}\npackages = \["probe"\]$"#,
    )?;
    one::<0>(
        config,
        r#"^\[tool\.setuptools\.package-data\]\n"probe" = \["\*\.pyi", "py\.typed"\]$"#,
    )?;
    let entry = files.get("python/src/probe/__init__.pyi");
    require(
        one(entry, r"^from \.(\w+) import \*$")? == ["_kio_stub_0000"],
        "python import",
    )?;
    let stub = files.get("python/src/probe/_kio_stub_0000.pyi");
    let runtime = files.get("python/src/probe/__init__.py");
    let mut exported = Vec::new();
    for (text, expected) in [
        (entry, &["create", "Probe"][..]),
        (stub, &["create", "Probe"]),
        (runtime, &["create"]),
    ] {
        let [public] = one(text, r"^__all__ = (\[\n(?:    .*\n)+\])$")?;
        exported.push((public, expected));
    }
    construction(
        stub,
        "python create",
        &[&[
            "def create(host: ProbeHost | None = None) -> Probe:",
            r#""Call create() to get the package. No host functions are required.""#,
            "...",
        ]],
    )?;
    one::<0>(stub, r"^class Probe:\n    api: _Probe_api$")?;
    let [api] = one(stub, r"^class _Probe_api:\n((?:    .*\n)+)")?;
    methods(api, r"^    def (\w+)\(", names, "python")?;
    one::<0>(
        runtime,
        r#"^def create\(host=None\):\n    "Call create\(\) to get the package\. No host functions are required\."\n    return _KIO_PACKAGE.create\(host\)$"#,
    )?;
    let interpreter = w.source("backends/python/runtime.py")?;
    let (header, body) = runtime
        .split_once(interpreter.trim())
        .ok_or("python interpreter")?;
    let result = python(
        w,
        "package",
        &serde_json::to_string(&(header, body, exported))?,
    )?;
    if let Some(reason) = result["error"].as_str() {
        return Err(reason.to_string().into());
    }
    let api = python_ir(&result["ir"], &result["paths"])?;
    same_names(
        api.functions.keys().map(String::as_str),
        names,
        "python definitions",
    )?;
    same_names(
        api.by_name.keys().map(String::as_str),
        names,
        "python sites",
    )?;
    same_names(
        api.paths
            .as_object()
            .ok_or("python paths")?
            .keys()
            .map(String::as_str),
        &names.iter().map(|n| format!("api.{n}")).collect::<Vec<_>>(),
        "python paths",
    )?;
    Ok((api, stub))
}

pub(in super::super) fn java_ir(
    w: &Workspace<'_>,
    text: &str,
    runtime: &str,
) -> Result<Serialized> {
    let template = w.source("backends/java/runtime.java")?;
    construction(
        runtime,
        "java boundary index",
        &[&[
            "static <T> T boundaryValue(Object value) {",
            r#"@SuppressWarnings("unchecked")"#,
            "T indexed = (T) value;",
            "return indexed;",
            "}",
        ]],
    )?;
    let interpreter = Regex::new(r"@kio\((\w+)\)")?.replace_all(template.trim_end(), "$1");
    let loader = "  static KioObject createPackage(String irJson, Object host) {\n    return new CompiledPackage(Json.parseObject(irJson)).create(host);\n  }";
    require(
        runtime
            .trim_end()
            .ends_with(&format!("{loader}\n\n{interpreter}\n\n}}")),
        "java interpreter",
    )?;
    let [builder] = one(
        text,
        concat!(
            r"^  private static final java\.lang\.String KIO_IR_JSON = buildKioIrJson\(\);\n\n",
            r"  private static java\.lang\.String buildKioIrJson\(\) \{\n",
            r"    var out = new java\.lang\.StringBuilder\(\d+\);\n",
            r"((?:    out\.append\(.+\);\n)+)",
            r"    return out\.toString\(\);\n  \}$"
        ),
    )
    .map_err(|_| "java IR builder")?;
    let mut chunks = String::new();
    for line in builder.lines() {
        let [part] = one(line, r#"^    out\.append\((".+")\);$"#)?;
        chunks.push_str(&serde_json::from_str::<String>(part)?);
    }
    for (args, host) in [
        ("ProbeHost host", "__hostRecord(host)"),
        ("", "new KioRuntime.KioObject()"),
    ] {
        let factory = format!(
            "Probe create({args}) {{\n    return new Probe(KioRuntime.createPackage(KIO_IR_JSON, {host}));\n  }}"
        );
        one::<0>(text, &format!("^  public static +{}$", escape(&factory)))
            .map_err(|_| "java package handoff")?;
    }
    let ir: Value = serde_json::from_str(&chunks)?;
    Serialized::new(&ir, array(&ir["value_plans"])?.to_vec(), Value::Null)
}
