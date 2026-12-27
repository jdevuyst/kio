use super::*;

type Wrapper<'a> = (&'a str, &'a str, &'a str);
pub(in super::super) struct Node<'a>(BTreeMap<&'a str, Wrapper<'a>>);

impl<'a> Node<'a> {
    pub(in super::super) fn body(
        &self,
        name: &str,
        n: usize,
        q: usize,
    ) -> Result<(&'a str, usize)> {
        let (params, call, line) = self.0[name];
        let mut args = params.split(", ").collect::<Vec<_>>();
        require(
            args.len() == n && args.iter().collect::<BTreeSet<_>>().len() == n,
            "js parameters",
        )?;
        require(!args.contains(&"API"), "js shadowed module")?;
        let mut packed = args.pop().ok_or("empty JS arguments")?.to_string();
        for arg in args.into_iter().rev() {
            packed = format!("({{ _0: {arg}, _1: {packed} }})")
        }
        require(
            call == format!(
                "{}API.{name}{})({packed})",
                "(".repeat(q + 1),
                ").advance()".repeat(q)
            ),
            "js value wrapper",
        )?;
        let body = line
            .strip_prefix(&"__kioPoly(() => ".repeat(q))
            .and_then(|s| s.strip_suffix(&")".repeat(q)))
            .ok_or("js type stages")?;
        Ok((body, call.matches(".advance()").count()))
    }
}

// A shorthand property in the module and its public wrapper live in
// different scopes. Reject intervening statements and extra spreads.
pub(in super::super) fn node_factory<'a>(
    w: &Workspace<'_>,
    source: &'a str,
    names: &[String],
    structural: bool,
) -> Result<Node<'a>> {
    let mut start = r#"export function create(host) {
  if (host === undefined || host === null) host = {};
  const __host__ = Object.freeze({});
  const __kioNominals = __kioNominalContext([], new Map([]), __kioOpaqueIn, __kioOpaqueOut);
  const API = (() => {
"#
    .to_owned();
    if structural {
        let text = w.source("backends/js/emit.rs")?;
        let [helpers] = one(
            &text,
            r"(?s)fn render_js_structural_helpers\(\) -> &'static str \{\n(.*?)\n\}",
        )?;
        let encoded = Regex::new(r"\\\n +")?.replace_all(helpers.trim(), "");
        let helpers: String = serde_json::from_str(&encoded)?;
        start = once(
            &start,
            "  const __kioNominals",
            &format!("{helpers}  const __kioNominals"),
        )?;
    }
    require(
        source.matches("export function create(").count() == 1,
        "js factory",
    )?;
    let (_, rest) = source.split_once(&start).ok_or("js factory")?;
    let (module, rest) = rest.split_once("\n  })();\n").ok_or("js module")?;
    let (definitions, returned) = module.rsplit_once('\n').ok_or("js module")?;
    let [record] = one(returned, r"^  return \{ (choose\d*(?:, choose\d*)*) \};$")?;
    same_names(record.split(", "), names, "js module")?;
    let mut bodies = BTreeMap::new();
    for line in definitions.lines().filter(|s| !s.is_empty()) {
        let [key, value] = one(line, r"^  const (choose\d*) = (.*);$")?;
        require(bodies.insert(key, value).is_none(), "js definition")?;
    }
    same_names(bodies.keys().copied(), names, "js definitions")?;
    let lines = rest.lines().collect::<Vec<_>>();
    let [
        methods @ ..,
        public,
        "  Object.setPrototypeOf(__export_record__, null);",
        "  return __export_record__;",
        "}",
    ] = lines.as_slice()
    else {
        return Err("js return".into());
    };
    let mut wrappers = BTreeMap::new();
    for line in methods {
        let [name, args, call] = one(
            line,
            r"^  function (__export_fn_\d+)\((\w+(?:, \w+)*)\) \{ return (.*); \}$",
        )
        .map_err(|_| "js wrapper")?;
        require(wrappers.insert(name, (args, call)).is_none(), "js wrapper")?;
    }
    let [fields] = one(public, r"^  const __export_record__ = \{api: \{(.*)\}\};$")
        .map_err(|_| "js properties")?;
    let mut exports = BTreeMap::new();
    for field in fields.split(", ") {
        let [key, wrapper] =
            one(field, r"^(choose\d*): (__export_fn_\d+)$").map_err(|_| "js properties")?;
        let (args, call) = wrappers.remove(wrapper).ok_or("js properties")?;
        let body = *bodies.get(key).ok_or("js properties")?;
        require(
            exports.insert(key, (args, call, body)).is_none(),
            "js properties",
        )?;
    }
    require(wrappers.is_empty(), "js properties")?;
    same_names(exports.keys().copied(), names, "js properties")?;
    Ok(Node(exports))
}

pub(super) fn entry<'a>(
    w: &Workspace<'_>,
    files: &'a Files,
    host: &str,
    names: &[String],
    structural: bool,
) -> Result<(Node<'a>, &'a str)> {
    let manifest: Value = serde_json::from_str(files.get(&format!("{host}/package.json")))?;
    require(
        manifest["name"] == "probe" && manifest["type"] == "module",
        host,
    )?;
    let exports = &manifest["exports"];
    let decl = if host == "ts" {
        require(
            exports == &json!({"types":"./probe.d.ts","import":"./probe.js"})
                && manifest["types"] == exports["types"],
            "ts entry",
        )?;
        let text = files.get("ts/probe.d.ts");
        construction(
            text,
            "ts create",
            &[
                &["export {};"],
                &["export interface ProbeHostTypes {}"],
                &["type __ProbeIsAny<T> = 0 extends (1 & T) ? true : false;"],
                &["type __ProbeIsNever<T> = [T] extends [never] ? true : false;"],
                &[
                    "type __ProbeBindingErrors<B extends ProbeHostTypes> = never;",
                    "type __ProbeErrors<B extends ProbeHostTypes> = __ProbeIsAny<B> extends true",
                    r#"? ProbeTypeError<"host-type bindings cannot be any">"#,
                    ": __ProbeIsNever<B> extends true",
                    r#"? ProbeTypeError<"host-type bindings must be selected">"#,
                    ": __ProbeBindingErrors<B>;",
                ],
                &[
                    "export function create<__KioBindings extends ProbeHostTypes = ProbeHostTypes>(",
                    "...args: [__KioBindings] extends [never]",
                    r#"? [error: ProbeTypeError<"host-type bindings must be selected">]"#,
                    ": __ProbeErrors<__KioBindings> extends never",
                    "? []",
                    ": [error: __ProbeErrors<__KioBindings>]",
                    "): Probe<__KioBindings>;",
                ],
                &[
                    "type __ProbeCheckedHandle<B extends ProbeHostTypes> =",
                    "__ProbeErrors<B> extends never ? __ProbeHandle<B> : __ProbeErrors<B>;",
                    "export type Probe<B extends ProbeHostTypes = ProbeHostTypes> = {",
                    "[Key in keyof __ProbeCheckedHandle<B>]: __ProbeCheckedHandle<B>[Key];",
                    "};",
                ],
            ],
        )?;
        let [decl] = one(
            text,
            r"^interface __ProbeHandle<.*\n  api: \{\n((?:    .*\n)+)  \};\n\}",
        )?;
        decl
    } else {
        require(exports == "./probe.js", "js entry")?;
        ""
    };
    let source = files.get(&format!("{host}/probe.js"));
    one::<0>(
        source,
        r"^function __kioPoly\(advance\) \{\n  return \{ advance \};\n\}$",
    )?;
    Ok((node_factory(w, source, names, structural)?, decl))
}
