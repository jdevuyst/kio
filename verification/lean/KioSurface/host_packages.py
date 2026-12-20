"""Build public probe packages and decode the two serialized runtimes."""
import ast
import json
import re
import subprocess
from functools import cache
from pathlib import Path


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def one(pattern, text):
    matches = list(re.finditer(pattern, text, re.MULTILINE))
    require(len(matches) == 1, f"expected one match, got {len(matches)} for {pattern}")
    return matches[0].groups()


def rust_carrier(shared, trait="::std::any::Any"):
    if shared:
        return f"::std::sync::Arc<dyn {trait} + ::std::marker::Send + ::std::marker::Sync>"
    return f"::std::rc::Rc<dyn {trait}>"


def node_factory(source, names, *, structural=False):
    # The module's shorthand properties and the public wrappers are
    # separate scopes. Read both and reject extra statements or spreads
    # that could replace a property between construction and use.
    start = """export function create(host) {
  if (host === undefined || host === null) host = {};
  const __host__ = Object.freeze({});
  const __kioNominals = __kioNominalContext([], new Map([]), __kioOpaqueIn, __kioOpaqueOut);
  const API = (() => {
"""
    if structural:
        # The chooser needs the product and sum helpers inside create.
        emitter = (BACKENDS / "js/emit.rs").read_text(encoding="utf-8")
        helpers, = re.findall(r"fn render_js_structural_helpers\(\) -> &'static str \{\n(.*?)\n\}", emitter,
                               re.DOTALL)
        helpers = json.loads(re.sub(r"\\\n +", "", helpers.strip()))
        start = start.replace("  const __kioNominals", helpers + "  const __kioNominals")
    require(source.count("export function create(") == 1 and start in source, "js factory")
    module, end, rest = source.partition(start)[2].partition("\n  })();\n")
    require(end, "js module")
    definitions, _, returned = module.rpartition("\n")
    record = re.fullmatch(r"  return \{ (choose\d*(?:, choose\d*)*) \};", returned)
    names = sorted(names)
    require(record and sorted(record[1].split(", ")) == names, "js module")
    bodies = {}
    for line in definitions.splitlines():
        if line:
            item = re.fullmatch(r"  const (choose\d*) = (.*);", line)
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
        pair = re.fullmatch(r"(choose\d*): (__export_fn_\d+)", field)
        require(pair and pair[1] in bodies and pair[1] not in exports and
                pair[2] in wrappers, "js properties")
        name, wrapper = pair.groups()
        exports[name] = (*wrappers.pop(wrapper), bodies[name])
    require(not wrappers and sorted(exports) == names, "js properties")
    return exports


def node_body(js, name, n, quantifiers):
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
    return line[len(start):-len(end)], call.count(".advance()")


def serialized(ir):
    module, = ir["modules"]
    require(ir["bridged"] == ["api"] and module["key"] == "api", module["key"])
    functions = [item["FnDef"] for item in module["module"]["items"]]
    index = {f["name"]: f for f in functions}
    require(len(functions) == len(index), "duplicate function")
    require(all(f["vis"] == "Public" for f in functions), "non-public probe")
    return index


BACKENDS = Path(__file__).resolve().parents[3] / "kio-rs/src/backends"


class GoAdapter:
    """Read a probe method in order. Every assignment has to be accounted for."""

    def __init__(self, body, types):
        self.lines = iter(line.strip() for line in body.strip().splitlines())
        self.names = set()
        self.alias = {t: f"KioT{i}" for i, t in enumerate(types)}
        require(types and len(self.alias) == len(types), "go type parameters")
        for t, alias in self.alias.items():
            self.expect(f"type {alias} = {t}")
        callee = self.declare("any")
        self.method = self.capture(re.escape(callee) + r" = ns\.pkg\.(\w+)")
        for _ in types:
            value = self.bind("any", f"kioDeferredBodyValue(ns.pkg.host, {callee}).(func() any)()")
            callee = self.bind("any", value)
        self.target = callee

    def expect(self, line):
        actual = next(self.lines, "")
        require(actual == line, f"go adapter expected {line}, got {actual!r}")

    def capture(self, pattern):
        actual = next(self.lines, "")
        match = re.fullmatch(pattern, actual)
        require(match, f"go adapter expected {pattern}, got {actual!r}")
        return match[1]

    def fresh(self, pattern):
        name = self.capture(pattern)
        require(name not in self.names, "go adapter repeated local")
        self.names.add(name)
        return name

    def declare(self, ty):
        return self.fresh(r"var (__kio_\w+) " + re.escape(ty))

    def bind(self, ty, expr):
        name = self.declare(ty)
        self.expect(f"{name} = {expr}")
        return name

    def pack(self, value):
        return self.bind("any", f"kioDeferredNative({value}, nil)")

    def unpack(self, ty, value):
        return self.bind(ty, f"kioDeferredNativeValue[{ty}](ns.pkg.host, {value})")

    def finish(self, arguments, ret):
        signature = ", ".join(["any"] * len(arguments))
        invoke = f"kioDeferredBodyValue(ns.pkg.host, {self.target}).(func({signature}) any)"
        result = self.bind("any", f"{invoke}({', '.join(arguments)})")
        answer = self.unpack(self.alias[ret], result)
        self.expect(f"return {answer}")
        require(next(self.lines, None) is None, "go adapter after return")


def swift_witness(recipe, leaves, label):
    # Interpret straight-line witness construction in definition order.
    # Distinct parameters can have an identical erased calling convention.
    block = re.fullmatch(r"\{ \(\) -> any __KioTypeWitness in (.*); return (\w+) \}\(\)", recipe)
    require(block, label)
    env = leaves.copy()
    for statement in block[1].split("; "):
        binding = re.fullmatch(r"let (\w+): any __KioTypeWitness = (.+)", statement)
        require(binding and binding[1] not in env, label)
        key, rhs = binding.groups()
        node = re.fullmatch(r"__kio(Product|Function|Sum)Type\((\w+), (\w+)\)", rhs)
        if node:
            op, x, y = node.groups()
            require(x in env and y in env, label)
            env[key] = (op, env[x], env[y])
        else:
            require(rhs in env, label)
            env[key] = env[rhs]
    require(block[2] in env, label)
    return env[block[2]]


def swift_arrow(recipe, leaves, params, ret, label):
    domain = params[-1]
    for param in reversed(params[:-1]):
        domain = ("Product", param, domain)
    require(swift_witness(recipe, leaves, label) == ("Function", domain, ret), label)


def plan_function(plan, width, quantifiers):
    # Follow the root through the type applications and read the result and
    # each input. Java encodes the domain as a right-nested product.
    def node(i):
        require(type(i) is int and 0 <= i < len(plan["uses"]), i)
        return plan["uses"][i]

    fn = node(plan["root"])
    for i in range(quantifiers):
        require(fn["kind"] == "forall" and fn["binder"] == i, fn)
        fn = node(fn["result"])
    require(fn["kind"] == "function", fn)
    if "slots" in fn:
        args = fn["slots"]
        require(len(args) == width, "plan argument count")
    else:
        args = []
        tail = fn["domain"]
        for _ in range(width - 1):
            pair = node(tail)
            require(pair["kind"] == "product", pair)
            args.append(pair["left"])
            tail = pair["right"]
        args.append(tail)
    return node, fn["result"], args


def python_ir(text):
    interpreter = (BACKENDS / "python/runtime.py").read_text(encoding="utf-8").strip()
    header, found, body = text.partition(interpreter)
    require(found and ast.dump(ast.parse(header)) == ast.dump(ast.parse("import json")),
            "python interpreter")
    statements = ast.parse(body).body

    def binding(statement, name):
        require(isinstance(statement, ast.Assign) and len(statement.targets) == 1
                and isinstance(statement.targets[0], ast.Name) and statement.targets[0].id == name,
                f"python binding for {name}")
        return statement.value

    def data(statement, name):
        node = binding(statement, name)
        require(isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                and isinstance(node.func.value, ast.Name) and node.func.value.id == "json"
                and node.func.attr == "loads" and len(node.args) == 1 and not node.keywords,
                f"python decoder for {name}")
        return json.loads(ast.literal_eval(node.args[0]))

    # These packages use only the api module and require no host adapters.
    # Inspect all statements so a new binding cannot redirect the decoder.
    require(len(statements) == 10, "python package handoff")
    returns, hosts, adapters, rows, declarations, program, *entry, exports = statements
    paths = data(returns, "_KIO_RETURN_PATHS")
    require(data(hosts, "_KIO_HOST_PATHS") == {}, "python host paths")
    require(data(adapters, "_KIO_ROLE_ADAPTERS") == {}, "python role adapters")
    require(data(rows, "_KIO_ROW_VIEWS") == [], "python row views")
    require(ast.literal_eval(binding(declarations, "_KIO_DECLARATIONS")) == {}, "python declarations")
    ir = data(program, "_KIO_IR")
    expected = ast.parse("""_KIO_PACKAGE = _CompiledPackage(_KIO_IR)
_KIO_PACKAGE.install_declarations(_KIO_DECLARATIONS)
def create(host=None):
    return _KIO_PACKAGE.create(host)
""")
    require([ast.dump(s) for s in entry] == [ast.dump(s) for s in expected.body],
            "python package handoff")
    require(isinstance(ast.literal_eval(binding(exports, "__all__")), list), "python exports")
    sites = {}
    for site in ir["boundary"]["sites"]:
        owner = site["owner"]
        name = owner["name"]
        require(site["module"] == ["api"] and owner["kind"] == "exported_function", owner)
        require(json.loads(site["key"]) == [["api"], ["export", name]] and name not in sites, name)
        head = site["execution"]["head"]
        signature = site["callable"]["head"]
        require([s["kind"] for s in head] == [s["kind"] for s in signature], "python head")
        layout = head[-1]["layout"]
        params = layout["source_params"]
        require(layout["source_param_count"] == layout["facade_slot_count"] == len(params)
                and all(p["adapter"] == "identity" and p["start"] == i and p["end"] == i + 1
                        for i, p in enumerate(params)), "python argument order")
        plan = site["callable"]["facade"]
        _, result, slots = plan_function(plan, len(params), len(signature) - 1)
        require(layout["body_abi_arity"] == len(params)
                and signature == [{"kind": "type", "binder": i} for i in range(len(signature) - 1)]
                + [{"kind": "value", "slots": slots}]
                and site["callable"]["returned"] == result, "python plan handoff")
        sites[name] = plan
    return serialized(ir), sites, paths


def java_ir(text, runtime):
    # The probe packages reserve no names in the Shapes namespace.
    template = (BACKENDS / "java/runtime.java").read_text(encoding="utf-8")
    interpreter = re.sub(r"@kio\((\w+)\)", r"\1", template).rstrip()
    loader = """  static KioObject createPackage(String irJson, Object host) {
    return new CompiledPackage(Json.parseObject(irJson)).create(host);
  }"""
    require(runtime.rstrip().endswith(loader + "\n\n" + interpreter + "\n\n}"), "java interpreter")
    builder = re.search(
        r"^  private static final java\.lang\.String KIO_IR_JSON = buildKioIrJson\(\);\n\n"
        r"  private static java\.lang\.String buildKioIrJson\(\) \{\n"
        r"    var out = new java\.lang\.StringBuilder\(\d+\);\n"
        r"((?:    out\.append\(.+\);\n)+)"
        r"    return out\.toString\(\);\n  \}$", text, re.MULTILINE)
    require(builder, "java IR builder")
    chunks = []
    for line in builder[1].splitlines():
        match = re.fullmatch(r'    out\.append\((".+")\);', line)
        require(match, "java IR chunk")
        chunks.append(json.loads(match[1]))
    for args, host in [("ProbeHost host", "__hostRecord(host)"), ("", "new KioRuntime.KioObject()")]:
        factory = (f"Probe create({args}) {{\n"
                   f"    return new Probe(KioRuntime.createPackage(KIO_IR_JSON, {host}));\n  }}")
        require(re.search(r"^  public static +" + re.escape(factory) + "$", text, re.MULTILINE),
                "java package handoff")
    ir = json.loads("".join(chunks))
    return serialized(ir), ir["value_plans"]


def construction(source, label, *blocks):
    # Follow contiguous statements through package construction. The
    # surrounding declarations are checked separately by the readers.
    lines = [line.strip() for line in source.splitlines() if line.strip()]
    for block in blocks:
        matches = (lines[i:i + len(block)] == block for i, line in enumerate(lines) if line == block[0])
        require(sum(matches) == 1, label)


def typescript_factory(decl):
    # There are no host bindings in these packages. The default must
    # reduce the success branch of create's rest parameter to [].
    construction(decl, "ts create",
                 ["export interface ProbeHostTypes {}"],
                 ["type __ProbeIsAny<T> = 0 extends (1 & T) ? true : false;"],
                 ["type __ProbeIsNever<T> = [T] extends [never] ? true : false;"],
                 ["type __ProbeBindingErrors<B extends ProbeHostTypes> = never;",
                  "type __ProbeErrors<B extends ProbeHostTypes> = __ProbeIsAny<B> extends true",
                  '? ProbeTypeError<"host-type bindings cannot be any">',
                  ": __ProbeIsNever<B> extends true",
                  '? ProbeTypeError<"host-type bindings must be selected">',
                  ": __ProbeBindingErrors<B>;"],
                 ["export function create<__KioBindings extends ProbeHostTypes = ProbeHostTypes>(",
                  "...args: [__KioBindings] extends [never]",
                  '? [error: ProbeTypeError<"host-type bindings must be selected">]',
                  ": __ProbeErrors<__KioBindings> extends never",
                  "? []", ": [error: __ProbeErrors<__KioBindings>]", "): Probe<__KioBindings>;"],
                 ["export type Probe<B extends ProbeHostTypes = ProbeHostTypes> =",
                  "__ProbeErrors<B> extends never ? __ProbeHandle<B> : __ProbeErrors<B>;"])


def rust_factory(crate, target):
    carrier = "::std::sync::Arc" if target == "rust-shared" else "::std::rc::Rc"
    construction(crate, target + " create",
                 ["pub fn create<__KioHost: host::Host>(host: __KioHost) -> Package<__KioHost> {",
                  "__kio_from_shared(" + carrier + "::new(host))", "}"],
                 ["fn __kio_from_shared<__KioHost: host::Host>(host: " + carrier
                  + "<__KioHost>) -> Package<__KioHost> {",
                  "Package {", "api: crate::exports::Api {", "__host: host.clone(),",
                  "},", "__host: host,", "}", "}"])


def node_entry(read, host, names, structural):
    manifest = json.loads(read(f"{host}/package.json"))
    require(manifest["name"] == "probe" and manifest["type"] == "module", host)
    exports = manifest["exports"]
    if host == "ts":
        require(exports == {"types": "./probe.d.ts", "import": "./probe.js"}
                and manifest["types"] == exports["types"], "ts entry")
        decl = read("ts/probe.d.ts")
        typescript_factory(decl)
        decl, = one(r"^interface __ProbeHandle<.*\n  api: \{\n((?:    .*\n)+)  \};\n\}", decl)
    else:
        require(exports == "./probe.js", "js entry")
        decl = None
    body = read(f"{host}/probe.js")
    one(r"^function __kioPoly\(advance\) \{\n  return \{ advance \};\n\}$", body)
    return node_factory(body, names, structural=structural), decl


def python_entry(read, names):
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
    construction(stub, "python create", ["def create(host: ProbeHost | None = None) -> Probe: ..."])
    one(r"^class Probe:\n    api: _Probe_api$", stub)
    api, = one(r"^class _Probe_api:\n((?:    .*\n)+)", stub)
    methods(api, r"^    def (\w+)\(", names, "python")
    one(r"^def create\(host=None\):\n    return _KIO_PACKAGE.create\(host\)$", runtime)
    return runtime, stub


def haskell_entry(read, names):
    cabal = read("haskell/probe.cabal")
    public, = one(r"^  exposed-modules: (.+)$", cabal)
    private, = one(r"^  other-modules: (.+)$", cabal)
    require("Probe.Modules.Api" in public.split(", ") and
            "Probe.Internal.Core" in private.split(", "), "haskell exposure")
    require("Probe" in public.split(", "), "haskell exposure")
    construction(read("haskell/Probe.hs"), "haskell create",
                 ["module Probe (Package, HostTypes, create) where",
                  "import qualified Probe.Internal.Core as Core"],
                 ["create :: (Monad m) => h -> Package h m",
                  "create h = Core.createProbe Core.ProbeHost {  }"])
    api = read("haskell/Probe/Modules/Api.hs")
    exports, = one(r"^module Probe\.Modules\.Api \((.*)\) where$", api)
    require(sorted(exports.split(", ")) == sorted("Probe.Modules.Api." + name for name in names),
            "haskell exports")
    one(r"^import qualified Probe\.Internal\.Core as Core$", api)
    core = read("haskell/Probe/Internal/Core.hs")
    listing, = one(r"^module Probe\.Internal\.Core\n((?:  .*\n)+?)  \) where$", core)
    one(r"^  [,(] createProbe$", listing)
    construction(core, "haskell package",
                 ["createProbe h = Package { pkgHost = h }"])
    for f in names:
        one(rf"^  [,(] export__api__{f}$", listing)
    return api, core


def methods(text, pattern, names, language):
    # Enumerate the public methods at the same scope as the selected
    # entries. Looking up expected names alone misses duplicate and stale
    # methods in an otherwise valid package.
    found = re.findall(pattern, text, re.MULTILINE)
    require(sorted(found) == sorted(names), language + " methods")


def public_entries(read, names, *, structural=False):
    js, _ = node_entry(read, "js", names, structural)
    ts, decl = node_entry(read, "ts", names, structural)
    methods(decl, r"^    (\w+):", names, "ts")
    runtime, stub = python_entry(read, names)
    pom = read("java/pom.xml")
    one(r"<sourceDirectory>\$\{project.basedir\}</sourceDirectory>", pom)
    includes, = one(r"<include>([^<]+)</include>", pom)
    require(includes == "probe/**/*.java", "java sources")
    source = read("java/probe/Probe.java")
    one(r"^package probe;$", source)
    one(r"^public final class Probe \{$", source)
    one(r"^  public final Api api;$", source)
    one(r"^  public static final class Api \{$", source)
    construction(source, "java namespace",
                 ["private Probe(KioRuntime.KioObject __exports) {",
                  'this.api = new Api((KioRuntime.KioObject) __exports.get("api"));', "}"])
    methods(source, r"^    public .*?\b(\w+)\(", names, "java")
    module, = one(r"^module (\w+)$", read("go/go.mod"))
    require(module == "probe", "go module")
    pkg = read("go/pkg.go")
    one(r"^package probe$", pkg)
    one(r"^\s*Api\s+Api$", pkg)
    construction(pkg, "go package",
                 ["func New(host Host) *Package {", "pkg := &Package{host: host}",
                  "pkg.Api.pkg = pkg", "return pkg", "}"])
    methods(pkg, r"^func \(\w+ \*?Api\) (\w+)", [n.capitalize() for n in names], "go")
    manifest = read("swift/Package.swift")
    one(r'\.library\(name: "Probe", targets: \["Probe"\]\)', manifest)
    files, = one(r'\.target\(name: "Probe", path: "\.", sources: (\[.*\])\)', manifest)
    require("pkg.swift" in json.loads(files) and (not structural or "ffi.swift" in json.loads(files)),
            "swift source")
    main = read("swift/pkg.swift")
    one(r"^\s*public let api: Api$", main)
    construction(main, "swift package",
                 ["public func create<H: ProbeHost>(host: H) -> Package<H> {",
                  "return Package<H>(host: host)", "}"],
                 ["init(host: H) {", "self.__kio_host = host", "self.api = Api()",
                  "self.api.__kio_pkg = self", "}"])
    methods(main, r"^\tpublic func (\w+)", names, "swift")
    native = {"go": [pkg]}
    for target in ("rust", "rust-shared"):
        lib, = one(r'^\[lib\]\nname = "probe"\npath = "(.+)"$', read(target + "/Cargo.toml"))
        require(lib == "src/lib.rs", target + " entry")
        crate = read(target + "/src/lib.rs")
        one(r"^    pub api: crate::exports::Api<__KioHost>,$", crate)
        rust_factory(crate, target)
        methods(crate, r"^        pub fn (\w+)", names, target)
        native[target] = [crate, target == "rust-shared"]
    native["swift"] = [main]
    native["haskell"] = haskell_entry(read, names)
    py = python_ir(runtime)
    jvm = java_ir(source, read("java/probe/KioRuntime.java"))
    require(sorted(py[0]) == sorted(py[1]) == sorted(names), "python definitions")
    require(sorted(py[2]) == sorted("api." + name for name in names), "python paths")
    require(sorted(jvm[0]) == sorted(names), "java definitions")
    return js, ts, decl, py, stub, source, jvm, native


def build_hosts(package, kio, source):
    package.mkdir()
    (package / "api.kio").write_text(source, encoding="utf-8")
    return rebuild_hosts(package, kio)


@cache
def proof_hosts(kio):
    # Several generation baselines may belong to the same host.
    rows = subprocess.check_output([kio, "debug", "baselines"], encoding="utf-8").splitlines()
    return parse_hosts(rows)


def parse_hosts(rows):
    baselines = set()
    for row in rows:
        host, baseline, runtime = row.split("\t")
        require(host and baseline and runtime, f"incomplete compiler baseline: {row!r}")
        key = (host, baseline)
        require(key not in baselines, f"duplicate compiler baseline: {key}")
        baselines.add(key)
    require(baselines, "empty compiler backend inventory")
    return tuple(sorted({host for host, _ in baselines}))


def check_readers(kio, case, observed):
    expected = sorted((*proof_hosts(kio), "rust-shared"))
    actual = sorted(observed)
    require(actual == expected, f"{case}: expected readers for {expected}, got {actual}")


def check_inventory_controls(kio):
    row = "js\tes2020\tes2020"
    require(parse_hosts([row, "js\tes2022\tes2022"]) == ("js",), "multiple baselines")
    for rows in ([], [row, row], [row, "js\tes2020\t-"], ["\tes2020\t-"],
                 ["js\t\t-"], ["js\tes2020\t"]):
        try:
            parse_hosts(rows)
        except ValueError:
            continue
        raise ValueError(f"accepted invalid compiler inventory: {rows}")

    hosts = proof_hosts(kio)
    check_readers(kio, "complete inventory", (*hosts, "rust-shared"))
    for readers in (hosts, (*hosts, "rust"), (*hosts, "rust-shared", "rust-shared"),
                    (*hosts, "rust-shared", "unexpected")):
        try:
            check_readers(kio, "incomplete or extra observations", readers)
        except ValueError:
            continue
        raise ValueError(f"accepted wrong reader inventory: {readers}")


def rebuild_hosts(package, kio):
    hosts = proof_hosts(kio)
    for targets in [" ".join(f'target {h} {{ out "out/{h}"; }};' for h in hosts),
                    'target rust { out "out/rust-shared"; thread_safety send_sync; };']:
        (package / "probe.pkg.kio").write_text(
            "pkg probe; build { " + targets + " } bridge { api; }\n", encoding="utf-8")
        subprocess.run([kio, "build", "--no-cache"], cwd=package, check=True)
    return package / "out"
