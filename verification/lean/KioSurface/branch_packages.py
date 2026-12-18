"""Read dispatch and callback arguments from packages built by the compiler."""
import re

from host_packages import (GoAdapter, build_hosts, check_readers, node_body, one, plan_function,
                           public_entries, require, rust_carrier, swift_arrow, swift_witness)


def handlers(n):
    return [f"h{i}" for i in range(1, n + 1)]


def sum_type(n, leaf, pair):
    result = leaf
    for _ in range(n - 1):
        result = pair.format(leaf, result)
    return result


def program(n, rotate):
    args = ", ".join(f"h{i}: A -> A" for i in range(1, n + 1))
    domain = " | ".join(["A"] * n)

    def arm(i):
        handler = i % n + 1 if rotate else i
        return f".(p{i}) {{ h{handler}(p{i}) }}"

    rest = arm(n)
    for i in range(n - 1, 0, -1):
        value = "input" if i == 1 else f"r{i}"
        call = f"__either__({value}, {arm(i)}, {rest})"
        rest = f".(r{i}) {{ {call} }}" if i > 1 else call
    return ("mod api;\nimport __intrinsics__;\n"
            f"pub fn choose[A](input: {domain}, {args}) -> A {{ {rest} }}\n")


def check_plan(plan, n, host):
    # The published type is forall A. (A | ... | A, A -> A, ...) -> A.
    node, result, args = plan_function(plan, n + 1, 1)
    variable = {"kind": "bound", "binder": 0}
    require(node(result) == variable, f"{host} dispatch result")
    for arg in args[1:]:
        fn = node(arg)
        require(fn["kind"] == "function", f"{host} callback")
        param, = fn["slots"] if host == "python" else [fn["domain"]]
        require(node(param) == node(fn["result"]) == variable, f"{host} callback type")
    domain = node(args[0])
    if host == "python":
        require(domain["kind"] == domain["shell"]["kind"] == "sum"
                and domain["shell"]["keys"] == [f"_{i}" for i in range(n)]
                and list(map(node, domain["args"])) == [variable] * n, "python dispatch sum")
    else:
        for _ in range(n - 1):
            require(domain["kind"] == "sum" and node(domain["left"]) == variable, "java dispatch sum")
            domain = node(domain["right"])
        require(domain == variable, "java dispatch last payload")


def vector(ir, n):
    function = ir["choose"]
    args = ["input", *handlers(n)]
    stages = [{"kind": "type"}, {"kind": "value", "params": args}]
    require(function["sig"]["stages"] == stages, "serialized call stages")
    require(list(function["body"]) == ["EnrichedMatch"], "serialized dispatch")
    match = function["body"]["EnrichedMatch"]
    require(match["scrutinee"] == {"LowBoundRef": {"name": "input"}}, "serialized input")
    rows = []
    for arm in match["arms"]:
        param = arm["param"]
        require(list(arm["body"]) == ["LowClosureCall"], "serialized arm")
        call = arm["body"]["LowClosureCall"]
        require(call["args"] == [{"LowBoundRef": {"name": param}}] and not call["type_args"], arm)
        require(re.fullmatch(r"p\d+", param) and re.fullmatch(r"h\d+", call["name"]), arm)
        rows.append(f"{param[1:]},{call['name'][1:]}")
    return rows


def method_body(text, indent, signature):
    # Match the closing brace at the same indentation as the declaration.
    start = re.escape(indent + signature + " {")
    body, = one(r"^" + start + r"\n(?s:(.*?))\n" + indent + r"\}$", text)
    return body.strip()


# Consume a complete dispatch, including each use of the payload. Recover
# the called parameter from the code without consulting the source order.
def table(text, start, header_pattern, arm_pattern, end):
    require(text.startswith(start), start)
    rest = text[len(start):]
    header = re.match(r"(\d+)" + header_pattern, rest)
    require(header, rest[:200])
    pos = header.end()
    rows = [header[1]]
    pattern = re.compile(arm_pattern)
    while arm := pattern.match(rest, pos):
        rows.append(",".join(arm.group(key) for key in ("index", "param", "handler")))
        pos = arm.end()
    require(rest[pos:] == end, rest[pos:pos + 250])
    return rows


def javascript(text, n):
    params = "".join(f"const {v} = __kioDomain._0; __kioDomain = __kioDomain._1; "
                     for v in ["input", *(f"h{i}" for i in range(1, n))])
    function, _ = node_body(text, "choose", n + 1, 1)
    return table(function,
                 "(__kioDomain => { " + params +
                 f"const h{n} = __kioDomain; return (() => {{ const __sum = __kioSumPayload(input, ",
                 r"\); switch \(__sum\[0\]\) \{ ",
                 r"case (?P<index>\d+): return \(\(p(?P<param>\d+)\) => "
                 r"\(h(?P<handler>\d+)\)\(p(?P=param)\)\)\(__sum\[1\]\); ",
                 'default: throw new Error("sum payload out of bounds"); } })(); })')


def rust(text, n, shared):
    args = ", ".join(f"{h}: crate::shapes::KioFn1<A, A>" for h in handlers(n))
    converted = ", ".join("<crate::shapes::KioFn1<A, A> as crate::shapes::KioType>"
                          f"::into_stored({h}).into_raw()" for h in handlers(n))
    result = "<A as crate::shapes::KioType>::Facade"
    domain = sum_type(n, result, "crate::shapes::Sum<{}, {}>")
    ty = rust_carrier(shared)
    signature = rust_carrier(shared, f"::std::ops::Fn({', '.join([ty] * (n + 1))}) -> {ty}")
    public = f"pub fn choose<A: crate::shapes::KioType>(&self, input: {domain}, {args}) -> {result}"
    stored = sum_type(n, "A", "crate::shapes::KioSum<{}, {}>")
    first = f"<{stored} as crate::shapes::KioType>::into_stored(input).into_raw()"
    require(" ".join(method_body(text, "        ", public).split()) ==
            "let __kio_pkg = crate::__kio_from_shared(self.__host.clone()); "
            "<A as crate::shapes::KioType>::unpack_value(crate::shapes::KioStoredValue::from_raw("
            f"(crate::__kio_runtime::from_any::<{signature}>(__kio_pkg.__mod_api_choose()))"
            f"({first}, {converted})).assume_type())", "rust dispatch arguments")
    params = ", ".join(f"{v}: {ty}" for v in ["input", *handlers(n)])
    body = method_body(text, "    ", f"fn __mod_api_choose(&self) -> {ty}")
    pointer = ty.split("<", 1)[0]
    return table(body,
                 "{ let __pkg = self.clone(); { let __pkg = __pkg.clone(); "
                 f"let __f: {signature} = {pointer}::new(move |{params}| -> {ty} {{ {{ let __m: {ty} = input.clone(); "
                 "let (__variant, __payload) = crate::__kio_runtime::sum_payload(__m, ",
                 r"\); match __variant \{ ",
                 r"(?P<index>\d+) => \{ let p(?P<param>\d+): " + re.escape(ty) +
                 r" = __payload\.clone\(\); crate::__kio_runtime::call_unary\("
                 r"h(?P<handler>\d+)\.clone\(\), p(?P=param)\.clone\(\)\) \}, ",
                 '_ => unreachable!("kio erased body: invalid sum variant") } } }); '
                 'crate::__kio_runtime::as_any(__f) } }')


def swift(text, ffi, n):
    args = ", ".join(f"_ {h}: @escaping (A) -> A" for h in handlers(n))
    converted = ", ".join(f"(({h} as (A) -> A) as Any)" for h in handlers(n))
    domain = sum_type(n, "T0", "Probe::Sum<{}, {}>")
    require(f"public typealias ChooseInput<T0> = {domain}" in map(str.strip, ffi.splitlines()),
            "swift dispatch domain")
    public = f"public func choose<A>(_ input: Probe::Package<H>.Api.ChooseInput<A>, {args}) -> A"
    call = method_body(text, "\t", public)
    first = f"((input as {sum_type(n, 'A', 'Probe::Sum<{}, {}>')}) as Any)"
    apply = (", as: (any __KioFunctionWitness).self).invoke(__kioAdvance(self.__kio_pkg."
             f"__kio_mod_api_choose(), __KioNativeWitness<A>()), __kioProduct([{first}, {converted}], [")
    recipe, slots = one(r"^return __kioChecked\(__kioChecked\((.*)" + re.escape(apply) +
                        r"(.*)\]\)\), as: \(A\)\.self\)$", call)
    native = {"__KioNativeWitness<A>()": "A"}
    payload = "A"
    for _ in range(n - 1):
        payload = ("Sum", "A", payload)
    arguments = [payload] + [("Function", "A", "A")] * n
    swift_arrow(recipe, native, arguments, "A", "swift dispatch invocation")
    parts = re.split(r"(?<=\}\(\)), ", slots)
    require([swift_witness(part, native, "swift input witness") for part in parts] == arguments,
            "swift dispatch inputs")
    for i, types in [(1, arguments), (2, ["A"])]:
        code, = one(rf"^\s*private static func __kioRecipe_api_{i}\(_ w0: any __KioTypeWitness\) "
                    r"-> any __KioTypeWitness \{ return (.*) \}$", text)
        swift_arrow(code, {"w0": "A"}, types, "A", "swift dispatch witness")
    params = "".join(f"let k_{v}: Any = kioProductSlot(__kio_domain1, {i}, {n + 1}); _ = k_{v}; "
                     for i, v in enumerate(["input", *handlers(n)]))
    body = method_body(text, "\t", "func __kio_mod_api_choose() -> Any")
    return table(body,
                 "return __kioChecked(Self.__kioRecipe_api_0(), as: (any __KioForallWitness).self)"
                 ".construct { __kio_binder0 in return __kioChecked(Self.__kioRecipe_api_1(__kio_binder0), "
                 "as: (any __KioFunctionWitness).self).construct { __kio_domain1 in " + params + "return { () -> Any in let __m = k_input; "
                 "let (__variant, __payload) = kioSumPayload(__m, ",
                 r"\); switch __variant \{ ",
                 r"case (?P<index>\d+): let k_p(?P<param>\d+) = __payload; _ = k_p(?P=param); "
                 r"return \{ \(\) -> Any in let __kioCallee: Any = k_h(?P<handler>\d+); "
                 r"let __kioArgument: Any = __kioProduct\(\[k_p(?P=param)\], \[__kio_binder0\]\); "
                 r"return __kioChecked\(Self\.__kioRecipe_api_2\(__kio_binder0\), "
                 r"as: \(any __KioFunctionWitness\)\.self\)\.invoke\(__kioCallee, __kioArgument\) \}\(\); ",
                 'default: Swift::fatalError("kio erased body: invalid sum variant") } }() } }')


def go_sum(adapter, n, row_type, ty, value):
    row = adapter.fresh(r"type (__kio_\w+) = " + re.escape(row_type))
    source = adapter.bind(ty, value)
    total = adapter.declare("any")
    variant = adapter.bind("kioCaseMarker", f"{source}.Case()")
    selected = adapter.fresh(r"switch (__kio_\w+) := " + variant + r"\.\(type\) \{")
    for i in range(n):
        adapter.expect(f"case KioSum_K{i}_Case[{row}, KioT0]:")
        payload = adapter.bind("KioT0", f"{selected}.Value()")
        packed = adapter.pack(payload)
        adapter.expect(f"{total} = kioSumInject({packed}, {i}, {n})")
    adapter.expect("default:")
    adapter.expect('panic("kio internal: foreign facade sum case")')
    adapter.expect("}")
    return adapter.bind("any", total)


def go_callback(adapter, value):
    handler = adapter.bind("func(KioT0) KioT0", value)
    stored = adapter.declare("any")
    start = f"{stored} = kioDeferredNative({handler}, func(_, _ any) any {{ return func("
    param = adapter.fresh(re.escape(start) + r"(__kio_\w+) any\) any \{")
    argument = adapter.unpack("KioT0", param)
    answer = adapter.bind("KioT0", f"{handler}({argument})")
    result = adapter.pack(answer)
    adapter.expect(f"return {result}")
    adapter.expect("} })")
    return stored


def go(text, n):
    family = f"KioFacade_Sum_K{n}_" + "".join(f"P{i}_" for i in range(n))
    row = ("Sum" if n == 2 else family) + "_Row[{}]"

    def domain(args):
        return f"Sum[{args}]" if n == 2 else f"KioSum[{row.format(args)}]"

    inputs = ", ".join(["A"] * n)
    args = ", ".join(f"{h} func(A) A" for h in handlers(n))
    public = f"func (ns Api) Choose[A any](input {domain(inputs)}, {args}) A"
    adapter = GoAdapter(method_body(text, "", public), ["A"])
    require(adapter.method == "mod_api_choose", "go dispatch method")
    aliases = ", ".join(["KioT0"] * n)
    given = adapter.bind(domain(aliases), "input")
    callbacks = [adapter.bind("func(KioT0) KioT0", h) for h in handlers(n)]
    first = go_sum(adapter, n, row.format(aliases), domain(aliases), given)
    adapter.finish([first, *(go_callback(adapter, f) for f in callbacks)], "A")
    params = ", ".join(["k_input_0 any", *(f"k_h{i}_{i} any" for i in range(1, n + 1))])
    result, src, tag, payload = n + 1, n + 2, n + 3, n + 4
    body = method_body(text, "", "func (pkg *Package) mod_api_choose() any")
    return table(" ".join(body.split()),
                 f"return any(func({params}) any {{ "
                 f"var __kio_v{result} any var __kio_v{src} any __kio_v{src} = k_input_0 "
                 f"__kio_variant{tag}, __kio_payload{payload} := kioSumPayload(pkg.host, __kio_v{src}, ",
                 rf"\) switch __kio_variant{tag} \{{ ",
                 r"case (?P<index>\d+): (?P<local>k_p(?P<param>\d+)_\d+) := "
                 rf"__kio_payload{payload} _ = (?P=local) var (?P<tmp>__kio_v(?!{result} )\d+) any "
                 rf"(?P=tmp) = (?P=local) __kio_v{result} = kioDeferredBodyValue\(pkg.host, "
                 r"k_h(?P<handler>\d+)_(?P=handler)\)\.\(func\(any\) any\)\((?P=tmp)\) ",
                 'default: panic("kio erased body: invalid sum variant") } return '
                 f'__kio_v{result} }})')


def check_shadow(text, n):
    # The call can receive the right payload, yet store its result in a
    # shadowing local. Make the first Go arm do precisely that.
    temporary, = re.findall(r"case 0:\s+k_p1_\d+ := __kio_payload\d+\s+_ = k_p1_\d+\s+var (__kio_v\d+) any", text)
    shadow, uses = re.subn(rf"\b{temporary}\b", f"__kio_v{n + 1}", text)
    require(uses == 3, f"expected a declaration, write and read of {temporary}")
    require(shadow != text, "Go temporary already shadows result")
    try:
        go(shadow, 3)
    except ValueError:
        return
    raise ValueError("Go case variable hid the outer result")


def haskell_input(n):
    # Each nested Either pattern must rebuild the same path to the payload.
    arms = []
    for i in range(n):
        path = "Right (" * i + ("Left {}" if i < n - 1 else "{}") + ")" * i
        arms.append(path.format("__hc0") + " -> (let { __hs = __hc0 } in __hs `seq` (("
                    + path.format("__hs") + "))); ")
    return "kioEval (case (arg0) of { " + "".join(arms) + " })"


def haskell(text, api, n):
    domain = sum_type(n, "t_a", "(Either {} {})")
    params = " -> ".join(["(t_a -> m t_a)"] * n)
    signature = ("choose :: forall h m (t_a :: Probe.KioStandardDataKind.Type). "
                 f"(Root.HostTypes h, Monad m) => Root.Package h m -> {domain} -> {params} -> m t_a")
    require(signature in api.splitlines() and "choose = Core.export__api__choose" in api.splitlines(),
            "haskell dispatch export")
    entry = "export__api__choose _pkg arg0 " + " ".join(f"arg{i}" for i in range(1, n + 1))
    values = " ".join(f"__ea{i}" for i in range(n + 1))
    target, = re.findall(r"^(mod_\w+__api__choose) _pkg @t_a k_input ", text, re.MULTILINE)
    call, = re.findall(r"^" + entry + r" = (.*)$", text, re.MULTILINE)
    binding = (r"kioEval (let { __hfun0 = arg%d } in __hfun0 `seq` ((\__hfd0 -> "
               r"kioEval __hfd0 $ \__hfa0_0 -> ((__hfun0) __hfa0_0)))) $ \__ea%d -> ")
    callbacks = "".join(binding % (i, i) for i in range(1, n + 1))
    require(call == haskell_input(n) + r" $ \__ea0 -> " + callbacks + f"{target} _pkg @t_a {values}",
            "haskell dispatch arguments")
    params = " ".join(f"k_h{i}" for i in range(1, n + 1))
    start = "__api__choose _pkg @t_a k_input " + params + r" = (kioEval k_input $ \__m0 -> "
    require(text.count(start) == 1, start)
    value = text.split(start)[1].splitlines()[0]
    invoke = r"\(\(\(kioEval k_p(\d+) \$ \\(__m\d+) -> k_h(\d+) \2\)\)\)"
    left = re.compile(r"\(case \((?:__m0|__r)\) of \{ Left k_p\d+ -> " + invoke + r"; Right __r -> \(")
    rows = []
    pos = 0
    while arm := left.match(value, pos):
        src = "__r" if rows else "__m0"
        require(arm[0].startswith(f"(case ({src}) of {{ Left k_p{arm[1]} -> "), arm[0])
        rows.append(f"{arm[1]},{arm[3]}")
        pos = arm.end()
    last = re.match(r"\(let \{ k_p\d+ = __r \} in k_p\d+ `seq` " + invoke, value[pos:])
    require(last and last[0].startswith(f"(let {{ k_p{last[1]} = __r }} in k_p{last[1]} `seq` "), value)
    require(value[pos + last.end():] == ")" + ") })" * len(rows) + ")", value)
    return rows + [f"{last[1]},{last[3]}"]


def python_declaration(stub, n):
    args = ", ".join(f"{h}: ChooseH{i}[_A]" for i, h in enumerate(handlers(n), 1))
    require(f"    def choose(self, input: ChooseInput[_A], {args}, /) -> _A: ..." in stub.splitlines(),
            "python dispatch signature")
    aliases = dict(re.findall(r"^(\w+): __kio_typing__\.TypeAlias = (.+)$", stub, re.MULTILINE))
    for i in range(1, n + 1):
        require(aliases.get(f"ChooseH{i}") == "KioFn[_A, _A]", "python dispatch callback")
    cases = {name: (tag, value) for name, tag, value in re.findall(
        r"^class (\w+)\(__kio_typing__\.TypedDict, __kio_typing__\.Generic\[_A\]\):\n"
        r"    tag: __kio_typing__\.Literal\['(\w+)'\]\n    value: (.+)$", stub, re.MULTILINE)}
    domain = aliases.get("ChooseInput")
    for _ in range(n - 1):
        pair = re.fullmatch(r"(\w+)\[_A\] \| (\w+)\[_A\]", domain or "")
        require(pair, "python dispatch sum")
        left, right = pair.groups()
        if left in aliases:
            alias = re.fullmatch(r"(\w+)\[_A\]", aliases[left])
            require(alias, "python dispatch alias")
            left = alias[1]
        require(cases.get(left) == ("left", "_A"), "python dispatch left")
        tag, domain = cases.get(right, (None, None))
        require(tag == "right", "python dispatch right")
    require(domain == "_A", "python dispatch last payload")


def read(text, n):
    js, ts, decl, py, stub, source, jvm, native = public_entries(text, ["choose"], structural=True)
    yield "js", javascript(js, n)
    domain = sum_type(n, "A", "({{ _0: {} }} | {{ _1: {} }})")
    args = ", ".join(f"{h}: ProbeCallable<A, A>" for h in handlers(n))
    require(decl.strip() == f"choose: <A>(input: {domain}, {args}) => A;", "ts dispatch declaration")
    yield "ts", javascript(ts, n)
    python_declaration(stub, n)
    python, sites, paths = py
    require(list(sites) == ["choose"] and paths == {"api.choose": ["api", "choose"]},
            "python dispatch export")
    check_plan(sites["choose"], n, "python")
    yield "python", vector(python, n)
    java, plans = jvm
    index = java["choose"]["value_plan"]
    require(type(index) is int and 0 <= index < len(plans), "java dispatch plan")
    check_plan(plans[index], n, "java")
    params = ", ".join(f"Shapes.Fn1<A, A> {h}" for h in handlers(n))
    args = ", ".join(handlers(n))
    domain = sum_type(n, "A", "Shapes.Sum<{}, {}>")
    require('this.__fn_choose = (KioRuntime.KioFn) __node.get("choose");' in source
            and method_body(source, "    ", f"public <A> A choose({domain} input, {params})")
            == f"return ((A) __fn_choose.call(input, {args}));",
            "java dispatch arguments")
    yield "java", vector(java, n)
    yield "go", go(*native["go"], n)
    for host in ("rust", "rust-shared"):
        crate, shared = native[host]
        yield host, rust(crate, n, shared)
    yield "swift", swift(*native["swift"], text("swift/ffi.swift"), n)
    api, core = native["haskell"]
    yield "haskell", haskell(core, api, n)


def check_exports(text, n):
    # Keep the dispatch unchanged. Challenge its reachability, type
    # information, incoming arguments and the result seen by the caller.
    for path, before, after in [
        *((f"{host}/probe.js", "_0: __kioExportArg1,", "_0: __kioExportArg2,") for host in ("js", "ts")),
        *((f"{host}/probe.js", "const choose = __kioPoly(() => ",
           "const choose = __kioPoly(() => (d => d._1._1._0(d._0._0)) || ") for host in ("js", "ts")),
        *((f"{host}/probe.js", "})(); }));", "})(); }) && (d => d._1._1._0(d._0._0)));")
          for host in ("js", "ts")),
        *((f"{host}/src/lib.rs", "let __pkg = self.clone(); { let __pkg",
           'let __pkg = self.clone(); panic!("bypassed"); { let __pkg') for host in ("rust", "rust-shared")),
        ("swift/pkg.swift", "return __kioChecked(Self.__kioRecipe_api_0(),",
         "return 0\n\t\treturn __kioChecked(Self.__kioRecipe_api_0(),"),
        ("go/pkg.go", "mod_api_choose() any {\n", "mod_api_choose() any {\n\treturn nil\n"),
        ("python/src/probe/__init__.py", '"stages":[{"kind":"type"},', '"stages":['),
        ("java/probe/Probe.java", r'\"stages\":[{\"kind\":\"type\"},', r'\"stages\":['),
        ("haskell/Probe/Internal/Core.hs", r" = (kioEval k_input $ \__m0 -> ",
         r" = undefined `seq` (kioEval k_input $ \__m0 -> "),
        *((f"{host}/src/lib.rs", "let __kio_pkg = crate::__kio_from_shared(",
           'panic!("bypassed"); let __kio_pkg = crate::__kio_from_shared(') for host in ("rust", "rust-shared")),
        ("swift/pkg.swift", "return __kioChecked(__kioChecked({", "fatalError()\n\t\treturn __kioChecked(__kioChecked({"),
        ("swift/pkg.swift", "__kioSumType(__kioType0, __kioType3); return __kioType4 }(),",
         "__kioSumType(__kioType0, __kioType3); return __kioType3 }(),"),
        ("swift/pkg.swift", "__kioFunctionType(__kioType0, __kioType1); return __kioType2 }() }",
         "__kioProductType(__kioType0, __kioType1); return __kioType2 }() }"),
        ("go/pkg.go", "\n\treturn __kio_facade_value38\n", "\n\treturn h1(h2(__kio_facade_value38))\n"),
        ("go/pkg.go", "\n\ttype KioT0 = A\n", '\n\tpanic("bypassed")\n\ttype KioT0 = A\n'),
        ("go/pkg.go", "type KioT0 = A", "type KioT0 = A\n\th1 = h2"),
        ("go/pkg.go", "return __kio_facade_value23", "return __kio_function_param20"),
        ("ts/probe.d.ts", "choose: <A>", "other: <A>"),
        ("python/src/probe/_kio_stub_0000.pyi", "def choose(", "def other("),
        ("python/src/probe/_kio_stub_0000.pyi", "value: _Left[_A] | _Right[_A]", "value: _A"),
        ("python/src/probe/__init__.py", '["api","choose"]', '["api","other"]'),
        ("python/src/probe/__init__.py", '"kind":"value","slots":[3,6,9,12]', '"kind":"value","slots":[3,3,9,12]'),
        ("java/probe/Probe.java", r'\"domain\":17', r'\"domain\":7'),
        ("java/probe/Probe.java", " A choose(", " A other("),
        ("java/probe/Probe.java", "call(input, h1, h2", "call(input, h2, h2"),
        ("go/pkg.go", " = ns.pkg.mod_api_choose", " = ns.pkg.mod_api_other"),
        ("go/pkg.go", "argument4 = h1", "argument4 = h2"),
        ("go/pkg.go", ", 0, 3)", ", 1, 3)"),
        *((f"{host}/src/lib.rs", "into_stored(h1)", "into_stored(h2)") for host in ("rust", "rust-shared")),
        *((f"{host}/src/lib.rs", "pub fn choose<", "pub fn other<") for host in ("rust", "rust-shared")),
        ("swift/pkg.swift", "public func choose<", "public func other<"),
        ("swift/ffi.swift", "ChooseInput<T0> = Probe::Sum", "ChooseInput<T0> = Probe::Product"),
        ("haskell/Probe/Modules/Api.hs", "choose = Core.export__api__choose", "choose = Core.export__api__other"),
        ("swift/pkg.swift", "((h1 as ", "((h2 as "),
        ("haskell/Probe/Internal/Core.hs", "in __hs `seq` ((Left __hs))", "in __hs `seq` ((Right (Left __hs)))"),
        ("haskell/Probe/Internal/Core.hs", "let { __hfun0 = arg1 }", "let { __hfun0 = arg2 }"),
        ("haskell/Probe/Internal/Core.hs", r"((__hfun0) __hfa0_0)))) $ \__ea1",
         r"((arg2) __hfa0_0)))) $ \__ea1"),
    ]:
        original = text(path)
        require(original.count(before) == 1, (path, before))
        changed = original.replace(before, after)
        try:
            list(read(lambda name: changed if name == path else text(name), n))
        except ValueError:
            continue
        raise ValueError(f"undetected dispatch adapter change in {path}: {before} to {after}")


def packages(work, kio):
    for n in (2, 3, 5, 11, 17):
        for rotate in (False, True):
            package = work / f"choice-{n}-{int(rotate)}"
            out = build_hosts(package, kio, program(n, rotate))

            def text(name):
                return (out / name).read_text(encoding="utf-8")

            rows = list(read(text, n))
            check_readers(kio, package.name, (name for name, _ in rows))
            for language, pieces in rows:
                yield n, language, pieces
            if n == 3 and not rotate:
                check_shadow(text("go/pkg.go"), n)
                check_exports(text, n)
