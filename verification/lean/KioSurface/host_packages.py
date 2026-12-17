"""Build public probe packages and decode the two serialized runtimes."""
import ast
import json
import re
import subprocess
from pathlib import Path


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def serialized(ir):
    module, = ir["modules"]
    require(ir["bridged"] == ["api"] and module["key"] == "api", module["key"])
    functions = [item["FnDef"] for item in module["module"]["items"]]
    index = {f["name"]: f for f in functions}
    require(len(functions) == len(index), "duplicate function")
    require(all(f["vis"] == "Public" for f in functions), "non-public probe")
    return index


def python_ir(text):
    tree = ast.parse(text)

    def data(name):
        node, = [s.value for s in tree.body if isinstance(s, ast.Assign)
                 and isinstance(s.targets[0], ast.Name) and s.targets[0].id == name]
        return json.loads(ast.literal_eval(node.args[0]))

    ir = data("_KIO_IR")
    sites = {}
    for site in ir["boundary"]["sites"]:
        owner = site["owner"]
        name = owner["name"]
        require(site["module"] == ["api"] and owner["kind"] == "exported_function", owner)
        require(json.loads(site["key"]) == [["api"], ["export", name]] and name not in sites, name)
        sites[name] = site["callable"]["facade"]
    return serialized(ir), sites, data("_KIO_RETURN_PATHS")


def java_ir(text):
    chunks = re.findall(r'^    out\.append\((".+")\);$', text, re.MULTILINE)
    ir = json.loads("".join(map(json.loads, chunks)))
    return serialized(ir), ir["value_plans"]


def build_hosts(package, kio, source):
    package.mkdir()
    hosts = sorted(p.stem for p in (Path(__file__).resolve().parents[3] / "specs/backends").glob("*.md")
                   if p.name != "README.md")
    require(set(hosts) == {"js", "ts", "python", "java", "go", "rust", "swift", "haskell"},
            "update the projection and dispatch readers for the current backends")
    (package / "api.kio").write_text(source, encoding="utf-8")
    for targets in [" ".join(f'target {h} {{ out "out/{h}"; }};' for h in hosts),
                    'target rust { out "out/rust-shared"; thread_safety send_sync; };']:
        (package / "probe.pkg.kio").write_text(
            "pkg probe; build { " + targets + " } bridge { api; }\n", encoding="utf-8")
        subprocess.run([kio, "build", "--no-cache"], cwd=package, check=True)
    return package / "out"
