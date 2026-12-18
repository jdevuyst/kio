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


def rust_carrier(shared, trait="::std::any::Any"):
    if shared:
        return f"::std::sync::Arc<dyn {trait} + ::std::marker::Send + ::std::marker::Sync>"
    return f"::std::rc::Rc<dyn {trait}>"


def serialized(ir):
    module, = ir["modules"]
    require(ir["bridged"] == ["api"] and module["key"] == "api", module["key"])
    functions = [item["FnDef"] for item in module["module"]["items"]]
    index = {f["name"]: f for f in functions}
    require(len(functions) == len(index), "duplicate function")
    require(all(f["vis"] == "Public" for f in functions), "non-public probe")
    return index


BACKENDS = Path(__file__).resolve().parents[3] / "kio-rs/src/backends"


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
        sites[name] = site["callable"]["facade"]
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


def build_hosts(package, kio, source):
    package.mkdir()
    (package / "api.kio").write_text(source, encoding="utf-8")
    return rebuild_hosts(package, kio)


@cache
def proof_hosts(kio):
    # Several generation baselines may belong to the same host.
    rows = subprocess.check_output([kio, "debug", "baselines"], encoding="utf-8").splitlines()
    hosts = {target for target, _, _ in (row.split("\t") for row in rows)}
    require(hosts, "empty compiler backend inventory")
    return tuple(sorted(hosts))


def check_readers(kio, case, observed):
    expected = sorted((*proof_hosts(kio), "rust-shared"))
    actual = sorted(observed)
    require(actual == expected, f"{case}: expected readers for {expected}, got {actual}")


def rebuild_hosts(package, kio):
    hosts = proof_hosts(kio)
    for targets in [" ".join(f'target {h} {{ out "out/{h}"; }};' for h in hosts),
                    'target rust { out "out/rust-shared"; thread_safety send_sync; };']:
        (package / "probe.pkg.kio").write_text(
            "pkg probe; build { " + targets + " } bridge { api; }\n", encoding="utf-8")
        subprocess.run([kio, "build", "--no-cache"], cwd=package, check=True)
    return package / "out"
