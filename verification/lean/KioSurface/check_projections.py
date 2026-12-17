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

from host_packages import build_hosts, java_ir, python_ir, require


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


def javascript(js, name, n, quantifiers):
    # Follow the exported property to its wrapper and check the product
    # it constructs. Destructuring consumes one tail per non-final binder.
    wrapper, = one(rf"\b{name}: (__export_fn_\d+)\b", js)
    args, call = one(rf"function {wrapper}\(([^)]*)\) {{ return (.*); }}$", js)
    names = args.split(", ")
    require(len(set(names)) == len(names) == n, args)
    packed = names[-1]
    for arg in reversed(names[:-1]):
        packed = f"({{ _0: {arg}, _1: {packed} }})"
    require(call == "(" * (quantifiers + 1) + "API." + name + ").advance()" * quantifiers + f")({packed})", call)
    public, = one(r"^  return \{ (choose\d+(?:, choose\d+)*) \};$", js)
    require(name in public.split(", "), name)
    line, = one(rf"^  const {name} = (.*);$", js)
    body = line.removeprefix("__kioPoly(() => " * quantifiers).removesuffix(")" * quantifiers)
    bindings, used = one(r"^\(__kioDomain => \{ (.*)return (\w+); \}\)$", body)
    variables = re.findall(r"const (\w+) =", bindings)
    require(bindings == "".join(f"const {v} = __kioDomain._0; __kioDomain = __kioDomain._1; "
                                for v in variables[:-1]) + f"const {variables[-1]} = __kioDomain; ", body)
    return slot(variables, used, n)


def typescript(text, name):
    formals, args, ret = one(rf"^    {name}: <([^>]+)>\(([^)]*)\) => (\w+);$", text)
    return positions(formals.split(", "), ret, parameters(args)[1])


def bound(function, n, quantifiers, decl):
    sig = function["sig"]
    *stages, body = sig["stages"]
    require(stages == [{"kind": "type"}] * quantifiers and body["kind"] == "value", sig)
    values = [p["Value"] for p in sig["params"] if "Value" in p]
    require(body["params"] == [v["name"] for v in values], body)
    refs = [function["ret"], *(v["ty"] for v in values)]
    for t, binder in zip(refs, decl, strict=True):
        require(t["TypeVar"]["id"] == f"fn:api:{function['name']}\x00{binder}", t)
    return slot(body["params"], function["body"]["LowBoundRef"]["name"], n)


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
    functions, plans = java_ir((root / "Probe.java").read_text(encoding="utf-8"))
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


def rust(text, name, n):
    formals, args, ret, call = one(
        rf"pub fn {name}<(.*)>\(&self, (.*)\) -> (\w+) \{{\n.*\n(.*)$", text)
    types = re.findall(r"(\w+): crate::shapes::KioType\b", formals)
    reps = re.findall(r"(\w+): crate::shapes::KioRepresentation<(\w+)>", formals)
    names, params = parameters(args)
    values = {v: t for v, t in reps}
    require(len(values) == len(types) and f"__kio_pkg.__mod_api_{name}()" in call, name)
    require(f"<{ret} as crate::shapes::__kio_type_private::Representation<{values[ret]}>>::unpack_value" in call, name)
    given = re.findall(r"<(\w+) as crate::shapes::__kio_type_private::Representation<(\w+)>>::into_stored\((\w+)\)", call)
    require(given == [(t, values[t], p) for p, t in zip(names, params)], given)
    line, = one(rf"fn __mod_api_{name}\(&self\).*\n(.*)$", text)
    bound_names, use = one(r"move \|([^|]+)\| -> [^{}]+ \{ (\w+)\.clone\(\) \}", line)
    bindings = parameters(bound_names)[0]
    return slot(bindings, use, n), positions(types, values[ret], [values[t] for t in params])


def swift(text, name, n):
    formals, args, ret, call = one(
        rf"public func {name}<(.+)>\((.+)\) -> (\w+) \{{\n(.*)$", text)
    names, params = parameters(args.replace("_ ", ""))
    given = re.findall(r"\(\((\w+) as (\w+)\) as Any\)", call)
    require(given == list(zip(names, params)) and f"__kio_mod_api_{name}()" in call
            and call.endswith(f"as: ({ret}).self)"), name)
    line, = one(rf"func __kio_mod_api_{name}\(\).*\n(.*)$", text)
    bindings = re.findall(r"let (\w+): Any = kioProductSlot\((\w+), (\d+), (\d+)\)", line)
    domain, = one(r"__KioFunctionWitness\).self\).construct \{ (\w+) in", line)
    require([(v, int(i), int(m)) for _, v, i, m in bindings] ==
            [(domain, i, n) for i in range(n)], line)
    use, = one(r"return (\w+)(?: \})+$", line)
    return slot([b[0] for b in bindings], use, n), positions(formals.split(", "), ret, params)


def go(text, name, n):
    formals, args, ret, block = one(
        rf"func \(ns Api\) {name.capitalize()}\[(.+)\]\((.+)\) (\w+) \{{\n([^}}]+)\}}", text)
    names, params = parameters(args, " ")
    require(f"ns.pkg.mod_api_{name}\n" in block, name)
    aliases = dict(re.findall(r"type (\w+) = (\w+)", block))
    result, var, carrier = one(
        r"(__kio_value_result\d+) = .*\n\s*var (\w+) (\w+)\s+\2 = "
        r"kioDeferredNativeValue\[\3\]\(ns.pkg.host, \1\)\s+return \2\s*$", block)
    require(aliases[carrier] == ret, (result, var, carrier, ret))
    locals_ = dict(re.findall(r"(__kio_value_argument\d+) = (\w+)$", block, re.MULTILINE))
    converted = dict(re.findall(r"(\w+) = kioDeferredNative\((\w+), nil\)", block))
    packed, = one(r"__kio_value_result\d+ = .*\)\((\w+(?:, \w+)*)\)$", block)
    require([locals_[converted[p]] for p in packed.split(", ")] == names, name)
    body, = one(rf"func \(pkg \*Package\) mod_api_{name}\(\) any \{{([^}}]+)", text)
    bound_names, _, use = one(
        r"func\(([^)]+)\) any \{\s+var (\w+) any\s+\2 = (\w+)\s+return \2\s*$", body)
    return slot(parameters(bound_names, " ")[0], use, n), positions(parameters(formals, " ")[0], ret, params)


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
    require(passed.split() == types + [f"__ea{i}" for i in range(n)], call)
    bound_names, use = one(rf"^{symbol} _pkg (.*) = (\w+)$", core)
    require(bound_names.split()[:len(types)] == types, name)
    return slot(bound_names.split()[len(types):], use, n), positions(variables, ret, args.split(" -> "))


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
    one(r"^export function create\(host\) \{$", body)
    one(r"^  const __export_record__ = \{api: \{.*\}\};\n"
        r"  return Object.assign\(Object.create\(null\), __export_record__\);$", body)
    return body, decl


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
        readers[target] = rust, [crate]
    readers["swift"] = swift, [main]
    readers["haskell"] = haskell, haskell_entry(read)
    return js, ts, decl, runtime, stub, source, readers


def check_routes(read):
    # Change only the publication route. Every body remains in its original file.
    for path, before, after, diagnostic in [
        ("js/package.json", "./probe.js", "./missing.js", "js entry"),
        ("ts/package.json", '"types": "./probe.d.ts",\n    "import"',
         '"types": "./hidden.d.ts",\n    "import"', "ts entry"),
        ("python/src/probe/__init__.pyi", "from ._kio_stub_0000", "from ._other", "python import"),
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


def observe(root):
    files = {}

    def read(path):
        if path not in files:
            files[path] = (root / path).read_text(encoding="utf-8")
        return files[path]

    js, ts, decl, runtime, stub, source, readers = entries(read)
    check_routes(read)
    py, facades, export_paths = python_ir(runtime)
    java, plans = java_ir(source)
    for f, n, quantifiers, _ in probes():
        yield "js", f, javascript(js, f, n, quantifiers)
        yield "ts", f, javascript(ts, f, n, quantifiers), *typescript(decl, f)
        require(export_paths[f"api.{f}"] == ["api", f], f)
        py_decl = python_decl(stub, f)
        require(read_plan(facades[f], n, quantifiers) == py_decl, f)
        yield "python", f, bound(py[f], n, quantifiers, py_decl), *py_decl
        j_decl = java_decl(source, f)
        index = java[f]["value_plan"]
        require(0 <= index < len(plans) and read_plan(plans[index], n, quantifiers) == j_decl, f)
        yield "java", f, bound(java[f], n, quantifiers, j_decl), *j_decl
        for host, (check, inputs) in readers.items():
            selection, declaration = check(*inputs, f, n)
            yield host, f, selection, *declaration


def build(package, kio, redirect):
    definitions = list(probes(redirect))
    if redirect:
        definitions.reverse()
    sources = ["mod api;", *(source for _, _, _, source in definitions)]
    return list(observe(build_hosts(package, kio, "\n".join(sources) + "\n")))


def main():
    path, root, kio = map(Path, sys.argv[1:])
    check_java_stages(root / "java-stages", kio)
    rows = build(root / "projections", kio, False)
    changed = build(root / "redirected", kio, True)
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
