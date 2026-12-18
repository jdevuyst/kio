"""Compare the callable layout planner with the typed packet model."""
from copy import deepcopy
import json
from pathlib import Path
import re
import runpy
import subprocess
import sys
import textwrap

from compare_native import compare, definition, method
from host_packages import require


MODULES = {"api": 2, "peer": 3}
MEMBERS = ("Other", "Visible")


def check_sites(full, root):
    root.mkdir()
    (root / "probe.pkg.kio").write_text("""pkg probe;
build {
  cache ();
  target js { out "out/js/"; baseline es2020; runtime_checks host_boundary; };
  target ts { out "out/ts/"; baseline v5_0; runtime_checks host_boundary; };
  target python { out "out/python/"; baseline v3_10; runtime_checks host_boundary; };
}
bridge { api; peer; }
""", encoding="utf-8")
    expected = {}
    for module, arity in MODULES.items():
        domain = " & ".join(["."] * arity)
        text = f"""mod {module};
host fn touch(x: {domain}) -> .;
pub fn see(x: {domain}) -> . {{ touch(x) }}
"""
        owners = [("host", "touch"), ("export", "see")]
        for name in MEMBERS:
            text += f"pub type {{ {name}: {domain} {{ pub mk; pub get }} }}\n"
            owners.extend([("constructor", name, "mk"), ("projector", name, "get")])
        (root / f"{module}.kio").write_text(text, encoding="utf-8")
        for owner in owners:
            key = json.dumps([[module], owner], separators=(",", ":"))
            expected[key] = (module, arity, owner)
    subprocess.run([full, "build"], check=True, cwd=root)
    for target in ("js", "ts"):
        script = (root / "out" / target / "probe.js").read_text(encoding="utf-8")
        data = script.split("const __kioCheck = __kioHostChecks(")
        require(len(data) == 2, target)
        plan, _ = json.JSONDecoder().raw_decode(data[1])
        check_plan(plan, expected)
        verify_wraps(script, expected)
    exercise_python(root / "out/python/src/probe/__init__.py", expected)


def frame(module, name):
    return f"M1_C{len(module)}_{module}N{len(name)}_{name}"


def verify_plan(checks, expected):
    # Compare serialized indices directly. Looking them up in a Python list
    # would silently accept negative offsets that are invalid in JavaScript.
    def same(actual, wanted, context):
        require(json.dumps(actual, sort_keys=True) == json.dumps(wanted, sort_keys=True), context)

    def plan(uses):
        return dict(binders=[], uses=uses, root=len(uses) - 1)

    def product(shell, start, arity):
        return dict(kind="product", args=list(range(start, start + arity)), shell=shell)

    sites = checks["sites"]
    payloads = checks["payloads"]
    same(checks["hosts"], {}, "unexpected host type")
    require(set(payloads) == {frame(m, n) for m in MODULES for n in MEMBERS},
            "wrong visible payload identities")
    require(sites.keys() == expected.keys(), "missing or additional checked sites")
    for key, (module, arity, owner) in expected.items():
        projector = owner[0] == "projector"
        slots = [0] if projector else list(range(arity))
        units = [dict(kind="unit")] * arity
        uses = units + [dict(kind="unit")]
        if len(owner) == 3:
            identity = frame(module, owner[1])
            nominal = dict(kind="nominal", name=dict(frame=identity, module=[module], name=owner[1]))
            payload = payloads[identity]
            name = payload["plan"]["uses"][arity]["shell"]["name"]
            require(isinstance(name, str) and name, identity)
            shell = dict(kind="product", name=name, keys=[f"_{i}" for i in range(arity)])
            body = plan(units + [product(shell, 0, arity)])
            same(payload, dict(binders=[], plan=body, root=arity), "wrong nominal payload")
            if projector:
                uses = [nominal] + units + [product(shell, 1, arity)]
            else:
                uses = units + [nominal]
        result = len(uses) - 1
        uses.append(dict(kind="function", slots=slots, result=result))
        label = ".".join([module, *owner[1:]])
        same(sites[key], dict(domains=[slots], result=result, label=label, plan=plan(uses)), key)


def check_plan(checks, expected):
    verify_plan(checks, expected)
    for table in ("payloads", "sites"):
        damaged = deepcopy(checks)
        entry = next(iter(damaged[table].values()))
        root = entry if table == "payloads" else entry["plan"]
        root["root"] = -1
        try:
            verify_plan(damaged, expected)
        except ValueError:
            continue
        raise ValueError(f"accepted negative root in {table}")


def verify_wraps(script, expected):
    # Pair the key with the actual callee. Swapping two keys preserves the inventory.
    require(script.count("__kioCheck(") == len(expected), "wrong checked wrapper count")
    for key, (module, _, owner) in expected.items():
        check = f"__kioCheck({json.dumps(key)}, "
        if owner[0] == "host":
            host = f'const owner = __kioHostOwner(["{module}"]); return Object.freeze({{ '
            require(host + f'touch: {check}__kioHostItem(owner, "touch", "{module}.touch"))'
                    in script, key)
        else:
            callee = ".".join([module.upper(), *owner[1:]])
            functions = re.findall(r"function (\w+)\(\w+\) \{ return \(" + re.escape(callee)
                                   + r"\)\(\w+\); \}", script)
            require(len(functions) == 1, callee)
            fn, = functions
            require(f"{fn} = {check}{fn});" in script, key)


def exercise_python(path, expected):
    program = runpy.run_path(str(path))
    reads = []

    class Trace(dict):
        def __getitem__(self, key):
            reads.append(key)
            return super().__getitem__(key)

    checks = program["_KIO_CHECKS"]
    check_plan(checks, expected)
    checks["sites"] = Trace(checks["sites"])
    calls = []
    exports = program["create"]({
        module: {"touch": lambda value, name=module: calls.append((name, value))}
        for module in MODULES
    })
    for module, arity in MODULES.items():
        values = getattr(exports, module)
        argument = None
        for _ in range(arity - 1):
            argument = {"left": None, "right": argument}
        require(values.see.label == f"{module}.see", module)
        require(values.see(argument) is None and calls == [(module, argument)], module)
        calls.clear()
        for name in MEMBERS:
            member = getattr(values, name)
            require(member.mk.label == f"{module}.{name}.mk", name)
            require(member.get.label == f"{module}.{name}.get", name)
            require(member.get(member.mk(argument)) == argument, (module, name))
    require(sorted(reads) == sorted(expected), "wrong Python checked sites")


def main():
    table, work, full = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    facade = (src / "backends/boundary_facade.rs").read_text(encoding="utf-8")
    code = "impl<P> Type<P> {\n"
    code += method(ast, "pub fn right_spine_product(")
    code += method(ast, "pub fn right_spine_take(")
    code += "}\n"
    code += "#[derive(Clone, Copy, PartialEq)]\n"
    code += definition(facade, "pub(crate) enum CallableSourceParamAdapter {")
    code += definition(facade, "pub(crate) struct CallableSourceParamLayout {")
    code += definition(facade, "pub(crate) struct CallableValueStageLayout {")
    code += "impl CallableSourceParamLayout {\n"
    code += method(facade, "pub(crate) fn facade_slots(")
    code += method(facade, "pub(crate) fn adapter(")
    code += "}\nimpl CallableValueStageLayout {\n"
    code += method(facade, "pub(crate) fn source_params(")
    code += method(facade, "pub(crate) fn public_parameter_count(")
    code += method(facade, "fn from_canonical_source_params(")
    code += method(facade, "fn from_facade_function(")
    code += "}\n"
    code += definition(facade, "fn validate_function_execution_layout(")
    start = facade.index("let slots = if *abi_arity == 0")
    end = facade.index("tasks.push(BuildTask::FinishFunction", start)
    code += """
fn public<'a>(param: &'a Box<Type<Routed>>, abi_arity: &usize) -> Vec<&'a Type<Routed>> {
""" + textwrap.dedent(facade[start:end]) + "slots\n}\n"
    runtime = (src / "backends/serialized_runtime_ir.rs").read_text(encoding="utf-8")
    plan = definition(runtime, "pub(crate) fn host_check_plan(")
    start = plan.index("let mut domains =")
    end = plan.index("sites.insert(", start)
    code += """
fn checked(entry: &Entry, execution: &Execution<'_>) -> Vec<Vec<usize>> {
""" + textwrap.dedent(plan[start:end]) + "domains\n}\n"
    compare(table, work, "packets", "layout.rs", code)
    check_sites(full.resolve(), work / "boundary-sites")
    print("Checked all 12 sites in each of JS, TS and Python.")
    print("Rust and Lean agree on 5,172 public, private and checked argument layouts.")


if __name__ == "__main__":
    main()
