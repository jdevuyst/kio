"""Read public types and selected input slots independently from real builds.

These readers recognize the straight-line projection forms in this comparison.
Refuse an unfamiliar form rather than inferring a result from the Kio source.
"""
import ast
import json
import re
import subprocess
import sys
from pathlib import Path

from host_packages import build_hosts, check_readers, rebuild_hosts, java_ir, python_ir, require, rust_carrier


def one(pattern, text):
    matches = list(re.finditer(pattern, text, re.MULTILINE))
    require(len(matches) == 1, f"expected one match, got {len(matches)} for {pattern}")
    return matches[0].groups()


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


def node_factory(source):
    # The module's shorthand properties and the public wrappers are
    # separate scopes. Read both and reject extra statements or spreads
    # that could replace a property between construction and use.
    start = """export function create(host) {
  if (host === undefined || host === null) host = {};
  const __host__ = Object.freeze({});
  const __kioNominals = __kioNominalContext([], new Map([]), __kioOpaqueIn, __kioOpaqueOut);
  const API = (() => {
"""
    require(source.count("export function create(") == 1 and start in source, "js factory")
    module, end, rest = source.partition(start)[2].partition("\n  })();\n")
    require(end, "js module")
    definitions, _, returned = module.rpartition("\n")
    record = re.fullmatch(r"  return \{ (choose\d+(?:, choose\d+)*) \};", returned)
    names = sorted(name for name, *_ in probes())
    require(record and sorted(record[1].split(", ")) == names, "js module")
    bodies = {}
    for line in definitions.splitlines():
        if line:
            item = re.fullmatch(r"  const (choose\d+) = (.*);", line)
            require(item and item[1] not in bodies, "js definition")
            bodies[item[1]] = item[2]
    require(sorted(bodies) == names, "js definitions")

    lines = rest.splitlines()
    require(len(lines) >= 3, "js return")
    *methods, public, result, close = lines
    require(result == "  return Object.assign(Object.create(null), __export_record__);" and
            close == "}", "js return")
    wrappers = {}
    for line in methods:
        method = re.fullmatch(r"  function (__export_fn_\d+)\((\w+(?:, \w+)*)\) \{ return (.*); \}", line)
        require(method and method[1] not in wrappers, "js wrapper")
        wrappers[method[1]] = method[2], method[3]
    fields = re.fullmatch(r"  const __export_record__ = \{api: \{(.*)\}\};", public)
    require(fields, "js properties")
    exports = {}
    for field in fields[1].split(", "):
        pair = re.fullmatch(r"(choose\d+): (__export_fn_\d+)", field)
        require(pair and pair[1] in bodies and pair[1] not in exports and
                pair[2] in wrappers, "js properties")
        name, wrapper = pair.groups()
        exports[name] = (*wrappers.pop(wrapper), bodies[name])
    require(not wrappers and sorted(exports) == names, "js properties")
    return exports


def javascript(js, name, n, quantifiers):
    # The public wrapper must call the same name in the module scope.
    args, call, line = js[name]
    names = args.split(", ")
    require(len(set(names)) == len(names) == n, args)
    require("API" not in names, "js shadowed module")
    packed = names[-1]
    for arg in reversed(names[:-1]):
        packed = f"({{ _0: {arg}, _1: {packed} }})"
    require(call == "(" * (quantifiers + 1) + "API." + name + ").advance()" * quantifiers + f")({packed})", call)
    start, end = "__kioPoly(() => " * quantifiers, ")" * quantifiers
    require(line.startswith(start) and line.endswith(end), "js type stages")
    body = line[len(start):-len(end)]
    bindings, used = one(r"^\(__kioDomain => \{ (.*)return (\w+); \}\)$", body)
    variables = re.findall(r"const (\w+) =", bindings)
    require(bindings == "".join(f"const {v} = __kioDomain._0; __kioDomain = __kioDomain._1; "
                                for v in variables[:-1]) + f"const {variables[-1]} = __kioDomain; ", body)
    require("__kioDomain" not in variables, "js shadowed domain")
    return slot(variables, used, n), call.count(".advance()")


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
    # Follow the root through the type applications and read the result and
    # each input. Java encodes the domain as a right-nested product.
    def node(i):
        require(0 <= i < len(plan["uses"]), i)
        return plan["uses"][i]

    def binder(i):
        var = node(i)
        require(var["kind"] == "bound", var)
        return var["binder"]

    fn = node(plan["root"])
    for i in range(quantifiers):
        require(fn["kind"] == "forall" and fn["binder"] == i, fn)
        fn = node(fn["result"])
    require(fn["kind"] == "function", fn)
    if "slots" in fn:
        args = fn["slots"]
    else:
        args = []
        tail = fn["domain"]
        for _ in range(width - 1):
            pair = node(tail)
            require(pair["kind"] == "product", pair)
            args.append(pair["left"])
            tail = pair["right"]
        args.append(tail)
    return [binder(fn["result"]), *map(binder, args)]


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


def swift_arrow(recipe, leaves, params, ret, label):
    # Interpret straight-line witness construction in definition order.
    # Distinct parameters can have an identical erased calling convention.
    block = re.fullmatch(r"\{ \(\) -> any __KioTypeWitness in (.*); return (\w+) \}\(\)", recipe)
    require(block, label)
    env = leaves.copy()
    for statement in block[1].split("; "):
        binding = re.fullmatch(r"let (\w+): any __KioTypeWitness = (.+)", statement)
        require(binding and binding[1] not in env, label)
        key, rhs = binding.groups()
        node = re.fullmatch(r"__kio(Product|Function)Type\((\w+), (\w+)\)", rhs)
        if node:
            op, x, y = node.groups()
            require(x in env and y in env, label)
            env[key] = (op, env[x], env[y])
        else:
            require(rhs in env, label)
            env[key] = env[rhs]
    domain = params[-1]
    for param in reversed(params[:-1]):
        domain = ("Product", param, domain)
    require(env.get(block[2]) == ("Function", domain, ret), label)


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
    # Follow assignments, including copies, from the method value to
    # the final call. A stale intermediate also has type any.
    assigns = re.findall(r"^\s*(\w+) = (.*)$", block, re.MULTILINE)
    require(len(assigns) > 2 * len(types), "go type stages")
    require(len({v for v, _ in assigns}) == len(assigns), "go repeated assignment")
    method, = one(r"^ns\.pkg\.(\w+)$", assigns[0][1])
    current = f"ns.pkg.{method}"
    for i in range(len(types)):
        (callee, binding), (result, call) = assigns[2*i:2*i + 2]
        require(binding == current and call == f"kioDeferredBodyValue(ns.pkg.host, {callee}).(func() any)()",
                "go type stages")
        current = result
    callee, binding = assigns[2*len(types)]
    require(binding == current and
            f" = kioDeferredBodyValue(ns.pkg.host, {callee}).(func({', '.join(['any'] * n)}) any)(" in block,
            "go value callee")
    aliases = dict(re.findall(r"type (\w+) = (\w+)", block))
    result, var, carrier = one(
        r"(__kio_value_result\d+) = .*\n\s*var (\w+) (\w+)\s+\2 = "
        r"kioDeferredNativeValue\[\3\]\(ns.pkg.host, \1\)\s+return \2\s*$", block)
    require(aliases[carrier] == ret, (result, var, carrier, ret))
    locals_ = dict(re.findall(r"(__kio_value_argument\d+) = (\w+)$", block, re.MULTILINE))
    converted = dict(re.findall(r"(\w+) = kioDeferredNative\((\w+), nil\)", block))
    packed, = one(r"__kio_value_result\d+ = .*\)\((\w+(?:, \w+)*)\)$", block)
    require([locals_[converted[p]] for p in packed.split(", ")] == names, name)
    body, = one(rf"func \(pkg \*Package\) {method}\(\) any \{{([^}}]+)", text)
    require(body.count("return any(func() any {") == len(types) - 1, "go type closures")
    bound_names, _, use = one(
        r"func\(([^)]+)\) any \{\s+var (\w+) any\s+\2 = (\w+)\s+return \2\s*$", body)
    selection = slot(parameters(bound_names, " ")[0], use, n)
    return method, (selection, block.count(".(func() any)()"), positions(types, ret, params))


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


def node_entry(read, host):
    manifest = json.loads(read(f"{host}/package.json"))
    require(manifest["name"] == "probe" and manifest["type"] == "module", host)
    exports = manifest["exports"]
    if host == "ts":
        require(exports == {"types": "./probe.d.ts", "import": "./probe.js"}
                and manifest["types"] == exports["types"], "ts entry")
        decl = read("ts/probe.d.ts")
        one(r"^export function create<.*\n(?: .*\n)*\): Probe<__KioBindings>;$", decl)
        one(r"^export type Probe<.*\n  __ProbeErrors<B> extends never \? __ProbeHandle<B> : __ProbeErrors<B>;$", decl)
        decl, = one(r"^interface __ProbeHandle<.*\n  api: \{\n((?:    .*\n)+)  \};\n\}", decl)
    else:
        require(exports == "./probe.js", "js entry")
        decl = None
    body = read(f"{host}/probe.js")
    one(r"^function __kioPoly\(advance\) \{\n  return \{ advance \};\n\}$", body)
    return node_factory(body), decl


def python_entry(read):
    config = read("python/pyproject.toml")
    one(r'^\[tool\.setuptools\]\npackage-dir = \{"" = "src"\}\npackages = \["probe"\]$', config)
    one(r'^\[tool\.setuptools\.package-data\]\n"probe" = \["\*\.pyi", "py\.typed"\]$', config)
    read("python/src/probe/py.typed")
    entry = read("python/src/probe/__init__.pyi")
    imported, = one(r"^from \.(\w+) import \*$", entry)
    require(imported == "_kio_stub_0000", "python import")
    stub = read("python/src/probe/_kio_stub_0000.pyi")
    runtime = read("python/src/probe/__init__.py")
    for text, expected in [(entry, {"create", "Probe"}), (stub, {"create", "Probe"}), (runtime, {"create"})]:
        public, = one(r"^__all__ = (\[\n(?:    .*\n)+\])$", text)
        require(expected <= set(ast.literal_eval(public)), "python exports")
    one(r"^def create\(.*\) -> Probe: \.\.\.$", stub)
    one(r"^class Probe:\n    api: _Probe_api$", stub)
    api, = one(r"^class _Probe_api:\n((?:    .*\n)+)", stub)
    require(sorted(re.findall(r"^    def (\w+)\(", api, re.MULTILINE))
            == sorted(p[0] for p in probes()), "python methods")
    one(r"^def create\(host=None\):\n    return _KIO_PACKAGE.create\(host\)$", runtime)
    return runtime, stub


def haskell_entry(read):
    cabal = read("haskell/probe.cabal")
    public, = one(r"^  exposed-modules: (.+)$", cabal)
    private, = one(r"^  other-modules: (.+)$", cabal)
    require("Probe.Modules.Api" in public.split(", ") and
            "Probe.Internal.Core" in private.split(", "), "haskell exposure")
    api = read("haskell/Probe/Modules/Api.hs")
    names, = one(r"^module Probe\.Modules\.Api \((.*)\) where$", api)
    require(sorted(names.split(", ")) == sorted("Probe.Modules.Api." + p[0] for p in probes()),
            "haskell exports")
    one(r"^import qualified Probe\.Internal\.Core as Core$", api)
    core = read("haskell/Probe/Internal/Core.hs")
    listing, = one(r"^module Probe\.Internal\.Core\n((?:  .*\n)+?)  \) where$", core)
    for f, *_ in probes():
        one(rf"^  [,(] export__api__{f}$", listing)
    return api, core


def entries(read):
    js, _ = node_entry(read, "js")
    ts, decl = node_entry(read, "ts")
    runtime, stub = python_entry(read)
    pom = read("java/pom.xml")
    one(r"<sourceDirectory>\$\{project.basedir\}</sourceDirectory>", pom)
    includes, = one(r"<include>([^<]+)</include>", pom)
    require(includes == "probe/**/*.java", "java sources")
    source = read("java/probe/Probe.java")
    one(r"^package probe;$", source)
    one(r"^public final class Probe \{$", source)
    one(r"^  public final Ns_M_api api;$", source)
    one(r"^  public static final class Ns_M_api \{$", source)
    module, = one(r"^module (\w+)$", read("go/go.mod"))
    require(module == "probe", "go module")
    pkg = read("go/pkg.go")
    one(r"^package probe$", pkg)
    one(r"^\s*Api\s+Api$", pkg)
    manifest = read("swift/Package.swift")
    one(r'\.library\(name: "Probe", targets: \["Probe"\]\)', manifest)
    files, = one(r'\.target\(name: "Probe", path: "\.", sources: (\[.*\])\)', manifest)
    require("pkg.swift" in json.loads(files), "swift source")
    main = read("swift/pkg.swift")
    one(r"^\s*public let api: Api$", main)
    readers = {"go": (go, [pkg])}
    for target in ("rust", "rust-shared"):
        lib, = one(r'^\[lib\]\nname = "probe"\npath = "(.+)"$', read(target + "/Cargo.toml"))
        require(lib == "src/lib.rs", target + " entry")
        crate = read(target + "/src/lib.rs")
        one(r"^    pub api: crate::exports::Api<__KioHost>,$", crate)
        readers[target] = rust, [crate, target == "rust-shared"]
    readers["swift"] = swift, [main]
    readers["haskell"] = haskell, haskell_entry(read)
    return (js, ts, decl, python_ir(runtime), stub, source,
            java_ir(source, read("java/probe/KioRuntime.java")), readers)


def factory_controls(host):
    path = f"{host}/probe.js"
    yield path, "  const API = (() => {", "  const other = (() => {", "js factory"
    yield path, "  })();\n", "  })();\n  API.choose202 = API.choose212;\n", "js wrapper"
    tail = "}};\n  return Object.assign"
    yield path, tail, ', ...{["choose202"]: API.choose212}' + tail, "js properties"


def check_routes(read):
    # Change only the publication route. Every body remains in its original file.
    for path, before, after, diagnostic in [
        ("js/package.json", "./probe.js", "./missing.js", "js entry"),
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
            require(str(err) == label, (label, err))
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
            return javascript(node_factory(s), "choose200", 2, 2)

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
    for why, edit in [("go repeated assignment", stale), ("go value callee", invalid)]:
        reject(why, lambda s: go(s, "choose200", 2), source, source.replace(block, edit))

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

    js, ts, decl, python, stub, source, jvm, readers = entries(read)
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
        require(0 <= index < len(plans) and read_plan(plans[index], n, quantifiers) == j_decl, f)
        yield "java", f, *bound(java[f], n, quantifiers, j_decl), *j_decl
        for host, (check, inputs) in readers.items():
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
