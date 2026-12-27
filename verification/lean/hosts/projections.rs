//! Observe public projections independently of the expected source slots.
//! A different implementation can retain exactly the same public type.
use super::{readers::*, *};
use fancy_regex::{Regex, escape};

type Declaration = Vec<usize>;
#[derive(Debug, PartialEq, Eq)]
struct Observation {
    slot: usize,
    stages: usize,
    declaration: Declaration,
}

fn slot(names: &[&str], used: &str, width: usize) -> Result<usize> {
    require(
        names.len() == width && names.iter().collect::<BTreeSet<_>>().len() == width,
        format!("expected {width} distinct parameters for {used}, found {names:?}"),
    )?;
    names
        .iter()
        .position(|&n| n == used)
        .ok_or_else(|| format!("unknown selected argument {used}").into())
}

fn positions(names: &[&str], ret: &str, args: &[&str]) -> Result<Declaration> {
    let formals = names.iter().collect::<BTreeSet<_>>();
    require(
        formals.len() == names.len() && formals == args.iter().collect::<BTreeSet<_>>(),
        "type parameter mismatch",
    )?;
    std::iter::once(ret)
        .chain(args.iter().copied())
        .map(|key| slot(names, key, names.len()))
        .collect()
}

fn parameters<'a>(text: &'a str, sep: &str) -> Result<(Vec<&'a str>, Vec<&'a str>)> {
    text.split(", ")
        .map(|pair| split(pair, sep))
        .collect::<Result<Vec<_>>>()
        .map(|v| v.into_iter().unzip())
}

fn javascript(node: &Node<'_>, name: &str, n: usize, q: usize) -> Result<Observation> {
    let (body, stages) = node.body(name, n, q)?;
    let [bindings, used] = one(body, r"^\(__kioDomain => \{ (.*)return (\w+); \}\)$")?;
    let variables = groups(bindings, r"const (\w+) =")?
        .into_iter()
        .map(|[v]| v)
        .collect::<Vec<_>>();
    let (last, first) = variables.split_last().ok_or("empty js projection")?;
    let mut expected = String::new();
    for v in first {
        expected += &format!("const {v} = __kioDomain._0; __kioDomain = __kioDomain._1; ")
    }
    expected += &format!("const {last} = __kioDomain; ");
    require(
        bindings == expected && !variables.contains(&"__kioDomain"),
        "js projected bindings",
    )?;
    Ok(Observation {
        slot: slot(&variables, used, n)?,
        stages,
        declaration: vec![],
    })
}

fn typescript(text: &str, name: &str) -> Result<Declaration> {
    let [types, args, ret] = one(
        text,
        &format!(r"^    {name}: <([^>]+)>\(([^)]*)\) => (\w+);$"),
    )?;
    positions(
        &types.split(", ").collect::<Vec<_>>(),
        ret,
        &parameters(args, ": ")?.1,
    )
}

fn bound(f: &Value, n: usize, q: usize, declaration: Declaration) -> Result<Observation> {
    let sig = &f["sig"];
    let (body, stages) = array(&sig["stages"])?
        .split_last()
        .ok_or("serialized stages")?;
    require(
        stages == vec![json!({"kind":"type"}); q] && body["kind"] == "value",
        "serialized stages",
    )?;
    let values = array(&sig["params"])?
        .iter()
        .filter_map(|v| v.get("Value"))
        .collect::<Vec<_>>();
    let names = values
        .iter()
        .map(|v| v["name"].as_str().ok_or("unnamed parameter"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    require(
        body["params"] == json!(names) && declaration.len() == values.len() + 1,
        "serialized parameters",
    )?;
    let name = f["name"].as_str().ok_or("unnamed function")?;
    for (ty, i) in std::iter::once(&f["ret"])
        .chain(values.iter().map(|v| &v["ty"]))
        .zip(&declaration)
    {
        require(
            ty["TypeVar"]["id"] == format!("fn:api:{name}\0{i}"),
            "serialized binder",
        )?;
    }
    let used = f["body"]["LowBoundRef"]["name"]
        .as_str()
        .ok_or("expected bound reference")?;
    Ok(Observation {
        slot: slot(&names, used, n)?,
        stages: stages.len(),
        declaration,
    })
}

fn read_plan(p: Plan<'_>) -> Result<Declaration> {
    std::iter::once(p.result)
        .chain(p.args.iter().copied())
        .map(|index| {
            let var = p.node(index)?;
            require(var["kind"] == "bound", "expected bound type")?;
            number(&var["binder"])
        })
        .collect()
}

fn python_decl(stub: &str, name: &str) -> Result<Declaration> {
    let [args, ret] = one(stub, &format!(r"def {name}\(self, (.*), /\) -> (\w+):"))?;
    let (_, params) = parameters(args, ": ")?;
    let names = params
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    for (letter, var) in "ABCD".chars().zip(&names) {
        require(
            Regex::new(&format!("^_{letter}(_[0-9]+)?$"))?.is_match(var)?
                && stub.contains(&format!("{var} = __kio_typing__.TypeVar('{var}')")),
            "python parameter",
        )?;
    }
    positions(&names, ret, &params)
}

fn java_decl(text: &str, name: &str) -> Result<Declaration> {
    let [keys, ret, args, index, call] = one(
        text,
        &format!(
            r"public <([^>]+)> (\w+) {name}\(([^)]*)\) \{{\s+return KioRuntime\.<(\w+)>boundaryValue\(__fn_{name}\.call\(([^)]*)\)\);"
        ),
    )?;
    let (types, names) = parameters(args, " ")?;
    require(
        ret == index
            && names == call.split(", ").collect::<Vec<_>>()
            && text.contains(&format!(
                r#"__fn_{name} = (KioRuntime.KioFn) __node.get("{name}");"#
            )),
        name,
    )?;
    positions(&keys.split(", ").collect::<Vec<_>>(), ret, &types)
}

fn rust(text: &str, shared: bool, name: &str, n: usize) -> Result<Observation> {
    let [formals, args, ret, call] = one(
        text,
        &format!(
            r"pub fn {name}<(.*)>\(&self, (.*)\) -> (\w+) \{{\n +let __kio_pkg = crate::__kio_from_shared\(self\.__host\.clone\(\)\);\n(.*)$"
        ),
    )?;
    let types = groups(formals, r"(\w+): crate::shapes::KioType\b")?
        .into_iter()
        .map(|[t]| t)
        .collect::<Vec<_>>();
    let reps = groups(formals, r"(\w+): crate::shapes::KioRepresentation<(\w+)>")?
        .into_iter()
        .map(|[key, value]| (key, value))
        .collect::<BTreeMap<_, _>>();
    let (names, params) = parameters(args, ": ")?;
    require(
        !types.is_empty()
            && reps.len() == types.len()
            && reps.contains_key(ret)
            && params.iter().all(|v| reps.contains_key(v)),
        name,
    )?;
    let raw = rust_carrier(shared, "::std::any::Any");
    let closure = |arity| {
        rust_carrier(
            shared,
            &format!(
                "::std::ops::Fn({}) -> {raw}",
                vec![raw.as_str(); arity].join(", ")
            ),
        )
    };
    let mut carriers = vec![closure(0); types.len() - 1];
    let mut current = format!("__kio_pkg.__mod_api_{name}()");
    for carrier in &carriers {
        current = format!("(crate::__kio_runtime::from_any::<{carrier}>({current}))()")
    }
    carriers.push(closure(n));
    require(
        call.matches("crate::__kio_runtime::from_any::<").count() == types.len(),
        "rust type stages",
    )?;
    let rep = "crate::shapes::__kio_type_private::Representation";
    let given = names
        .iter()
        .zip(&params)
        .map(|(p, t)| format!("<{t} as {rep}<{}>>::into_stored({p}).into_raw()", reps[t]))
        .collect::<Vec<_>>()
        .join(", ");
    require(
        call.trim()
            == format!(
                "<{ret} as {rep}<{}>>::unpack_value(crate::shapes::KioStoredValue::from_raw((crate::__kio_runtime::from_any::<{}>({current}))({given})).assume_type())",
                reps[ret],
                carriers.last().unwrap()
            ),
        "rust carrier recovery",
    )?;
    let [line] = one(text, &format!(r"fn __mod_api_{name}\(&self\).*\n(.*)$"))?;
    let [args, used] = one(line, r"move \|([^|]+)\| -> [^{}]+ \{ (\w+)\.clone\(\) \}")?;
    let stages = 1 + line.matches("move || -> ").count();
    require(stages == types.len(), "rust type closures")?;
    require(
        groups(line, r"let __f: (.*?) = ")?
            .into_iter()
            .map(|[c]| c)
            .eq(carriers),
        "rust carrier storage",
    )?;
    let erase = " }); crate::__kio_runtime::as_any(__f) }".repeat(types.len());
    require(
        line.ends_with(&format!("{{ {used}.clone(){erase} }}")),
        "rust carrier return",
    )?;
    let declaration = positions(
        &types,
        reps[ret],
        &params.iter().map(|t| reps[t]).collect::<Vec<_>>(),
    )?;
    // A projection names its selected input and discards the others.
    // Each wildcard still occupies one slot, but cannot bind the result.
    let (bindings, carriers) = parameters(args, ": ")?;
    require(
        carriers == vec![raw.as_str(); n]
            && used != "_"
            && bindings.iter().filter(|&&b| b != "_").count() == 1,
        "rust projection parameters",
    )?;
    let slot = bindings
        .iter()
        .position(|&b| b == used)
        .ok_or("rust projection result")?;
    Ok(Observation {
        slot,
        stages,
        declaration,
    })
}

fn swift_projection<'a>(text: &'a str, name: &str) -> Result<&'a str> {
    let [body] = one(
        text,
        &format!(r"^\tfunc __kio_mod_api_{name}\(\) -> Any \{{\n\t\t(.*)\n\t\}}$"),
    )
    .map_err(|_| "swift projection method")?;
    Ok(body)
}

fn swift(api: &str, text: &str, name: &str, n: usize) -> Result<Observation> {
    let [formals, args, ret] = one(
        api,
        &format!(r"^\t\tpublic func {name}<(.+)>\((.+)\) -> (\w+) \{{$"),
    )?;
    let call = swift_call(api, text, name, formals, args, ret)?;
    let args = args.replace("_ ", "");
    let (names, params) = parameters(&args, ": ")?;
    let types = formals.split(", ").collect::<Vec<_>>();
    let native = types
        .iter()
        .map(|t| (format!("__KioNativeWitness<{t}>()"), Witness::leaf(t)))
        .collect();
    let [recipe] = one(
        call,
        r"^\s*return __kioChecked\(__kioChecked\((.*), as: \(any __KioFunctionWitness\)\.self\)\.invoke\(",
    )?;
    let leaves = params.iter().map(|t| Witness::leaf(t)).collect::<Vec<_>>();
    swift_arrow(
        recipe,
        &native,
        &leaves,
        Witness::leaf(ret),
        "swift invocation witness",
    )?;
    let mut current = format!("self.__kio_mod_api_{name}()");
    for t in &types {
        current = format!("__kioAdvance({current}, __KioNativeWitness<{t}>())")
    }
    require(
        call.contains(&format!(".invoke({current}, __kioProduct(")),
        "swift type stages",
    )?;
    let args = names
        .iter()
        .zip(&params)
        .map(|(v, t)| format!("(({v} as {t}) as Any)"))
        .collect::<Vec<_>>()
        .join(", ");
    let witnesses = params
        .iter()
        .map(|t| format!("__KioNativeWitness<{t}>()"))
        .collect::<Vec<_>>()
        .join(", ");
    require(
        call.ends_with(&format!(
            ".invoke({current}, __kioProduct([{args}], [{witnesses}])), as: ({ret}).self)"
        )),
        "swift product witnesses",
    )?;
    let line = swift_projection(text, name)?;
    let stages = groups(
        line,
        r"Self\.(__kioRecipe_api_\d+)\(([^)]*)\), as: \(any __Kio(Forall|Function)Witness\)\.self\)\.construct \{ (\w+) in",
    )?;
    require(
        stages
            .iter()
            .map(|s: &[&str; 4]| s[2])
            .eq(std::iter::repeat_n("Forall", types.len()).chain(["Function"])),
        "swift type closures",
    )?;
    let mut binders = Vec::new();
    let mut expected = String::new();
    for &[recipe, captures, kind, binder] in &stages {
        expected.push_str(&format!(
            "return __kioChecked(Self.{recipe}({captures}), as: (any __Kio{kind}Witness).self).construct {{ {binder} in "
        ));
        require(
            captures == binders.join(", ") && !binders.contains(&binder),
            "swift captures",
        )?;
        binders.push(binder);
    }
    let definition = stages.last().unwrap()[0];
    let [inputs, body] = one(
        text,
        &format!(
            r"private static func {definition}\(([^)]*)\) -> any __KioTypeWitness \{{ return (.*) \}}$"
        ),
    )?;
    let inputs = inputs.replace("_ ", "");
    let (bind, kinds) = parameters(&inputs, ": ")?;
    require(
        kinds == vec!["any __KioTypeWitness"; types.len()]
            && bind.iter().collect::<BTreeSet<_>>().len() == types.len(),
        "swift recipe parameters",
    )?;
    let captured = bind
        .iter()
        .zip(&types)
        .map(|(key, t)| (key.to_string(), Witness::leaf(t)))
        .collect();
    swift_arrow(
        body,
        &captured,
        &leaves,
        Witness::leaf(ret),
        "swift construction witness",
    )?;
    let [domain] = one(line, r"__KioFunctionWitness\).self\).construct \{ (\w+) in")?;
    let [slots, source, width] = one(line, r"let (\w+) = kioProductSlots\((\w+), (\d+)\);")?;
    require(
        source == domain && decimal(width)? == n && slots == format!("{domain}_slots"),
        "swift domain split",
    )?;
    expected.push_str(&format!("let {slots} = kioProductSlots({domain}, {n}); "));
    let bindings = groups(line, r"let (\w+): Any = (\w+)\[(\d+)\];")?;
    let mut locals = Vec::new();
    for (i, [local, v, index]) in bindings.into_iter().enumerate() {
        require(
            v == slots && decimal(index)? == i && local != slots,
            "swift binding",
        )?;
        expected.push_str(&format!("let {local}: Any = {slots}[{i}]; _ = {local}; "));
        locals.push(local)
    }
    let [used] = one(line, r"return (\w+)(?: \})+$")?;
    expected.push_str(&format!("return {used}{}", " }".repeat(stages.len())));
    require(line.trim() == expected, "swift projection body")?;
    Ok(Observation {
        slot: slot(&locals, used, n)?,
        stages: call.matches("__kioAdvance(").count(),
        declaration: positions(&types, ret, &params)?,
    })
}

fn go_projection<'a>(text: &'a str, name: &str, n: usize) -> Result<(&'a str, Observation)> {
    let capital = format!("Choose{}", &name[6..]);
    let [formals, args, ret, block] = one(
        text,
        &format!(r"func \(ns Api\) {capital}\[(.+)\]\((.+)\) (\w+) \{{\n([^}}]+)\}}"),
    )?;
    let (names, params) = parameters(args, " ")?;
    let (types, constraints) = parameters(formals, " ")?;
    require(constraints == vec!["any"; types.len()], "go constraints")?;
    let mut reader = GoAdapter::new(block, &types)?;
    let mut given = Vec::new();
    for (v, t) in names.iter().zip(&params) {
        let alias = reader.alias.get(t).ok_or("go parameter type")?.clone();
        given.push(reader.bind(&alias, v)?)
    }
    let packed = given
        .iter()
        .map(|v| reader.pack(v))
        .collect::<Result<Vec<_>>>()?;
    reader.finish(&packed, ret)?;
    let method = reader.method;
    let [body] = one(
        text,
        &format!(r"^func \(pkg \*Package\) {method}\(\) any \{{\n((?s:.*?))\n\}}$"),
    )?;
    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let prefix = "return any(func() any { ".repeat(types.len() - 1);
    let body = compact.strip_prefix(&prefix).ok_or("go type closures")?;
    let [args, temp, used] = one(
        body,
        &format!(
            r"^return any\(func\(([^)]+)\) any \{{ var (\w+) any \2 = (\w+) return \2{}$",
            escape(&" })".repeat(types.len()))
        ),
    )?;
    let (bindings, carriers) = parameters(args, " ")?;
    require(
        carriers == vec!["any"; n] && !bindings.contains(&temp),
        "go projection parameters",
    )?;
    Ok((
        method,
        Observation {
            slot: slot(&bindings, used, n)?,
            stages: types.len(),
            declaration: positions(&types, ret, &params)?,
        },
    ))
}

fn go(text: &str, name: &str, n: usize) -> Result<Observation> {
    let (method, row) = go_projection(text, name, n)?;
    require(method == format!("mod_api_{name}"), name)?;
    Ok(row)
}

fn haskell(module: &str, core: &str, name: &str, n: usize) -> Result<Observation> {
    let [quantifiers, args, ret] = one(
        module,
        &format!(r"^{name} :: forall h m (.+)\. .* => Root.Package h m -> (.+) -> m (\w+)$"),
    )?;
    let variables = groups(quantifiers, r"\((\w+) :: ")?
        .into_iter()
        .map(|[v]| v)
        .collect::<Vec<_>>();
    let export = format!("export__api__{name}");
    require(module.contains(&format!("{name} = Core.{export}\n")), name)?;
    let [arguments, call] = one(core, &format!("^{export} _pkg (.*) = (.*)$"))?;
    let prefix = arguments
        .split_whitespace()
        .enumerate()
        .map(|(i, a)| format!(r"kioEval {a} $ \__ea{i} -> "))
        .collect::<String>();
    let [symbol, passed] = one(
        call,
        &format!(
            r"^{}kioPure \((\w+__api__{name}) _pkg (.*)\)$",
            escape(&prefix)
        ),
    )?;
    let types = variables
        .iter()
        .map(|t| format!("@{t}"))
        .collect::<Vec<_>>();
    require(
        passed.split_whitespace().eq(types
            .iter()
            .cloned()
            .chain((0..n).map(|i| format!("__ea{i}")))),
        "haskell stage order",
    )?;
    let [formals, used] = one(core, &format!(r"^{symbol} _pkg (.*) = (\w+)$"))?;
    let formals = formals.split_whitespace().collect::<Vec<_>>();
    require(
        formals
            .iter()
            .take(types.len())
            .copied()
            .eq(variables.iter().map(|t| format!("@_{t}"))),
        name,
    )?;
    Ok(Observation {
        slot: slot(&formals[types.len()..], used, n)?,
        stages: passed.split_whitespace().count() - n,
        declaration: positions(&variables, ret, &args.split(" -> ").collect::<Vec<_>>())?,
    })
}

struct Probe {
    name: String,
    width: usize,
    quantifiers: usize,
    source: String,
}

fn probes(redirect: bool) -> Vec<Probe> {
    let mut probes = vec![];
    for width in 2..=4 {
        let names = &"ABCD"[..width];
        for chosen in 0..width {
            for (variant, order) in [
                names.to_string(),
                names.chars().rev().collect(),
                "A".repeat(width),
            ]
            .iter()
            .enumerate()
            {
                let name = format!("choose{width}{chosen}{variant}");
                let types = order.chars().collect::<BTreeSet<_>>();
                let formals = types.iter().map(|t| format!("[{t}]")).collect::<String>();
                let args = order
                    .chars()
                    .enumerate()
                    .map(|(i, t)| format!("_p{i}: {t}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let body = if redirect && variant == 2 {
                    (chosen + 1) % width
                } else {
                    chosen
                };
                let result = order.as_bytes()[chosen] as char;
                let source = format!("pub fn {name}{formals}({args}) -> {result} {{ _p{body} }}");
                probes.push(Probe {
                    name,
                    width,
                    quantifiers: types.len(),
                    source,
                });
            }
        }
    }
    probes
}

fn source<'a>(defs: impl IntoIterator<Item = &'a Probe>) -> String {
    let mut body = String::from("mod api;\n");
    for def in defs {
        body += &def.source;
        body += "\n"
    }
    body
}

#[derive(Debug, PartialEq, Eq)]
struct Row {
    host: &'static str,
    name: String,
    result: Observation,
}

fn observe(w: &Workspace<'_>, mut files: Files, hosts: &[String]) -> Result<Vec<Row>> {
    let probes = probes(false);
    let names = probes.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    let mut rows = vec![];
    let e = entries(w, &files, &names, false)?;
    for p in &probes {
        let name = p.name.as_str();
        let (n, q) = (p.width, p.quantifiers);
        let mut results = vec![("js", javascript(&e.js, name, n, q)?)];
        let mut ts = javascript(&e.ts, name, n, q)?;
        ts.declaration = typescript(e.decl, name)?;
        results.push(("ts", ts));
        require(
            e.py.paths[format!("api.{name}")] == json!(["api", name]),
            name,
        )?;
        for (host, api, decl) in [
            ("python", &e.py, python_decl(e.stub, name)?),
            ("java", &e.java, java_decl(e.source, name)?),
        ] {
            require(read_plan(api.plan(name, n, q)?)? == decl, name)?;
            results.push((host, bound(&api.functions[name], n, q, decl)?));
        }
        results.push(("go", go(e.go, name, n)?));
        for (host, text, shared) in e.rust {
            results.push((host, rust(text, shared, name, n)?));
        }
        results.push(("swift", swift(e.swift_api, e.swift, name, n)?));
        results.push(("haskell", haskell(e.api, e.core, name, n)?));
        readers(hosts, results.iter().map(|(host, _)| *host))?;
        rows.extend(results.into_iter().map(|(host, result)| Row {
            host,
            name: name.into(),
            result,
        }));
    }
    stages(w, &files, &e, &names)?;
    for &(file, before, after, why) in ROUTES {
        let reason = files.challenge(file, before, after, |changed| {
            entries(w, changed, &names, false).map(drop)
        })?;
        require(
            why == reason,
            format!("{file}: expected {why}, got {reason}"),
        )?;
    }
    Ok(rows)
}

fn seal(bin: &Path, path: &Path, force: bool) -> Result {
    let mut command = Command::new(bin);
    command.args(["sig", "stage"]).current_dir(path);
    if force {
        command.arg("--force");
    }
    success(&mut command)?;
    success(Command::new(bin).args(["sig", "commit"]).current_dir(path))?;
    Ok(())
}

fn go_pair(files: &Files) -> Result<Vec<(String, Observation)>> {
    ["choose202", "choose202_"]
        .into_iter()
        .map(|name| {
            let (method, observation) = go_projection(files.get("go/pkg.go"), name, 2)?;
            Ok((method.to_owned(), observation))
        })
        .collect()
}

fn history(w: &Workspace<'_>, bin: &Path, package: &Path, hosts: &[String]) -> Result<Vec<Row>> {
    let probes = probes(false);
    let original = observe(w, build(package, bin, &source(&probes), hosts)?, hosts)?;
    seal(bin, package, false)?;
    // Check the smaller intermediate interface before restoring it. A stale
    // declaration could otherwise go undetected in the final package.
    let retained = probes.iter().filter(|p| p.width != 4).collect::<Vec<_>>();
    let mut middle = source(retained.iter().copied());
    fs::write(package.join("src/api.kio"), &middle)?;
    seal(bin, package, true)?;
    entries(
        w,
        &rebuild(package, bin, hosts)?,
        &retained.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        false,
    )?;

    // Both declarations prefer Choose202 in Go. The original selects the
    // first input, while the new lexical winner selects the second.
    middle += "pub fn _choose202[A](_p0: A, _p1: A) -> A { _p1 }\n";
    fs::write(package.join("src/api.kio"), &middle)?;
    seal(bin, package, true)?;
    let mut recorded = go_pair(&rebuild(package, bin, hosts)?)?;
    let expected = |slot| Observation {
        slot,
        stages: 1,
        declaration: vec![0, 0, 0],
    };
    require(
        recorded[0].0 == "mod_api_choose202"
            && recorded[0].1 == expected(0)
            && recorded[1].1 == expected(1),
        "Go saved projection",
    )?;
    let bare = build(&w.build.join("unrecorded"), bin, &middle, hosts)?;
    recorded.reverse();
    require(go_pair(&bare)? == recorded, "Go unrecorded projections")?;
    fs::write(package.join("src/api.kio"), source(probes.iter().rev()))?;
    seal(bin, package, true)?;
    require(
        original == observe(w, rebuild(package, bin, hosts)?, hosts)?,
        "declarations or bodies changed across withdrawal and restoration",
    )?;
    Ok(original)
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let bin = bins.full;
    let hosts = proof_hosts(bin)?;
    inventory_controls(&hosts)?;
    check_java_stages(w, bin)?;
    let package = w.build.join("projections");
    let rows = history(w, bin, &package, &hosts)?;
    let redirect = source(probes(true).iter().rev());
    let changed = observe(
        w,
        build(&w.build.join("redirected"), bin, &redirect, &hosts)?,
        &hosts,
    )?;
    fs::write(package.join("src/api.kio"), redirect)?;
    success(
        Command::new(bin)
            .args(["sig", "status"])
            .current_dir(&package),
    )?;
    require(
        changed == observe(w, rebuild(&package, bin, &hosts)?, &hosts)?,
        "recorded signature changed the selected body",
    )?;
    require(changed.len() == rows.len(), "changed observation count")?;
    let mut table = fs::File::create(w.table("projections"))?;
    let probes = probes(false);
    for (row, other) in rows.iter().zip(&changed) {
        let p = probes
            .iter()
            .find(|p| p.name == row.name)
            .ok_or("missing probe")?;
        let used = row.result.slot;
        let expected = if p.quantifiers == 1 {
            (used + 1) % p.width
        } else {
            used
        };
        require(
            row.host == other.host
                && row.name == other.name
                && other.result.slot == expected
                && row.result.stages == other.result.stages
                && row.result.declaration == other.result.declaration,
            format!("redirect: {row:?} -> {other:?}"),
        )?;
        write!(
            table,
            "{} {} {used} {}",
            row.host, row.name, row.result.stages
        )?;
        for t in &row.result.declaration {
            write!(table, " {t}")?
        }
        writeln!(table)?;
    }
    println!(
        "Read declaration and body observations for {} emitted projections.",
        rows.len()
    );
    Ok(())
}

// Challenge both the type abstractions and the adapters which apply them.
// Every edit must be detected for the intended reason.
fn reject<T>(
    label: &str,
    original: &str,
    changed: &str,
    check: impl FnOnce(&str) -> Result<T>,
) -> Result {
    require(changed != original, format!("missing control for {label}"))?;
    match check(changed) {
        Err(e)
            if e.to_string() == label
                || (label == "go adapter" && e.to_string().starts_with("go adapter expected ")) =>
        {
            Ok(())
        }
        Err(e) => Err(format!("expected {label}, got {e}").into()),
        Ok(_) => Err(format!("undetected change in {label}").into()),
    }
}

fn stages(w: &Workspace<'_>, files: &Files, e: &Entries<'_>, names: &[String]) -> Result {
    for program in [&e.py, &e.java] {
        let mut f = program.functions["choose200"].clone();
        f["sig"]["stages"]
            .as_array_mut()
            .ok_or("missing type stage")?
            .remove(0);
        let Err(error) = bound(&f, 2, 2, vec![0, 0, 1]) else {
            return Err("accepted missing serialized stage".into());
        };
        require(error.to_string() == "serialized stages", error.to_string())?;
    }
    let changed = e.core.replace(
        "__api__choose200 _pkg @t_a @t_b __ea0",
        "__api__choose200 _pkg @t_b __ea0",
    );
    reject("haskell stage order", e.core, &changed, |s| {
        haskell(e.api, s, "choose200", 2)
    })?;
    let changed = e.source.replace(
        "KioRuntime.<A>boundaryValue(__fn_choose200.call(",
        "KioRuntime.<B>boundaryValue(__fn_choose200.call(",
    );
    reject("choose200", e.source, &changed, |s| {
        java_decl(s, "choose200")
    })?;
    for host in ["js", "ts"] {
        let source = files.get(&format!("{host}/probe.js"));
        let [line, body] = one(
            source,
            r"^(  const choose200 = __kioPoly\(\(\) => __kioPoly\(\(\) => (.+)\)\);)$",
        )?;
        let inspect = |s: &str| javascript(&node_factory(w, s, names, false)?, "choose200", 2, 2);
        let direct = source.replace(line, &format!("  const choose200 = {body};"));
        reject("js type stages", source, &direct, inspect)?;
        let [method, arg] = one(
            source,
            r"^(  function __export_fn_\d+\((\w+), .*API\.choose200\).*)$",
        )?;
        let shadow = source.replace(method, &method.replace(arg, "API"));
        reject("js shadowed module", source, &shadow, inspect)?;
    }
    for (_, source, shared) in e.rust {
        let direct=Regex::new(r"\(crate::__kio_runtime::from_any::<[^\n(]+Fn\(\)[^\n(]+\((__kio_pkg\.__mod_api_choose200\(\))\)\)\(\)")?.replace_all(source,"$1");
        let inspect = |s: &str| rust(s, shared, "choose200", 2);
        reject("rust type stages", source, &direct, inspect)?;
        let [line] = one(source, r"^(.*__kio_pkg\.__mod_api_choose200\(\).*)$")?;
        for signature in ["Fn()", "Fn(::std"] {
            let start = line.find(signature).ok_or("missing Rust signature")?;
            let end = start + line[start..].find(">>(").ok_or("missing Rust downcast")?;
            let mut other = line.to_string();
            other.insert_str(end, " + ::std::marker::Unpin");
            reject(
                "rust carrier recovery",
                source,
                &source.replace(line, &other),
                inspect,
            )?;
        }
        let [line] = one(source, r"(fn __mod_api_choose200\(&self\).*\n.*)$")?;
        for (label, from, to) in [
            (
                "rust carrier storage",
                "> = ::std",
                " + ::std::marker::Unpin> = ::std",
            ),
            ("rust carrier return", "as_any(__f)", "as_any(())"),
            ("rust projection parameters", ", _: ", ", _p0: "),
            ("rust projection result", "|_p0: ", "|_p1: "),
        ] {
            let changed = source.replace(line, &line.replacen(from, to, 1));
            reject(label, source, &changed, inspect)?;
        }
    }
    let [block] = one(e.go, r"func \(ns Api\) Choose200\[.*\{\n([^}]+)\}")?;
    let results = groups(block, r"(__kio_type_result\d+) = ")?;
    let &[[early], [late]] = results.as_slice() else {
        return Err("Go type stages".into());
    };
    let [callee] = one(block, &format!(r"(__kio_value_callee\d+) = {late}$"))?;
    let assignment = format!("{callee} = {late}");
    for replacement in [
        format!("{assignment}\n\t{callee} = {early}"),
        format!("{callee} = {early}"),
    ] {
        let changed =
            e.go.replace(block, &block.replace(&assignment, &replacement));
        reject("go adapter", e.go, &changed, |s| go(s, "choose200", 2))?;
    }
    let header = "Choose202[A any](arg0 A, arg1 A) A {";
    let swapped =
        e.go.replace(header, &format!("{header}\n\targ0, arg1 = arg1, arg0"));
    reject("go adapter", e.go, &swapped, |s| go(s, "choose202", 2))?;

    let source = e.swift;
    let diverted = e.swift_api.replace(
        "__kio_call__kio_mod_api_choose200(",
        "__kio_call__kio_mod_api_choose210(",
    );
    reject("swift forwarding", e.swift_api, &diverted, |api| {
        swift(api, source, "choose200", 2)
    })?;
    let header = "func __kio_mod_api_choose202() -> Any {";
    let early = source.replace(
        header,
        &format!("{header} return self.__kio_mod_api_choose212()"),
    );
    reject("swift projection method", source, &early, |s| {
        swift(e.swift_api, s, "choose202", 2)
    })?;
    let body = swift_projection(source, "choose202")?;
    let [used] = one(body, r"return (\w+)(?: \})+$")?;
    let [slots, source_arg] = one(body, r"let (\w+) = kioProductSlots\((\w+), 2\);")?;
    let split = format!("kioProductSlots({source_arg}, 2)");
    for (wrong, label) in [
        (
            body.replace(&split, &format!("kioProductSlots({source_arg}, 3)")),
            "swift domain split",
        ),
        (
            body.replace(&split, "kioProductSlots(other, 2)"),
            "swift domain split",
        ),
        (
            body.replace(&format!("{slots}[0]"), &format!("{slots}[1]")),
            "swift binding",
        ),
    ] {
        reject(label, source, &source.replace(body, &wrong), |s| {
            swift(e.swift_api, s, "choose202", 2)
        })?;
    }
    let other = groups::<1>(body, r"let (\w+): Any = \w+\[\d+\];")?
        .into_iter()
        .find(|[name]| *name != used)
        .ok_or("missing second Swift slot")?[0];
    let early = body.replace(
        &format!("return {used}"),
        &format!("if true {{ return {other} }}; return {used}"),
    );
    reject(
        "swift projection body",
        source,
        &source.replace(body, &early),
        |s| swift(e.swift_api, s, "choose202", 2),
    )?;
    let inspect = |s: &str| swift(e.swift_api, s, "choose200", 2);
    let entry = "self.__kio_mod_api_choose200()";
    let omitted = source.replace(
        &format!("__kioAdvance({entry}, __KioNativeWitness<A>())"),
        entry,
    );
    reject("swift type stages", source, &omitted, inspect)?;
    let swapped = source.replace(
        "(__kio_binder0, __kio_binder1), as:",
        "(__kio_binder1, __kio_binder0), as:",
    );
    reject("swift captures", source, &swapped, inspect)?;
    let alter = |label: &str, line: &str, from: &str, to: &str| {
        reject(
            label,
            source,
            &source.replace(line, &line.replacen(from, to, 1)),
            inspect,
        )
    };
    let [call] = one(source, r"func __kio_call__kio_mod_api_choose200<.*\n(.*)$")?;
    let (a, b) = ("__KioNativeWitness<A>()", "__KioNativeWitness<B>()");
    alter(
        "swift product witnesses",
        call,
        &format!("[{a}, {b}]"),
        &format!("[{b}, {a}]"),
    )?;
    alter(
        "swift invocation witness",
        call,
        &format!("{a};"),
        &format!("{b};"),
    )?;
    let [definition] = one(
        source,
        r"func __kio_mod_api_choose200\(\).*\n.*Self\.(__kioRecipe_api_\d+)\(",
    )?;
    let [line] = one(source, &format!(r"^(.*func {definition}\(.*)$"))?;
    alter("swift construction witness", line, " = w0;", " = w1;")
}

const ROUTES: &[(&str, &str, &str, &str)] = &[
    (
        "ts/probe.d.ts",
        "      ? []\n",
        "      ? [extra: never]\n",
        "ts create",
    ),
    (
        "python/src/probe/_kio_stub_0000.pyi",
        "def create(host: ProbeHost | None = None)",
        "def create(host: ProbeHost)",
        "python create",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "__exports.get(\"api\")",
        "__exports.get(\"other\")",
        "java namespace",
    ),
    (
        "go/pkg.go",
        "pkg.Api.pkg = pkg",
        "pkg.Api.pkg = nil",
        "go package",
    ),
    (
        "haskell/Probe.hs",
        "HostTypes, create)",
        "HostTypes)",
        "haskell create",
    ),
    (
        "swift/Sources/Probe/API.swift",
        "self.api = Api(instance)",
        "self.api = Api(other)",
        "swift package",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "self.__kio_host = host",
        "self.__kio_host = other",
        "swift instance",
    ),
    (
        "rust/src/lib.rs",
        "pub fn create<",
        "fn create<",
        "rust create",
    ),
    (
        "rust-shared/src/lib.rs",
        "pub fn create<",
        "fn create<",
        "rust-shared create",
    ),
    (
        "haskell/Probe/Internal/Core.hs",
        "createProbe h = Package { pkgHost = h }",
        "createProbe h = Package { pkgHost = undefined }",
        "haskell package",
    ),
    (
        "swift/Sources/Probe/API.swift",
        "public func create<",
        "func create<",
        "swift package",
    ),
    ("ts/probe.d.ts", "export {};", "", "ts create"),
    (
        "ts/probe.d.ts",
        "__ProbeCheckedHandle<B>[Key];",
        "unknown;",
        "ts create",
    ),
    (
        "ts/probe.d.ts",
        "B extends ProbeHostTypes> = never;",
        "B extends ProbeHostTypes> = unknown;",
        "ts create",
    ),
    (
        "rust/src/lib.rs",
        "__host: host.clone(),",
        "__host: unreachable!(),",
        "rust create",
    ),
    (
        "rust-shared/src/lib.rs",
        "__host: host.clone(),",
        "__host: unreachable!(),",
        "rust-shared create",
    ),
    (
        "js/probe.js",
        "export function create(",
        "function create(",
        "js factory",
    ),
    ("js/package.json", "./probe.js", "./missing.js", "js entry"),
    (
        "ts/probe.d.ts",
        "    choose200: ",
        "    extra: () => void;\n    choose200: ",
        "ts methods",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "  public static final class Api {",
        "  public static final class Api {\n    public void extra() {}",
        "java methods",
    ),
    (
        "go/pkg.go",
        "type Api struct {",
        "func (ns Api) Extra() {}\n\ntype Api struct {",
        "go methods",
    ),
    (
        "swift/Sources/Probe/API.swift",
        "public final class Api {",
        "public final class Api {\n\t\tpublic func extra() {}",
        "swift methods",
    ),
    (
        "rust/src/lib.rs",
        "        pub fn choose200<",
        "        pub fn extra(&self) {}\n        pub fn choose200<",
        "rust methods",
    ),
    (
        "rust-shared/src/lib.rs",
        "        pub fn choose200<",
        "        pub fn extra(&self) {}\n        pub fn choose200<",
        "rust-shared methods",
    ),
    (
        "python/src/probe/_kio_stub_0000.pyi",
        "class _Probe_api:\n",
        "class _Probe_api:\n    def extra(self) -> None: ...\n",
        "python methods",
    ),
    (
        "haskell/Probe/Modules/Api.hs",
        "module Probe.Modules.Api (",
        "module Probe.Modules.Api (Probe.Modules.Api.choose200, ",
        "haskell exports",
    ),
    (
        "js/probe.js",
        "  const API = (() => {",
        "  const other = (() => {",
        "js factory",
    ),
    (
        "js/probe.js",
        "  })();\n",
        "  })();\n  API.choose202 = API.choose212;\n",
        "js wrapper",
    ),
    (
        "js/probe.js",
        " = {api: {",
        " = {api: {extra: __export_fn_0, ",
        "js properties",
    ),
    (
        "js/probe.js",
        "}};\n  Object.setPrototypeOf(__export_record__, null);",
        ", ...{[\"choose202\"]: API.choose212}}};\n  Object.setPrototypeOf(__export_record__, null);",
        "js properties",
    ),
    (
        "ts/probe.js",
        "  const API = (() => {",
        "  const other = (() => {",
        "js factory",
    ),
    (
        "ts/probe.js",
        "  })();\n",
        "  })();\n  API.choose202 = API.choose212;\n",
        "js wrapper",
    ),
    (
        "ts/probe.js",
        " = {api: {",
        " = {api: {extra: __export_fn_0, ",
        "js properties",
    ),
    (
        "ts/probe.js",
        "}};\n  Object.setPrototypeOf(__export_record__, null);",
        ", ...{[\"choose202\"]: API.choose212}}};\n  Object.setPrototypeOf(__export_record__, null);",
        "js properties",
    ),
    (
        "ts/package.json",
        "\"types\": \"./probe.d.ts\",\n    \"import\"",
        "\"types\": \"./hidden.d.ts\",\n    \"import\"",
        "ts entry",
    ),
    (
        "python/src/probe/__init__.pyi",
        "from ._kio_stub_0000",
        "from ._other",
        "python import",
    ),
    (
        "python/src/probe/__init__.py",
        "_KIO_PACKAGE = _CompiledPackage(_KIO_IR)",
        "_KIO_IR[\"modules\"][0][\"module\"][\"items\"][0][\"FnDef\"][\"body\"][\"LowBoundRef\"][\"name\"] = \"_p1\"\n_KIO_PACKAGE = _CompiledPackage(_KIO_IR)",
        "python package handoff",
    ),
    (
        "python/src/probe/__init__.py",
        "_KIO_IR = json.loads(",
        "_KIO_IR = dict(",
        "python decoder for _KIO_IR",
    ),
    (
        "python/src/probe/__init__.py",
        "_KIO_IR = json.loads(",
        "json.loads = lambda _: {}\n_KIO_IR = json.loads(",
        "python package handoff",
    ),
    (
        "python/src/probe/__init__.py",
        "__all__ = [\n",
        "create = lambda host=None: None\n__all__ = [\n",
        "python package handoff",
    ),
    (
        "python/src/probe/__init__.py",
        "self.ir = ir\n",
        "self.ir = {}\n",
        "python interpreter",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "return out.toString();",
        "return out.toString().replace(\"\\\"LowBoundRef\\\":{\\\"name\\\":\\\"_p0\\\"\", \"\\\"LowBoundRef\\\":{\\\"name\\\":\\\"_p1\\\"\");",
        "java IR builder",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "createPackage(KIO_IR_JSON, __hostRecord(host)",
        "createPackage(\"{}\", __hostRecord(host)",
        "java package handoff",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "createPackage(KIO_IR_JSON, new KioRuntime.KioObject()",
        "createPackage(\"{}\", new KioRuntime.KioObject()",
        "java package handoff",
    ),
    (
        "java/src/main/java/probe/KioRuntime.java",
        "return indexed;",
        "return null;",
        "java boundary index",
    ),
    (
        "java/src/main/java/probe/KioRuntime.java",
        "Json.parseObject(irJson)",
        "Json.parseObject(\"{}\")",
        "java interpreter",
    ),
    (
        "java/pom.xml",
        "<build>",
        "<build><sourceDirectory>hidden</sourceDirectory>",
        "java sources",
    ),
    ("java/pom.xml", "**/*.class", "**/*.java", "java classes"),
    ("go/go.mod", "module probe", "module other", "go module"),
    (
        "haskell/probe.cabal",
        ", Probe.Modules.Api",
        "",
        "haskell exposure",
    ),
    (
        "haskell/probe.cabal",
        ", Probe.Internal.Types",
        "",
        "haskell exposure",
    ),
    (
        "haskell/Probe/Interface.hs",
        "type Package h m = Core.Package h m",
        "type Package h m = ()",
        "haskell interface",
    ),
    (
        "haskell/Probe/Internal/Core.hs",
        "import Probe.Internal.Types",
        "import Probe.Internal.Types ()",
        "haskell runtime import",
    ),
    (
        "haskell/Probe/Internal/Types.hs",
        "instance ProbeHostTypes h where",
        "",
        "haskell host instance",
    ),
    (
        "haskell/Probe/Internal/Types.hs",
        "seq @a value (next value)",
        "next value",
        "haskell demand",
    ),
    (
        "haskell/Probe/Modules/Api.hs",
        "Probe.Modules.Api.choose200",
        "hidden",
        "haskell exports",
    ),
    ("swift/Package.swift", "\"API.swift\", ", "", "swift source"),
    (
        "rust/Cargo.toml",
        "src/lib.rs",
        "src/hidden.rs",
        "rust entry",
    ),
    (
        "rust-shared/Cargo.toml",
        "src/lib.rs",
        "src/hidden.rs",
        "rust-shared entry",
    ),
];
