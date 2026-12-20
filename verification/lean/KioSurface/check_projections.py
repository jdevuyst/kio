"""Read public types and selected input slots independently from real builds.

These readers recognize the straight-line projection forms in this comparison.
Refuse an unfamiliar form rather than inferring a result from the Kio source.
"""
import re
import subprocess
import sys
from pathlib import Path

from host_packages import (GoAdapter, build_hosts, check_inventory_controls, check_readers,
                           java_ir, node_body, node_factory,
                           one, plan_function, public_entries, rebuild_hosts, require, rust_carrier,
                           swift_arrow)


def positions(names, ret, args):
    require(len(set(names)) == len(names) and set(names) == set(args), (names, args))
    return [names.index(t) for t in [ret, *args]]


def slot(names, use, width):
    require(len(set(names)) == len(names) == width, names)
    return names.index(use)


def parameters(text, sep=": "):
    pairs = [p.split(sep) for p in text.split(", ")]
    require(all(len(p) == 2 for p in pairs), text)
    return [p[0] for p in pairs], [p[1] for p in pairs]


def javascript(js, name, n, quantifiers):
    body, stages = node_body(js, name, n, quantifiers)
    bindings, used = one(r"^\(__kioDomain => \{ (.*)return (\w+); \}\)$", body)
    variables = re.findall(r"const (\w+) =", bindings)
    require(bindings == "".join(f"const {v} = __kioDomain._0; __kioDomain = __kioDomain._1; "
                                for v in variables[:-1]) + f"const {variables[-1]} = __kioDomain; ", body)
    require("__kioDomain" not in variables, "js shadowed domain")
    return slot(variables, used, n), stages


def typescript(text, name):
    formals, args, ret = one(rf"^    {name}: <([^>]+)>\(([^)]*)\) => (\w+);$", text)
    return positions(formals.split(", "), ret, parameters(args)[1])


def bound(function, n, quantifiers, decl):
    sig = function["sig"]
    *stages, body = sig["stages"]
    require(stages == [{"kind": "type"}] * quantifiers and body["kind"] == "value", "serialized stages")
    values = [p["Value"] for p in sig["params"] if "Value" in p]
    require(body["params"] == [v["name"] for v in values], body)
    refs = [function["ret"], *(v["ty"] for v in values)]
    for t, binder in zip(refs, decl, strict=True):
        require(t["TypeVar"]["id"] == f"fn:api:{function['name']}\x00{binder}", t)
    return slot(body["params"], function["body"]["LowBoundRef"]["name"], n), len(stages)


def read_plan(plan, width, quantifiers):
    node, result, args = plan_function(plan, width, quantifiers)

    def binder(i):
        var = node(i)
        require(var["kind"] == "bound", var)
        return var["binder"]

    return [binder(result), *map(binder, args)]


def python_decl(stub, name):
    args, ret = one(rf"def {name}\(self, (.*), /\) -> (\w+):", stub)
    types = parameters(args)[1]
    # Python infers TypeVars from the arguments. Recover their identities,
    # including the suffixes that distinguish binders from other functions.
    names = sorted(set(types))
    for letter, var in zip("ABCD", names):
        require(re.fullmatch(f"_{letter}(_[0-9]+)?", var) and
                f"{var} = __kio_typing__.TypeVar('{var}')" in stub, var)
    return positions(names, ret, types)


def java_stages(text, functions, plans, signatures):
    # Identify the three factories by their interfaces, independently of
    # their generated names, plan numbers and order of registration.
    def stage(parameters, result):
        return one(r"^  interface KioStage_(\w+)" + re.escape(parameters) +
                   r" \{\n    public <KioType> " + re.escape(result) +
                   r" advance\(\);", text)[0]

    simple = stage("", "Shapes.Fn1<KioType, KioType>")
    nested = stage("<KioCaptured_0, KioCaptured_1>",
                   "Shapes.Fn1<Shapes.Product<KioCaptured_0, KioType>, KioCaptured_1>")
    outer = stage("", f"Shapes.KioStage_{nested}<KioType, KioType>")
    for tag in (simple, nested, outer):
        carrier = f"KioStage_{tag}" + ("<java.lang.Object, java.lang.Object>" if tag == nested else "")
        factory, = one(rf"^  private static final class Factory_{tag} implements "
                       r"KioRuntime\.StageFactory \{\n((?:    .*\n)+)  \}", text)
        require(f"return new {carrier}() {{" in factory and
                f"return (({carrier}) value).<java.lang.Object>advance();" in factory, tag)

    require(functions.keys() == signatures.keys(), "unexpected stage declarations")
    expected = {}
    for name, arity in signatures.items():
        i = functions[name]["value_plan"]
        require(0 <= i < len(plans), i)
        plan = plans[i]
        node = plan["root"]
        for binder, tag in enumerate([simple] if arity == 1 else [outer, nested]):
            require(0 <= node < len(plan["uses"]), node)
            step = plan["uses"][node]
            require(step["kind"] == "forall" and step["binder"] == binder, step)
            require(expected.setdefault((i, node), tag) == tag, (name, i, node))
            node = step["result"]
        require(0 <= node < len(plan["uses"]) and plan["uses"][node]["kind"] == "function", name)

    calls, = one(r"var stages = new java\.util\.HashMap.*;\n((?:    .*\n)+?)"
                 r"    return java\.util\.Map\.copyOf\(stages\);", text)
    registered = {}
    for call in calls.splitlines():
        block, = one(r"^    registerStages(\d+)\(stages\);$", call)
        rows, = one(rf"^  private static void registerStages{block}\(.*\) \{{\n"
                    r"((?:    .*\n)+)  \}", text)
        for row in rows.splitlines():
            i, j, tag = one(r"^    stages\.put\(KioRuntime\.stageKey\((\d+), (\d+)\), "
                            r"Factory_(\w+)\.INSTANCE\);$", row)
            key = (int(i), int(j))
            require(key not in registered and expected.get(key) == tag, row)
            registered[key] = tag
    require(registered == expected, expected.keys() - registered.keys())


def check_java_stages(package, kio):
    # Pass the current 128-entry block boundary. Reuse one complete plan
    # at a different source span and share factories across binder names.
    package.mkdir()
    lines = ["mod api;", "pub fn alias[A0](x: A0) -> A0 { x }"]
    signatures = {"alias": 1}
    for i in range(132):
        lines.append(f"pub fn keep{i}[A{i}](x: A{i}) -> A{i} {{ x }}")
        signatures[f"keep{i}"] = 1
        if i % 9 == 0:
            lines.append(f"pub fn other{i}[A{i}][B](x: A{i}, _y: B) -> A{i} {{ x }}")
            signatures[f"other{i}"] = 2
    (package / "api.kio").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (package / "probe.pkg.kio").write_text(
        'pkg probe; build { target java { out "out/"; }; } bridge { api; }\n', encoding="utf-8")
    subprocess.run([kio, "build", "--no-cache"], cwd=package, check=True)
    root = package / "out/probe"
    functions, plans = java_ir((root / "Probe.java").read_text(encoding="utf-8"),
                               (root / "KioRuntime.java").read_text(encoding="utf-8"))
    require(functions["alias"]["value_plan"] == functions["keep0"]["value_plan"],
            "expected a shared body plan")
    text = (root / "Shapes.java").read_text(encoding="utf-8")
    java_stages(text, functions, plans, signatures)
    # Calling a different stage at the same key can compile. Check that
    # the reader detects this independently of the source declarations.
    lines = text.splitlines(keepends=True)
    rows = [i for i, line in enumerate(lines) if "stages.put(" in line]
    first = rows[0]
    other = next(i for i in rows if lines[i].split(", Factory_")[1] !=
                 lines[first].split(", Factory_")[1])
    wrong = lines[first].split(", Factory_")[0] + ", Factory_" + lines[other].split(", Factory_")[1]
    for replacement in ["", wrong, lines[other]]:
        bad = text.replace(lines[first], replacement, 1)
        try:
            java_stages(bad, functions, plans, signatures)
        except ValueError:
            continue
        raise ValueError("accepted a missing, incorrect or repeated Java stage")
    print(f"Checked Java stage factories for {len(signatures)} exports and {len(plans)} plans.")


def java_decl(text, name):
    keys, ret, args, cast, call = one(
        rf"public <([^>]+)> (\w+) {name}\(([^)]*)\) {{\s+return \(\((\w+)\) __fn_{name}\.call\(([^)]*)\)\);", text)
    types, names = parameters(args, " ")
    require(ret == cast and names == call.split(", ") and
            f'__fn_{name} = (KioRuntime.KioFn) __node.get("{name}");' in text, name)
    return positions(keys.split(", "), ret, types)


def rust(text, shared, name, n):
    formals, args, ret, call = one(
        rf"pub fn {name}<(.*)>\(&self, (.*)\) -> (\w+) \{{\n"
        r" +let __kio_pkg = crate::__kio_from_shared\(self\.__host\.clone\(\)\);\n(.*)$", text)
    types = re.findall(r"(\w+): crate::shapes::KioType\b", formals)
    reps = re.findall(r"(\w+): crate::shapes::KioRepresentation<(\w+)>", formals)
    names, params = parameters(args)
    values = {v: t for v, t in reps}
    require(len(values) == len(types), name)
    # The method itself consumes the first type argument. Further
    # applications must recover the exact trait object stored at each step.
    raw = rust_carrier(shared)

    def closure(arity):
        domain = ", ".join([raw] * arity)
        return rust_carrier(shared, f"::std::ops::Fn({domain}) -> {raw}")

    carriers = [closure(0)] * (len(types) - 1) + [closure(n)]
    current = f"__kio_pkg.__mod_api_{name}()"
    for carrier in carriers[:-1]:
        current = f"(crate::__kio_runtime::from_any::<{carrier}>({current}))()"
    require(call.count("crate::__kio_runtime::from_any::<") == len(types), "rust type stages")
    representation = "crate::shapes::__kio_type_private::Representation"
    given = ", ".join(f"<{t} as {representation}<{values[t]}>>::into_stored({p}).into_raw()"
                      for p, t in zip(names, params))
    require(call.strip() == f"<{ret} as {representation}<{values[ret]}>>::unpack_value("
            f"crate::shapes::KioStoredValue::from_raw((crate::__kio_runtime::from_any::"
            f"<{carriers[-1]}>({current}))({given})).assume_type())", "rust carrier recovery")
    line, = one(rf"fn __mod_api_{name}\(&self\).*\n(.*)$", text)
    bound_names, use = one(r"move \|([^|]+)\| -> [^{}]+ \{ (\w+)\.clone\(\) \}", line)
    require(line.count("move || -> ") == len(types) - 1, "rust type closures")
    # After the return expression every stage must erase the local
    # function just constructed. Erasing unit also compiles.
    require(re.findall(r"let __f: (.*?) = ", line) == carriers, "rust carrier storage")
    erase = " }); crate::__kio_runtime::as_any(__f) }"
    require(line.endswith(f"{{ {use}.clone()" + erase * len(types) + " }"), "rust carrier return")
    bindings = parameters(bound_names)[0]
    decl = positions(types, values[ret], [values[t] for t in params])
    return slot(bindings, use, n), 1 + line.count("move || -> "), decl


def swift(text, name, n):
    formals, args, ret, call = one(
        rf"public func {name}<(.+)>\((.+)\) -> (\w+) \{{\n(.*)$", text)
    names, params = parameters(args.replace("_ ", ""))
    types = formals.split(", ")
    native = {f"__KioNativeWitness<{t}>()": t for t in types}
    recipe, = one(r"^\s*return __kioChecked\(__kioChecked\((.*), as: \(any __KioFunctionWitness\)"
                  r"\.self\)\.invoke\(", call)
    swift_arrow(recipe, native, params, ret, "swift invocation witness")
    current = f"self.__kio_pkg.__kio_mod_api_{name}()"
    for t in types:
        current = f"__kioAdvance({current}, __KioNativeWitness<{t}>())"
    require(f".invoke({current}, __kioProduct(" in call, "swift type stages")
    args = ", ".join(f"(({arg} as {t}) as Any)" for arg, t in zip(names, params))
    witnesses = ", ".join(f"__KioNativeWitness<{t}>()" for t in params)
    require(call.endswith(f".invoke({current}, __kioProduct([{args}], [{witnesses}])), as: ({ret}).self)"),
            "swift product witnesses")
    line, = one(rf"func __kio_mod_api_{name}\(\).*\n(.*)$", text)
    stages = re.findall(r"Self\.(__kioRecipe_api_\d+)\(([^)]*)\), as: \(any __Kio(Forall|Function)Witness\)"
                        r"\.self\)\.construct \{ (\w+) in", line)
    require([kind for _, _, kind, _ in stages] == ["Forall"] * len(types) + ["Function"],
            "swift type closures")
    binders = []
    for _, captures, _, binder in stages:
        require(captures == ", ".join(binders) and binder not in binders, "swift captures")
        binders.append(binder)
    definition = stages[-1][0]
    inputs, body = one(rf"private static func {definition}\(([^)]*)\) -> any __KioTypeWitness "
                       r"\{ return (.*) \}$", text)
    bind, kinds = parameters(inputs.replace("_ ", ""))
    require(kinds == ["any __KioTypeWitness"] * len(types) and len(set(bind)) == len(types),
            "swift recipe parameters")
    swift_arrow(body, dict(zip(bind, types)), params, ret, "swift construction witness")
    bindings = re.findall(r"let (\w+): Any = kioProductSlot\((\w+), (\d+), (\d+)\)", line)
    domain, = one(r"__KioFunctionWitness\).self\).construct \{ (\w+) in", line)
    require([(v, int(i), int(m)) for _, v, i, m in bindings] ==
            [(domain, i, n) for i in range(n)], line)
    use, = one(r"return (\w+)(?: \})+$", line)
    return slot([b[0] for b in bindings], use, n), call.count("__kioAdvance("), positions(types, ret, params)


def go_projection(text, name, n):
    formals, args, ret, block = one(
        rf"func \(ns Api\) {name.capitalize()}\[(.+)\]\((.+)\) (\w+) \{{\n([^}}]+)\}}", text)
    names, params = parameters(args, " ")
    types, constraints = parameters(formals, " ")
    require(constraints == ["any"] * len(types), formals)
    adapter = GoAdapter(block, types)
    given = [adapter.bind(adapter.alias[t], p) for p, t in zip(names, params, strict=True)]
    adapter.finish([adapter.pack(x) for x in given], ret)
    method = adapter.method
    body, = one(rf"^func \(pkg \*Package\) {method}\(\) any \{{\n((?s:.*?))\n\}}$", text)
    body = " ".join(body.split())
    prefix = "return any(func() any { " * (len(types) - 1)
    require(body.startswith(prefix), "go type closures")
    match = re.fullmatch(r"return any\(func\(([^)]+)\) any \{ var (\w+) any \2 = (\w+) return \2" +
                         re.escape(" })" * len(types)), body[len(prefix):])
    require(match, "go projection body")
    bound, carriers = parameters(match[1], " ")
    require(carriers == ["any"] * n and match[2] not in bound, "go projection parameters")
    return method, (slot(bound, match[3], n), len(types), positions(types, ret, params))


def go(text, name, n):
    method, result = go_projection(text, name, n)
    require(method == f"mod_api_{name}", name)
    return result


def haskell(module, core, name, n):
    quantifiers, args, ret = one(
        rf"^{name} :: forall h m (.+)\. .* => Root.Package h m -> (.+) -> m (\w+)$", module)
    variables = re.findall(r"\((\w+) :: ", quantifiers)
    export = f"export__api__{name}"
    require(f"{name} = Core.{export}\n" in module, name)
    arguments, call = one(rf"^{export} _pkg (.*) = (.*)$", core)
    prefix = "".join(f"kioEval {a} $ \\__ea{i} -> " for i, a in enumerate(arguments.split()))
    symbol, passed = one(rf"^{re.escape(prefix)}kioPure \((\w+__api__{name}) _pkg (.*)\)$", call)
    types = ["@" + t for t in variables]
    require(passed.split() == types + [f"__ea{i}" for i in range(n)], "haskell stage order")
    bound_names, use = one(rf"^{symbol} _pkg (.*) = (\w+)$", core)
    require(bound_names.split()[:len(types)] == types, name)
    selection = slot(bound_names.split()[len(types):], use, n)
    return selection, len(passed.split()) - n, positions(variables, ret, args.split(" -> "))


def probes(redirect=False):
    for width in range(2, 5):
        for chosen in range(width):
            types = "ABCD"[:width]
            for variant, order in enumerate([types, types[::-1], "A" * width]):
                name = f"choose{width}{chosen}{variant}"
                formals = "".join(f"[{v}]" for v in sorted(set(order)))
                args = ", ".join(f"_p{i}: {t}" for i, t in enumerate(order))
                # Change only the body of the uniform projections. No change
                # in the public names or types can reveal the substitution.
                body = (chosen + 1) % width if redirect and variant == 2 else chosen
                yield name, width, len(set(order)), f"pub fn {name}{formals}({args}) -> {order[chosen]} {{ _p{body} }}"


def entries(read):
    return public_entries(read, [p[0] for p in probes()])


def factory_controls(host):
    path = f"{host}/probe.js"
    yield path, "  const API = (() => {", "  const other = (() => {", "js factory"
    yield path, "  })();\n", "  })();\n  API.choose202 = API.choose212;\n", "js wrapper"
    yield path, " = {api: {", " = {api: {extra: __export_fn_0, ", "js properties"
    tail = "}};\n  return Object.assign"
    yield path, tail, ', ...{["choose202"]: API.choose212}' + tail, "js properties"


def check_routes(read):
    # Change only the publication route. Every body remains in its original file.
    for path, before, after, diagnostic in [
        ("ts/probe.d.ts", "      ? []\n", "      ? [extra: never]\n", "ts create"),
        ("python/src/probe/_kio_stub_0000.pyi", "def create(host: ProbeHost | None = None)",
         "def create(host: ProbeHost)", "python create"),
        ("java/probe/Probe.java", '__exports.get("api")', '__exports.get("other")', "java namespace"),
        ("go/pkg.go", "pkg.Api.pkg = pkg", "pkg.Api.pkg = nil", "go package"),
        ("haskell/Probe.hs", "HostTypes, create)", "HostTypes)", "haskell create"),
        ("swift/pkg.swift", "self.api.__kio_pkg = self", "self.api.__kio_pkg = nil", "swift package"),
        *((t + "/src/lib.rs", "pub fn create<", "fn create<", t + " create")
          for t in ("rust", "rust-shared")),
        ("haskell/Probe/Internal/Core.hs", "createProbe h = Package { pkgHost = h }",
         "createProbe h = Package { pkgHost = undefined }", "haskell package"),
        ("swift/pkg.swift", "public func create<", "func create<", "swift package"),
        ("ts/probe.d.ts", "B extends ProbeHostTypes> = never;",
         "B extends ProbeHostTypes> = unknown;", "ts create"),
        *((t + "/src/lib.rs", "__host: host.clone(),", "__host: unreachable!(),", t + " create")
          for t in ("rust", "rust-shared")),
        ("js/probe.js", "export function create(", "function create(", "js factory"),
        ("js/package.json", "./probe.js", "./missing.js", "js entry"),
        ("ts/probe.d.ts", "    choose200: ", "    extra: () => void;\n    choose200: ", "ts methods"),
        ("java/probe/Probe.java", "  public static final class Api {",
         "  public static final class Api {\n    public void extra() {}", "java methods"),
        ("go/pkg.go", "type Api struct {", "func (ns Api) Extra() {}\n\ntype Api struct {", "go methods"),
        ("swift/pkg.swift", "public final class Api {",
         "public final class Api {\n\tpublic func extra() {}", "swift methods"),
        *((t + "/src/lib.rs", "        pub fn choose200<",
           "        pub fn extra(&self) {}\n        pub fn choose200<", t + " methods")
          for t in ("rust", "rust-shared")),
        ("python/src/probe/_kio_stub_0000.pyi", "class _Probe_api:\n",
         "class _Probe_api:\n    def extra(self) -> None: ...\n", "python methods"),
        ("haskell/Probe/Modules/Api.hs", "module Probe.Modules.Api (",
         "module Probe.Modules.Api (Probe.Modules.Api.choose200, ", "haskell exports"),
        *factory_controls("js"),
        *factory_controls("ts"),
        ("ts/package.json", '"types": "./probe.d.ts",\n    "import"',
         '"types": "./hidden.d.ts",\n    "import"', "ts entry"),
        ("python/src/probe/__init__.pyi", "from ._kio_stub_0000", "from ._other", "python import"),
        ("python/src/probe/__init__.py", "_KIO_PACKAGE = _CompiledPackage(_KIO_IR)",
         '_KIO_IR["modules"][0]["module"]["items"][0]["FnDef"]["body"]["LowBoundRef"]["name"] = "_p1"\n'
         '_KIO_PACKAGE = _CompiledPackage(_KIO_IR)', "python package handoff"),
        ("python/src/probe/__init__.py", "_KIO_IR = json.loads(", "_KIO_IR = dict(",
         "python decoder for _KIO_IR"),
        ("python/src/probe/__init__.py", "_KIO_IR = json.loads(",
         "json.loads = lambda _: {}\n_KIO_IR = json.loads(", "python package handoff"),
        ("python/src/probe/__init__.py", "self.ir = ir\n", "self.ir = {}\n", "python interpreter"),
        ("java/probe/Probe.java", "return out.toString();",
         r'return out.toString().replace("\"LowBoundRef\":{\"name\":\"_p0\"", "\"LowBoundRef\":{\"name\":\"_p1\"");',
         "java IR builder"),
        *(("java/probe/Probe.java", f"createPackage(KIO_IR_JSON, {host}", f'createPackage("{{}}", {host}',
           "java package handoff") for host in ("__hostRecord(host)", "new KioRuntime.KioObject()")),
        ("java/probe/KioRuntime.java", "Json.parseObject(irJson)", 'Json.parseObject("{}")',
         "java interpreter"),
        ("java/pom.xml", "probe/**/*.java", "hidden/**/*.java", "java sources"),
        ("go/go.mod", "module probe", "module other", "go module"),
        ("haskell/probe.cabal", ", Probe.Modules.Api", "", "haskell exposure"),
        ("haskell/Probe/Modules/Api.hs", "Probe.Modules.Api.choose200", "hidden", "haskell exports"),
        ("swift/Package.swift", '"pkg.swift", ', "", "swift source"),
        *((t + "/Cargo.toml", "src/lib.rs", "src/hidden.rs", t + " entry") for t in ("rust", "rust-shared")),
    ]:
        text = read(path)
        require(text.count(before) == 1, (path, before))
        changed = text.replace(before, after)
        try:
            entries(lambda key: changed if key == path else read(key))
        except ValueError as err:
            require(str(err) == diagnostic, (path, err))
        else:
            raise ValueError(f"invisible publication change in {path}")


def check_type_stages(read, python, java):
    # Preserve the public signature and the selected slot. Bypass a type
    # application between the public method and its value call.
    def reject(label, inspect, original, changed):
        require(original != changed, f"missing stage control for {label}")
        try:
            inspect(changed)
        except ValueError as err:
            require(str(err) == label or (label == "go adapter" and str(err).startswith("go adapter expected ")),
                    (label, err))
        else:
            raise ValueError(f"invisible stage change in {label}")

    for program in (python, java):
        function = program["choose200"]
        sig = function["sig"]
        short = dict(function, sig=dict(sig, stages=sig["stages"][1:]))
        reject("serialized stages", lambda f: bound(f, 2, 2, [0, 0, 1]), function, short)

    module = read("haskell/Probe/Modules/Api.hs")
    core = read("haskell/Probe/Internal/Core.hs")
    missing = core.replace("__api__choose200 _pkg @t_a @t_b __ea0", "__api__choose200 _pkg @t_b __ea0")
    reject("haskell stage order", lambda s: haskell(module, s, "choose200", 2), core, missing)

    for host in ("js", "ts"):
        source = read(f"{host}/probe.js")
        body, = one(r"^  const choose200 = __kioPoly\(\(\) => __kioPoly\(\(\) => (.+)\)\);$", source)
        direct = re.sub(r"^  const choose200 = .+;$", f"  const choose200 = {body};",
                       source, flags=re.MULTILINE)

        def inspect_js(s):
            return javascript(node_factory(s, (p[0] for p in probes())), "choose200", 2, 2)

        reject("js type stages", inspect_js, source, direct)
        method, arg = one(r"^(  function __export_fn_\d+\((\w+), .*API\.choose200\).*)$", source)
        shadow = source.replace(method, method.replace(arg, "API"))
        reject("js shadowed module", inspect_js, source, shadow)

    for host in ("rust", "rust-shared"):
        source = read(f"{host}/src/lib.rs")
        direct = re.sub(r"\(crate::__kio_runtime::from_any::<[^\n(]+Fn\(\)[^\n(]+"
                        r"\((__kio_pkg\.__mod_api_choose200\(\))\)\)\(\)", r"\1", source)

        def inspect(s):
            return rust(s, host == "rust-shared", "choose200", 2)

        reject("rust type stages", inspect, source, direct)
        # An extra auto trait gives a different downcast key even when
        # both sides accept the same native arguments.
        line, = one(r"^(.*__kio_pkg\.__mod_api_choose200\(\).*)$", source)
        for signature in ("Fn()", "Fn(::std"):
            end = line.index(">>(", line.index(signature))
            other = line[:end] + " + ::std::marker::Unpin" + line[end:]
            reject("rust carrier recovery", inspect, source, source.replace(line, other))
        line, = one(r"(fn __mod_api_choose200\(&self\).*\n.*)$", source)
        other = line.replace("> = ::std", " + ::std::marker::Unpin> = ::std", 1)
        reject("rust carrier storage", inspect, source, source.replace(line, other))
        other = line.replace("as_any(__f)", "as_any(())", 1)
        reject("rust carrier return", inspect, source, source.replace(line, other))

    source = read("go/pkg.go")
    block, = one(r"func \(ns Api\) Choose200\[.*\{\n([^}]+)\}", source)
    early, late = re.findall(r"(__kio_type_result\d+) = ", block)
    callee, = one(rf"(__kio_value_callee\d+) = {late}$", block)
    assignment = f"{callee} = {late}"
    stale = block.replace(assignment, assignment + f"\n\t{callee} = {early}")
    invalid = block.replace(assignment, f"{callee} = {early}")
    for edit in [stale, invalid]:
        reject("go adapter", lambda s: go(s, "choose200", 2), source, source.replace(block, edit))
    header = "Choose202[A any](arg0 A, arg1 A) A {"
    swapped = source.replace(header, header + "\n\targ0, arg1 = arg1, arg0")
    reject("go adapter", lambda s: go(s, "choose202", 2), source, swapped)

    source = read("swift/pkg.swift")
    entry = "self.__kio_pkg.__kio_mod_api_choose200()"
    omitted = source.replace(f"__kioAdvance({entry}, __KioNativeWitness<A>())", entry)
    reject("swift type stages", lambda s: swift(s, "choose200", 2), source, omitted)
    swapped = source.replace("(__kio_binder0, __kio_binder1), as:", "(__kio_binder1, __kio_binder0), as:")
    reject("swift captures", lambda s: swift(s, "choose200", 2), source, swapped)

    def alter(label, line, left, right):
        changed = source.replace(line, line.replace(left, right, 1))
        reject(label, lambda s: swift(s, "choose200", 2), source, changed)

    call, = one(r"public func choose200<.*\n(.*)$", source)
    a, b = "__KioNativeWitness<A>()", "__KioNativeWitness<B>()"
    alter("swift product witnesses", call, f"[{a}, {b}]", f"[{b}, {a}]")
    alter("swift invocation witness", call, a + ";", b + ";")
    definition, = one(r"func __kio_mod_api_choose200\(\).*\n.*Self\.(__kioRecipe_api_\d+)\(", source)
    line, = one(rf"^(.*func {definition}\(.*)$", source)
    alter("swift construction witness", line, " = w0;", " = w1;")


def observe(root):
    files = {}

    def read(path):
        if path not in files:
            files[path] = (root / path).read_text(encoding="utf-8")
        return files[path]

    js, ts, decl, python, stub, source, jvm, native = entries(read)
    readers = {"go": go, "rust": rust, "rust-shared": rust, "swift": swift, "haskell": haskell}
    check_routes(read)
    py, facades, export_paths = python
    java, plans = jvm
    for f, n, quantifiers, _ in probes():
        yield "js", f, *javascript(js, f, n, quantifiers)
        yield "ts", f, *javascript(ts, f, n, quantifiers), *typescript(decl, f)
        require(export_paths[f"api.{f}"] == ["api", f], f)
        py_decl = python_decl(stub, f)
        require(read_plan(facades[f], n, quantifiers) == py_decl, f)
        yield "python", f, *bound(py[f], n, quantifiers, py_decl), *py_decl
        j_decl = java_decl(source, f)
        index = java[f]["value_plan"]
        require(type(index) is int and 0 <= index < len(plans) and read_plan(plans[index], n, quantifiers) == j_decl, f)
        yield "java", f, *bound(java[f], n, quantifiers, j_decl), *j_decl
        for host, inputs in native.items():
            check = readers[host]
            selection, stages, declaration = check(*inputs, f, n)
            yield host, f, selection, stages, *declaration
    check_type_stages(read, py, java)


def source(definitions):
    return "\n".join(["mod api;", *(text for _, _, _, text in definitions)]) + "\n"


def historical(package, kio):
    def seal(*options):
        for args in (["stage", *options], ["commit"]):
            subprocess.run([kio, "sig", *args], cwd=package, check=True, stdout=subprocess.DEVNULL)

    rows = list(probes())
    out = build_hosts(package, kio, source(rows))
    original = list(observe(out))
    for f, *_ in rows:
        check_readers(kio, f, (host for host, name, *_ in original if name == f))
    seal()

    # Both functions project a value of A from (A, A). In Go both
    # prefer Choose202. Only the original one returns the first input.
    retained = [row for row in rows if row[1] != 4]
    # Check the intermediate files too. Restoring the entire interface
    # would hide an old declaration that had never been removed.
    (package / "api.kio").write_text(source(retained), encoding="utf-8")
    seal("--force")
    rebuild_hosts(package, kio)
    public_entries(lambda key: (out / key).read_text(encoding="utf-8"),
                   [row[0] for row in retained])

    entrant = "pub fn _choose202[A](_p0: A, _p1: A) -> A { _p1 }\n"
    middle = source(retained) + entrant
    (package / "api.kio").write_text(middle, encoding="utf-8")
    seal("--force")
    rebuild_hosts(package, kio)

    def pair(directory):
        text = (directory / "go/pkg.go").read_text(encoding="utf-8")
        return [go_projection(text, key, 2) for key in ("choose202", "choose202_")]

    recorded = pair(out)
    require(recorded[0] == ("mod_api_choose202", (0, 1, [0, 0, 0]))
            and recorded[1][1] == (1, 1, [0, 0, 0]), "Go saved projection")
    # Without the record the earlier lexical contender takes the key.
    bare = build_hosts(package.parent / "unrecorded", kio, middle)
    require(pair(bare) == recorded[::-1], "Go unrecorded projections")

    restored = source(reversed(rows))
    (package / "api.kio").write_text(restored, encoding="utf-8")
    seal("--force")
    require(original == list(observe(rebuild_hosts(package, kio))),
            "declarations or bodies changed across withdrawal and restoration")
    return original


def main():
    path, root, kio = map(Path, sys.argv[1:])
    check_inventory_controls(kio)
    check_java_stages(root / "java-stages", kio)
    package = root / "projections"
    rows = historical(package, kio)
    redirect = source(reversed(list(probes(True))))
    changed = list(observe(build_hosts(root / "redirected", kio, redirect)))
    # A sealed interface preserves the caller's key, not the old body.
    (package / "api.kio").write_text(redirect, encoding="utf-8")
    subprocess.run([kio, "sig", "status"], cwd=package, check=True, stdout=subprocess.DEVNULL)
    require(changed == list(observe(rebuild_hosts(package, kio))),
            "recorded signature changed the body selected by the new build")
    # Reordering cannot affect lookup. Changing a body must be visible,
    # including for two exports with exactly the same public signature.
    layout = {f: (width, count) for f, width, count, _ in probes()}
    for normal, other in zip(rows, changed, strict=True):
        host, name, used, *signature = normal
        width, quantifiers = layout[name]
        expected = (used + 1) % width if quantifiers == 1 else used
        require(other == (host, name, expected, *signature), (normal, other))
    path.write_text("".join(" ".join(map(str, row)) + "\n" for row in rows), encoding="utf-8")
    print(f"Read declaration and body observations for {len(rows)} emitted projections.")


if __name__ == "__main__":
    main()
