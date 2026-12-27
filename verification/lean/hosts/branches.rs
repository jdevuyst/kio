//! Recover the input, payload and called handler from each emitted dispatch.
//! Rotating the handlers changes the bodies without changing the public types.
use super::{readers::*, *};
use fancy_regex::{Regex, escape};
use std::io::Write;

type Rows = Vec<String>;

fn args(n: usize, first: bool, sep: &str, f: impl Fn(usize) -> String) -> String {
    (usize::from(!first)..=n)
        .map(f)
        .collect::<Vec<_>>()
        .join(sep)
}
fn param(i: usize) -> String {
    if i == 0 {
        "input".to_string()
    } else {
        format!("h{i}")
    }
}
fn sum(n: usize, leaf: &str, pair: impl Fn(&str, &str) -> String) -> String {
    (1..n).fold(leaf.to_owned(), |rest, _| pair(leaf, &rest))
}
fn program(n: usize, rotate: bool) -> String {
    let args = args(n, false, ", ", |i| format!("h{i}: A -> A"));
    let domain = vec!["A"; n].join(" | ");
    let arm = |i| {
        format!(
            ".(p{i}) {{ h{}(p{i}) }}",
            if rotate { i % n + 1 } else { i }
        )
    };
    let mut rest = arm(n);
    for i in (1..n).rev() {
        let value = if i == 1 {
            "input".to_owned()
        } else {
            format!("r{i}")
        };
        let call = format!("__either__({value}, {}, {rest})", arm(i));
        rest = if i > 1 {
            format!(".(r{i}) {{ {call} }}")
        } else {
            call
        };
    }
    format!(
        "mod api;\nimport __intrinsics__;\npub fn choose[A](input: {domain}, {args}) -> A {{ {rest} }}\n"
    )
}
fn plan(api: &Serialized, n: usize, python: bool) -> Result {
    let p = api.plan("choose", n + 1, 1)?;
    let var = json!({"kind":"bound","binder":0});
    require(p.node(p.result)? == &var, "dispatch result")?;
    for arg in &p.args[1..] {
        let f = p.node(arg)?;
        require(f["kind"] == "function", "callback")?;
        let input = if python {
            let [slot] = array(&f["slots"])? else {
                return Err("callback arity".into());
            };
            slot
        } else {
            &f["domain"]
        };
        require(
            p.node(input)? == &var && p.node(&f["result"])? == &var,
            "callback type",
        )?;
    }
    let mut domain = p.node(p.args[0])?;
    if python {
        let keys = (0..n).map(|i| format!("_{i}")).collect::<Vec<_>>();
        let slots = array(&domain["args"])?;
        require(
            domain["kind"] == "sum"
                && domain["shell"]["kind"] == "sum"
                && domain["shell"]["keys"] == json!(keys)
                && slots.len() == n,
            "python dispatch sum",
        )?;
        for slot in slots {
            require(p.node(slot)? == &var, "python payload")?
        }
    } else {
        for _ in 1..n {
            require(
                domain["kind"] == "sum" && p.node(&domain["left"])? == &var,
                "java dispatch sum",
            )?;
            domain = p.node(&domain["right"])?;
        }
        require(domain == &var, "java dispatch last payload")?;
    }
    Ok(())
}

fn vector(api: &Serialized, n: usize) -> Result<Rows> {
    let function = &api.functions["choose"];
    let params = (0..=n).map(param).collect::<Vec<_>>();
    require(
        function["sig"]["stages"] == json!([{"kind":"type"},{"kind":"value","params":params}]),
        "serialized call stages",
    )?;
    let single = |v: &Value| v.as_object().is_some_and(|obj| obj.len() == 1);
    require(single(&function["body"]), "serialized dispatch")?;
    let body = &function["body"]["EnrichedMatch"];
    require(
        body["scrutinee"] == json!({"LowBoundRef":{"name":"input"}}),
        "serialized input",
    )?;
    let mut rows = Vec::new();
    for arm in array(&body["arms"])? {
        let payload = arm["param"].as_str().ok_or("arm parameter")?;
        require(single(&arm["body"]), "serialized arm")?;
        let call = &arm["body"]["LowClosureCall"];
        require(
            call["args"] == json!([{"LowBoundRef":{"name":payload}}])
                && array(&call["type_args"])?.is_empty(),
            "serialized callback argument",
        )?;
        let p = decimal(payload.strip_prefix('p').ok_or("arm parameter name")?)?;
        let handler = call["name"].as_str().ok_or("missing callback name")?;
        let h = decimal(handler.strip_prefix('h').ok_or("callback name")?)?;
        rows.push(format!("{p},{h}"));
    }
    Ok(rows)
}

fn method<'a>(text: &'a str, indent: &str, sig: &str) -> Result<&'a str> {
    let [body] = one(
        text,
        &format!(
            r"^{} \{{\n(?s:(.*?))\n{indent}\}}$",
            escape(&format!("{indent}{sig}"))
        ),
    )?;
    Ok(body.trim())
}

fn table(text: &str, start: &str, header: &str, arm: &str, end: &str) -> Result<Rows> {
    let rest = text
        .strip_prefix(start)
        .ok_or_else(|| format!("invalid dispatch prefix, expected {start}"))?;
    let header = unique(rest, &format!(r"\A(\d+){header}"))?;
    let mut rows = vec![decimal(&header[1])?.to_string()];
    let mut rest = &rest[header[0].len()..];
    let pattern = Regex::new(&format!("^{arm}"))?;
    while let Some(m) = pattern.captures(rest)? {
        rows.push(format!(
            "{},{},{}",
            decimal(&m["index"])?,
            decimal(&m["param"])?,
            decimal(&m["handler"])?
        ));
        rest = &rest[m[0].len()..];
    }
    require(rest == end, format!("unexpected dispatch tail {rest:.250}"))?;
    Ok(rows)
}

fn javascript(node: &Node<'_>, n: usize) -> Result<Rows> {
    let params = args(n - 1, true, "", |i| {
        format!(
            "const {} = __kioDomain._0; __kioDomain = __kioDomain._1; ",
            param(i)
        )
    });
    let (body, _) = node.body("choose", n + 1, 1)?;
    table(
        body,
        &format!(
            "(__kioDomain => {{ {params}const h{n} = __kioDomain; return (() => {{ const __sum = __kioSumPayload(input, "
        ),
        r"\); switch \(__sum\[0\]\) \{ ",
        r"case (?P<index>\d+): return \(\(p(?P<param>\d+)\) => \(h(?P<handler>\d+)\)\(p(?P=param)\)\)\(__sum\[1\]\); ",
        r#"default: throw new Error("sum payload out of bounds"); } })(); })"#,
    )
}

fn rust(text: &str, n: usize, shared: bool) -> Result<Rows> {
    let callbacks = args(n, false, ", ", |i| {
        format!("h{i}: crate::shapes::KioFn1<A, A>")
    });
    let converted = args(n, false, ", ", |i| {
        format!(
            "<crate::shapes::KioFn1<A, A> as crate::shapes::KioType>::into_stored(h{i}).into_raw()"
        )
    });
    let result = "<A as crate::shapes::KioType>::Facade";
    let domain = sum(n, result, |a, b| format!("crate::shapes::Sum<{a}, {b}>"));
    let ty = rust_carrier(shared, "::std::any::Any");
    let signature = rust_carrier(
        shared,
        &format!(
            "::std::ops::Fn({}) -> {ty}",
            vec![ty.as_str(); n + 1].join(", ")
        ),
    );
    let public = format!(
        "pub fn choose<A: crate::shapes::KioType>(&self, input: {domain}, {callbacks}) -> {result}"
    );
    let stored = sum(n, "A", |a, b| format!("crate::shapes::KioSum<{a}, {b}>"));
    let first = format!("<{stored} as crate::shapes::KioType>::into_stored(input).into_raw()");
    let wrapper = method(text, "        ", &public)?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    require(
        wrapper
            == format!(
                "let __kio_pkg = crate::__kio_from_shared(self.__host.clone()); <A as crate::shapes::KioType>::unpack_value(crate::shapes::KioStoredValue::from_raw((crate::__kio_runtime::from_any::<{signature}>(__kio_pkg.__mod_api_choose()))({first}, {converted})).assume_type())"
            ),
        "rust dispatch arguments",
    )?;
    let params = args(n, true, ", ", |i| format!("{}: {ty}", param(i)));
    let body = method(text, "    ", &format!("fn __mod_api_choose(&self) -> {ty}"))?;
    let pointer = ty.split('<').next().unwrap();
    table(
        body,
        &format!(
            "{{ let __pkg = self.clone(); {{ let __pkg = __pkg.clone(); let __f: {signature} = {pointer}::new(move |{params}| -> {ty} {{ {{ let __m: {ty} = input.clone(); let (__variant, __payload) = crate::__kio_runtime::sum_payload(__m, "
        ),
        r"\); match __variant \{ ",
        &format!(
            r"(?P<index>\d+) => \{{ let p(?P<param>\d+): {} = __payload\.clone\(\); crate::__kio_runtime::call_unary\(h(?P<handler>\d+)\.clone\(\), p(?P=param)\.clone\(\)\) \}}, ",
            escape(&ty)
        ),
        r#"_ => unreachable!("kio erased body: invalid sum variant") } } }); crate::__kio_runtime::as_any(__f) } }"#,
    )
}

fn swift(api: &str, text: &str, values: &str, n: usize) -> Result<Rows> {
    let callbacks = args(n, false, ", ", |i| format!("_ h{i}: @escaping (A) -> A"));
    let converted = args(n, false, ", ", |i| format!("((h{i} as (A) -> A) as Any)"));
    let domain = |leaf| sum(n, leaf, |a, b| format!("Probe::Sum<{a}, {b}>"));
    let alias = format!("public typealias ChooseInput<T0> = {}", domain("T0"));
    require(
        values.lines().any(|l| l.trim() == alias),
        "swift dispatch domain",
    )?;
    let params = format!("_ input: Probe::Package<H>.Api.ChooseInput<A>, {callbacks}");
    let call = swift_call(api, text, "choose", "A", &params, "A")?;
    let first = format!("((input as {}) as Any)", domain("A"));
    let apply = format!(
        ", as: (any __KioFunctionWitness).self).invoke(__kioAdvance(self.__kio_mod_api_choose(), __KioNativeWitness<A>()), __kioProduct([{first}, {converted}], ["
    );
    let [recipe, slots] = one(
        call,
        &format!(
            r"\Areturn __kioChecked\(__kioChecked\((.*){}(.*)\]\)\), as: \(A\)\.self\)\z",
            escape(&apply)
        ),
    )?;
    let a = Witness::leaf("A");
    let native = BTreeMap::from([("__KioNativeWitness<A>()".into(), a.clone())]);
    let payload = (1..n).fold(a.clone(), |tail, _| Witness::pair("Sum", a.clone(), tail));
    let mut arguments = vec![payload];
    arguments.extend(vec![Witness::pair("Function", a.clone(), a.clone()); n]);
    swift_arrow(
        recipe,
        &native,
        &arguments,
        a.clone(),
        "swift dispatch invocation",
    )?;
    let parts = Regex::new(r"(?<=\}\(\)), ")?
        .split(slots)
        .map(|part| swift_witness(part?, &native, "swift input witness"))
        .collect::<Result<Vec<_>>>()?;
    require(parts == arguments, "swift dispatch inputs")?;
    for (i, types) in [(1, arguments.as_slice()), (2, std::slice::from_ref(&a))] {
        let [code] = one(
            text,
            &format!(
                r"^\s*private static func __kioRecipe_api_{i}\(_ w0: any __KioTypeWitness\) -> any __KioTypeWitness \{{ return (.*) \}}$"
            ),
        )?;
        swift_arrow(
            code,
            &BTreeMap::from([("w0".into(), a.clone())]),
            types,
            a.clone(),
            "swift dispatch witness",
        )?;
    }
    let mut params = format!(
        "let __kio_domain1_slots = kioProductSlots(__kio_domain1, {}); ",
        n + 1
    );
    params.push_str(&args(n, true, "", |i| {
        format!(
            "let k_{0}: Any = __kio_domain1_slots[{i}]; _ = k_{0}; ",
            param(i)
        )
    }));
    let body = method(text, "\t", "func __kio_mod_api_choose() -> Any")?;
    table(
        body,
        &format!(
            "return __kioChecked(Self.__kioRecipe_api_0(), as: (any __KioForallWitness).self).construct {{ __kio_binder0 in return __kioChecked(Self.__kioRecipe_api_1(__kio_binder0), as: (any __KioFunctionWitness).self).construct {{ __kio_domain1 in {params}return {{ () -> Any in let __m = k_input; let (__variant, __payload) = kioSumPayload(__m, "
        ),
        r"\); switch __variant \{ ",
        r"case (?P<index>\d+): let k_p(?P<param>\d+) = __payload; _ = k_p(?P=param); return \{ \(\) -> Any in let __kioCallee: Any = k_h(?P<handler>\d+); let __kioArgument: Any = __kioProduct\(\[k_p(?P=param)\], \[__kio_binder0\]\); return __kioChecked\(Self\.__kioRecipe_api_2\(__kio_binder0\), as: \(any __KioFunctionWitness\)\.self\)\.invoke\(__kioCallee, __kioArgument\) \}\(\); ",
        r#"default: Swift::fatalError("kio erased body: invalid sum variant") } }() } }"#,
    )
}

fn go_sum<'a>(
    reader: &mut GoAdapter<'a>,
    n: usize,
    row_type: &str,
    ty: &str,
    value: &str,
) -> Result<&'a str> {
    let row = reader.fresh(&format!(r"type (__kio_\w+) = {}", escape(row_type)))?;
    let source = reader.bind(ty, value)?;
    let total = reader.declare("any")?;
    let variant = reader.bind("kioCaseMarker", &format!("{source}.Case()"))?;
    let selected = reader.fresh(&format!(r"switch (__kio_\w+) := {variant}\.\(type\) \{{"))?;
    for i in 0..n {
        reader.expect(&format!("case SumCase{}[{row}, KioT0]:", i + 1))?;
        let payload = reader.bind("KioT0", &format!("{selected}.Value()"))?;
        let packed = reader.pack(payload)?;
        reader.expect(&format!("{total} = kioSumInject({packed}, {i}, {n})"))?;
    }
    reader.expect("default:")?;
    reader.expect(r#"panic("kio internal: foreign facade sum case")"#)?;
    reader.expect("}")?;
    reader.bind("any", total)
}
fn go_callback<'a>(reader: &mut GoAdapter<'a>, value: &str) -> Result<&'a str> {
    let handler = reader.bind("func(KioT0) KioT0", value)?;
    let stored = reader.declare("any")?;
    let start =
        format!("{stored} = kioDeferredNative({handler}, func(_, _ any) any {{ return func(");
    let param = reader.fresh(&format!(r"{}(__kio_\w+) any\) any \{{", escape(&start)))?;
    let argument = reader.unpack("KioT0", param)?;
    let answer = reader.bind("KioT0", &format!("{handler}({argument})"))?;
    let result = reader.pack(answer)?;
    reader.expect(&format!("return {result}"))?;
    reader.expect("} })")?;
    Ok(stored)
}

fn go(text: &str, n: usize) -> Result<Rows> {
    let row = |a: &str| {
        if n == 2 {
            format!("SumRow[{a}]")
        } else {
            format!("Sum{n}Row[{a}]")
        }
    };
    let domain = |a: &str| {
        if n == 2 {
            format!("Sum[{a}]")
        } else {
            format!("KioSum[{}]", row(a))
        }
    };
    let inputs = domain(&vec!["A"; n].join(", "));
    let callbacks = args(n, false, ", ", |i| format!("h{i} func(A) A"));
    let public = format!("func (ns Api) Choose[A any](input {inputs}, {callbacks}) A");
    let mut reader = GoAdapter::new(method(text, "", &public)?, &["A"])?;
    require(reader.method == "mod_api_choose", "go dispatch method")?;
    let aliases = vec!["KioT0"; n].join(", ");
    let given = reader.bind(&domain(&aliases), "input")?;
    let callbacks = (1..=n)
        .map(|i| reader.bind("func(KioT0) KioT0", &param(i)))
        .collect::<Result<Vec<_>>>()?;
    let mut arguments = vec![go_sum(
        &mut reader,
        n,
        &row(&aliases),
        &domain(&aliases),
        given,
    )?];
    for f in callbacks {
        arguments.push(go_callback(&mut reader, f)?)
    }
    reader.finish(&arguments, "A")?;
    let params = args(n, true, ", ", |i| format!("k_{}_{i} any", param(i)));
    let (result, src, tag, payload) = (n + 1, n + 2, n + 3, n + 4);
    let body = method(text, "", "func (pkg *Package) mod_api_choose() any")?;
    table(
        &body.split_whitespace().collect::<Vec<_>>().join(" "),
        &format!(
            "return any(func({params}) any {{ var __kio_v{result} any var __kio_v{src} any __kio_v{src} = k_input_0 __kio_variant{tag}, __kio_payload{payload} := kioSumPayload(pkg.host, __kio_v{src}, "
        ),
        &format!(r"\) switch __kio_variant{tag} \{{ "),
        &format!(
            r"case (?P<index>\d+): (?P<local>k_p(?P<param>\d+)_\d+) := __kio_payload{payload} _ = (?P=local) var (?P<tmp>__kio_v(?!{result} )\d+) any (?P=tmp) = (?P=local) __kio_v{result} = kioDeferredBodyValue\(pkg.host, k_h(?P<handler>\d+)_(?P=handler)\)\.\(func\(any\) any\)\((?P=tmp)\) "
        ),
        &format!(
            r#"default: panic("kio erased body: invalid sum variant") }} return __kio_v{result} }})"#
        ),
    )
}

fn check_shadow(text: &str, n: usize) -> Result {
    let [local] = one(
        text,
        r"case 0:\s+k_p1_\d+ := __kio_payload\d+\s+_ = k_p1_\d+\s+var (__kio_v\d+) any",
    )?;
    let uses = Regex::new(&format!(r"\b{local}\b"))?;
    require(
        uses.find_iter(text)
            .collect::<std::result::Result<Vec<_>, _>>()?
            .len()
            == 3,
        "expected declaration, write and read of temporary",
    )?;
    let changed = uses.replace_all(text, format!("__kio_v{}", n + 1).as_str());
    require(
        changed != text && go(&changed, n).is_err(),
        "Go case variable hid the outer result",
    )
}

fn haskell(text: &str, api: &str, n: usize) -> Result<Rows> {
    let domain = sum(n, "t_a", |a, b| format!("(Either {a} {b})"));
    let params = vec!["(t_a -> m t_a)"; n].join(" -> ");
    let signature = format!(
        "choose :: forall h m (t_a :: Probe.KioStandardDataKind.Type). (Root.HostTypes h, Monad m) => Root.Package h m -> {domain} -> {params} -> m t_a"
    );
    require(
        api.lines().any(|l| l == signature)
            && api
                .lines()
                .any(|l| l == "choose = Core.export__api__choose"),
        "haskell dispatch export",
    )?;
    let entry = args(n, true, " ", |i| format!("arg{i}"));
    let values = args(n, true, " ", |i| format!("__ea{i}"));
    let [target] = one(text, r"^(mod_\w+__api__choose) _pkg @_t_a k_input ")?;
    let [call] = one(text, &format!("^export__api__choose _pkg {entry} = (.*)$"))?;
    let mut input = String::from("kioEval (case (arg0) of { ");
    for i in 0..n {
        let path = |s: &str| {
            format!(
                "{}{}{s}{}",
                "Right (".repeat(i),
                if i + 1 < n { "Left " } else { "" },
                ")".repeat(i)
            )
        };
        input += &format!(
            "{} -> (let {{ __hs = __hc0 }} in __hs `seq` (({}))); ",
            path("__hc0"),
            path("__hs")
        );
    }
    let callbacks = args(n, false, "", |i| {
        format!(
            r"kioEval (let {{ __hfun0 = arg{i} }} in __hfun0 `seq` ((\__hfd0 -> kioEval __hfd0 $ \__hfa0_0 -> ((__hfun0) __hfa0_0)))) $ \__ea{i} -> "
        )
    });
    require(
        call == format!(r"{input} }}) $ \__ea0 -> {callbacks}{target} _pkg @t_a {values}"),
        "haskell dispatch arguments",
    )?;
    let params = args(n, false, " ", |i| format!("k_h{i}"));
    let start =
        format!(r"__api__choose _pkg @_t_a k_input {params} = (kioEval k_input $ \__m0 -> ");
    let mut value = split(text, &start)?
        .1
        .lines()
        .next()
        .ok_or("missing Haskell body")?;
    let invoke = r"\(\(\(kioEval k_p(\d+) \$ \\(__m\d+) -> k_h(\d+) \2\)\)\)";
    let left = Regex::new(&format!(
        r"^\(case \((?:__m0|__r)\) of \{{ Left k_p\d+ -> {invoke}; Right __r -> \("
    ))?;
    let mut rows = Vec::new();
    while let Some(m) = left.captures(value)? {
        let input = if rows.is_empty() { "__m0" } else { "__r" };
        require(
            m[0].starts_with(&format!("(case ({input}) of {{ Left k_p{} -> ", &m[1])),
            "Haskell dispatch scrutinee",
        )?;
        rows.push(format!("{},{}", decimal(&m[1])?, decimal(&m[3])?));
        value = &value[m[0].len()..];
    }
    let last = unique(
        value,
        &format!(r"^\(let \{{ k_p\d+ = __r \}} in k_p\d+ `seq` {invoke}"),
    )?;
    require(
        last[0].starts_with(&format!(
            "(let {{ k_p{0} = __r }} in k_p{0} `seq` ",
            &last[1]
        )) && value[last[0].len()..] == format!("){})", ") })".repeat(rows.len())),
        "Haskell last arm",
    )?;
    rows.push(format!("{},{}", decimal(&last[1])?, decimal(&last[3])?));
    Ok(rows)
}

fn python_decl(stub: &str, n: usize) -> Result {
    let callbacks = args(n, false, ", ", |i| format!("h{i}: ChooseH{i}[_A]"));
    let signature =
        format!("    def choose(self, input: ChooseInput[_A], {callbacks}, /) -> _A: ...");
    require(
        stub.lines().any(|l| l == signature),
        "python dispatch signature",
    )?;
    let mut aliases = BTreeMap::new();
    for [key, ty] in groups(stub, r"^(\w+): __kio_typing__\.TypeAlias = (.+)$")? {
        require(aliases.insert(key, ty).is_none(), "duplicate python alias")?;
    }
    for i in 1..=n {
        require(
            aliases.get(format!("ChooseH{i}").as_str()) == Some(&"KioFn[_A, _A]"),
            "python dispatch callback",
        )?;
    }
    let mut cases = BTreeMap::new();
    for [name, tag, value] in groups(
        stub,
        r"^class (\w+)\(__kio_typing__\.TypedDict, __kio_typing__\.Generic\[_A\]\):\n    tag: __kio_typing__\.Literal\['(\w+)'\]\n    value: (.+)$",
    )? {
        require(
            cases.insert(name, (tag, value)).is_none(),
            "duplicate python case",
        )?;
    }
    let mut domain = *aliases.get("ChooseInput").ok_or("python domain")?;
    for _ in 1..n {
        let [mut left, right] = one(domain, r"^(\w+)\[_A\] \| (\w+)\[_A\]$")?;
        if let Some(alias) = aliases.get(left) {
            [left] = one(alias, r"^(\w+)\[_A\]$")?
        }
        require(
            cases.get(left) == Some(&("left", "_A")),
            "python dispatch left",
        )?;
        let Some(&("right", next)) = cases.get(right) else {
            return Err("python dispatch right".into());
        };
        domain = next;
    }
    require(domain == "_A", "python dispatch last payload")
}

fn observe(w: &Workspace<'_>, files: &Files, n: usize) -> Result<Vec<(&'static str, Rows)>> {
    let e = entries(w, files, &["choose".to_owned()], true)?;
    let mut rows = vec![("js", javascript(&e.js, n)?)];
    let domain = sum(n, "A", |a, b| format!("({{ _0: {a} }} | {{ _1: {b} }})"));
    let callbacks = args(n, false, ", ", |i| format!("h{i}: ProbeCallable<A, A>"));
    require(
        e.decl.trim() == format!("choose: <A>(input: {domain}, {callbacks}) => A;"),
        "ts dispatch declaration",
    )?;
    rows.push(("ts", javascript(&e.ts, n)?));
    python_decl(e.stub, n)?;
    require(
        e.py.paths == json!({"api.choose":["api","choose"]}),
        "python dispatch export",
    )?;
    plan(&e.py, n, true)?;
    rows.push(("python", vector(&e.py, n)?));
    plan(&e.java, n, false)?;
    let params = args(n, false, ", ", |i| format!("Shapes.Fn1<A, A> h{i}"));
    let names = args(n, false, ", ", param);
    let domain = sum(n, "A", |a, b| format!("Shapes.Sum<{a}, {b}>"));
    require(
        e.source
            .contains(r#"this.__fn_choose = (KioRuntime.KioFn) __node.get("choose");"#)
            && method(
                e.source,
                "    ",
                &format!("public <A> A choose({domain} input, {params})"),
            )? == format!(
                "return KioRuntime.<A>boundaryValue(__fn_choose.call(input, {names}));"
            ),
        "java dispatch arguments",
    )?;
    rows.push(("java", vector(&e.java, n)?));
    rows.push(("go", go(e.go, n)?));
    for (name, text, shared) in e.rust {
        rows.push((name, rust(text, n, shared)?))
    }
    rows.push((
        "swift",
        swift(
            e.swift_api,
            e.swift,
            files.get("swift/Sources/Probe/Values.swift"),
            n,
        )?,
    ));
    rows.push(("haskell", haskell(e.core, e.api, n)?));
    Ok(rows)
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let hosts = proof_hosts(bins.full)?;
    let mut table = fs::OpenOptions::new()
        .append(true)
        .open(w.table("branches"))?;
    for n in [2, 3, 5, 11, 17] {
        for rotate in [false, true] {
            let path = w.build.join(format!("choice-{n}-{}", u8::from(rotate)));
            let mut files = build(&path, bins.full, &program(n, rotate), &hosts)?;
            let rows = observe(w, &files, n)?;
            readers(&hosts, rows.iter().map(|(name, _)| *name))?;
            for (host, parts) in rows {
                writeln!(table, "{n} {host} {}", parts.join(" "))?
            }
            if n == 11 && !rotate {
                // The Go parser reads 011 as octal. Lean reads decimal rows.
                files.challenge(
                    "go/pkg.go",
                    "kioSumPayload(pkg.host, __kio_v13, 11)",
                    "kioSumPayload(pkg.host, __kio_v13, 011)",
                    |changed| go(changed.get("go/pkg.go"), n),
                )?;
            }
            if n == 3 && !rotate {
                let mut api = entries(w, &files, &["choose".into()], true)?.java;
                for name in ["h1\nother", "h01"] {
                    let function = api.functions.get_mut("choose").expect("checked export");
                    function["body"]["EnrichedMatch"]["arms"][0]["body"]["LowClosureCall"]["name"] =
                        json!(name);
                    require(vector(&api, n).is_err(), "accepted an unbound callback")?;
                }
                check_shadow(files.get("go/pkg.go"), n)?;
                for &(path, before, after) in EXPORT_CONTROLS {
                    files.challenge(path, before, after, |changed| observe(w, changed, n))?;
                }
            }
        }
    }
    Ok(())
}

// Leave dispatch intact and challenge the path that carries a call to it.
const EXPORT_CONTROLS: &[(&str, &str, &str)] = &[
    ("js/probe.js", "_0: h1,", "_0: h2,"),
    ("ts/probe.js", "_0: h1,", "_0: h2,"),
    (
        "js/probe.js",
        "const choose = __kioPoly(() => ",
        "const choose = __kioPoly(() => (d => d._1._1._0(d._0._0)) || ",
    ),
    (
        "ts/probe.js",
        "const choose = __kioPoly(() => ",
        "const choose = __kioPoly(() => (d => d._1._1._0(d._0._0)) || ",
    ),
    (
        "js/probe.js",
        "})(); }));",
        "})(); }) && (d => d._1._1._0(d._0._0)));",
    ),
    (
        "ts/probe.js",
        "})(); }));",
        "})(); }) && (d => d._1._1._0(d._0._0)));",
    ),
    (
        "rust/src/lib.rs",
        "let __pkg = self.clone(); { let __pkg",
        "let __pkg = self.clone(); panic!(\"bypassed\"); { let __pkg",
    ),
    (
        "rust-shared/src/lib.rs",
        "let __pkg = self.clone(); { let __pkg",
        "let __pkg = self.clone(); panic!(\"bypassed\"); { let __pkg",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "return __kioChecked(Self.__kioRecipe_api_0(),",
        "return 0\n\t\treturn __kioChecked(Self.__kioRecipe_api_0(),",
    ),
    (
        "go/pkg.go",
        "mod_api_choose() any {\n",
        "mod_api_choose() any {\n\treturn nil\n",
    ),
    (
        "python/src/probe/__init__.py",
        "\"stages\":[{\"kind\":\"type\"},",
        "\"stages\":[",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "\\\"stages\\\":[{\\\"kind\\\":\\\"type\\\"},",
        "\\\"stages\\\":[",
    ),
    (
        "haskell/Probe/Internal/Core.hs",
        " = (kioEval k_input $ \\__m0 -> ",
        " = undefined `seq` (kioEval k_input $ \\__m0 -> ",
    ),
    (
        "rust/src/lib.rs",
        "let __kio_pkg = crate::__kio_from_shared(",
        "panic!(\"bypassed\"); let __kio_pkg = crate::__kio_from_shared(",
    ),
    (
        "rust-shared/src/lib.rs",
        "let __kio_pkg = crate::__kio_from_shared(",
        "panic!(\"bypassed\"); let __kio_pkg = crate::__kio_from_shared(",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "return __kioChecked(__kioChecked({",
        "fatalError()\n\t\treturn __kioChecked(__kioChecked({",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "return __kioChecked(__kioChecked({",
        "fatalError()\nreturn __kioChecked(__kioChecked({",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "__kioSumType(__kioType0, __kioType3); return __kioType4 }(),",
        "__kioSumType(__kioType0, __kioType3); return __kioType3 }(),",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "__kioFunctionType(__kioType0, __kioType1); return __kioType2 }() }",
        "__kioProductType(__kioType0, __kioType1); return __kioType2 }() }",
    ),
    (
        "go/pkg.go",
        "\n\treturn __kio_facade_value38\n",
        "\n\treturn h1(h2(__kio_facade_value38))\n",
    ),
    (
        "go/pkg.go",
        "\n\ttype KioT0 = A\n",
        "\n\tpanic(\"bypassed\")\n\ttype KioT0 = A\n",
    ),
    ("go/pkg.go", "type KioT0 = A", "type KioT0 = A\n\th1 = h2"),
    (
        "go/pkg.go",
        "return __kio_facade_value23",
        "return __kio_function_param20",
    ),
    ("ts/probe.d.ts", "choose: <A>", "other: <A>"),
    (
        "python/src/probe/_kio_stub_0000.pyi",
        "def choose(",
        "def other(",
    ),
    (
        "python/src/probe/_kio_stub_0000.pyi",
        "value: _Left[_A] | _Right[_A]",
        "value: _A",
    ),
    (
        "python/src/probe/__init__.py",
        "[\"api\",\"choose\"]",
        "[\"api\",\"other\"]",
    ),
    (
        "python/src/probe/__init__.py",
        "\"kind\":\"value\",\"slots\":[3,6,9,12]",
        "\"kind\":\"value\",\"slots\":[3,3,9,12]",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "\\\"domain\\\":17",
        "\\\"domain\\\":7",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        " A choose(",
        " A other(",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "KioRuntime.<A>boundaryValue(",
        "KioRuntime.<Object>boundaryValue(",
    ),
    (
        "java/src/main/java/probe/Probe.java",
        "call(input, h1, h2",
        "call(input, h2, h2",
    ),
    (
        "go/pkg.go",
        " = ns.pkg.mod_api_choose",
        " = ns.pkg.mod_api_other",
    ),
    ("go/pkg.go", "argument4 = h1", "argument4 = h2"),
    ("go/pkg.go", ", 0, 3)", ", 1, 3)"),
    ("rust/src/lib.rs", "into_stored(h1)", "into_stored(h2)"),
    (
        "rust-shared/src/lib.rs",
        "into_stored(h1)",
        "into_stored(h2)",
    ),
    ("rust/src/lib.rs", "pub fn choose<", "pub fn other<"),
    ("rust-shared/src/lib.rs", "pub fn choose<", "pub fn other<"),
    (
        "swift/Sources/Probe/API.swift",
        "public func choose<",
        "public func other<",
    ),
    (
        "swift/Sources/Probe/Values.swift",
        "ChooseInput<T0> = Probe::Sum",
        "ChooseInput<T0> = Probe::Product",
    ),
    (
        "haskell/Probe/Modules/Api.hs",
        "choose = Core.export__api__choose",
        "choose = Core.export__api__other",
    ),
    (
        "swift/Sources/Probe/API.swift",
        "(input, h1, h2,",
        "(input, h2, h1,",
    ),
    (
        "swift/Sources/Probe/Implementation.swift",
        "((h1 as ",
        "((h2 as ",
    ),
    (
        "haskell/Probe/Internal/Core.hs",
        "in __hs `seq` ((Left __hs))",
        "in __hs `seq` ((Right (Left __hs)))",
    ),
    (
        "haskell/Probe/Internal/Core.hs",
        "let { __hfun0 = arg1 }",
        "let { __hfun0 = arg2 }",
    ),
    (
        "haskell/Probe/Internal/Core.hs",
        "((__hfun0) __hfa0_0)))) $ \\__ea1",
        "((arg2) __hfa0_0)))) $ \\__ea1",
    ),
];
