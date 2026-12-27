"""Exercise Python values and read the Python runtime with its own AST."""
import ast
import json
import runpy
import sys

MODULES = {"api": 2, "peer": 3}
MEMBERS = ("Other", "Visible")


def require(condition, context):
    if not condition:
        raise ValueError(context)


def exercise_python(path):
    program = runpy.run_path(str(path))
    reads = []

    class Trace(dict):
        def __getitem__(self, key):
            reads.append(key)
            return super().__getitem__(key)

    checks = program["_KIO_CHECKS"]
    result = json.dumps(checks)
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
    return {"reads": sorted(reads), "checks": json.loads(result)}


def python_cases(source):
    evaluate, = (node for node in ast.walk(ast.parse(source))
                 if isinstance(node, ast.FunctionDef) and node.name == "eval")
    # The loop consumes Let and Seq. Only its dispatch chain and the
    # following top-level tests can select the next operation.
    loop, *following = evaluate.body
    if not isinstance(loop, ast.While):
        raise SystemExit("review changed Python evaluation loop")
    for node in [*loop.body, *following]:
        while isinstance(node, ast.If):
            test = node.test
            if not (isinstance(test, ast.Compare) and isinstance(test.left, ast.Name)
                    and test.left.id == "tag"):
                raise SystemExit("review changed Python dispatch")
            op, = test.ops
            values = ast.literal_eval(test.comparators[0])
            if isinstance(op, ast.Eq) and isinstance(values, str):
                yield values
            elif isinstance(op, ast.In) and isinstance(values, tuple):
                yield from values
            else:
                raise SystemExit("review changed Python tag comparison")
            node = node.orelse[0] if len(node.orelse) == 1 else None


def package_inputs(request):
    header, body, exported = request
    require(ast.dump(ast.parse(header)) == ast.dump(ast.parse("import json")), "python interpreter")
    for public, names in exported:
        require(set(names) <= set(ast.literal_eval(public)), "python exports")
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
    "Call create() to get the package. No host functions are required."
    return _KIO_PACKAGE.create(host)
""")
    require([ast.dump(s) for s in entry] == [ast.dump(s) for s in expected.body],
            "python package handoff")
    require(isinstance(ast.literal_eval(binding(exports, "__all__")), list), "python exports")
    return {'ir': ir, 'paths': paths}


if __name__ == "__main__":
    mode, = sys.argv[1:]
    if mode == "sites":
        result = exercise_python(sys.stdin.read())
    elif mode == "package":
        try:
            result = package_inputs(json.load(sys.stdin))
        except ValueError as error:
            result = {"error": str(error)}
    elif mode == "dispatch":
        result = sorted(python_cases(sys.stdin.read()))
    else:
        raise ValueError(mode)
    json.dump(result, sys.stdout)
