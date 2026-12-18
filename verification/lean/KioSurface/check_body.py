"""Check the scope of the body proof against actual expression dispatches."""
import ast
from pathlib import Path
import re

from compare_native import definition, method


def cases(rust, indent):
    # Count outer arm patterns in rustfmt output. The same variant can
    # appear inside a different arm, for example in a nested closure.
    start = re.compile(" " * indent + r"(?:\| )?(?:crate::ast::)?Expr::")
    return {name for line in rust.splitlines() if start.match(line)
            for name in re.findall(r"\bExpr::(\w+)\s*\{", line.partition("//")[0].partition("=>")[0])}


def routed(source):
    phase = definition(source, "impl Phase for Routed {")
    extensions = dict(re.findall(r"^    type (Expr\w+) = ([^;]+);", phase, re.M))
    variants = definition(source, "pub enum Expr<P: Phase = Surface> {")
    definitions = re.findall(r"^    (\w+) \{\n(.*?)^    \},", variants, re.S | re.M)
    names = re.findall(r"^    (\w+)", variants, re.M)
    if names != [name for name, _ in definitions]:
        raise SystemExit("review changed Expr variant syntax")
    result = set()
    for name, body in definitions:
        witness = re.search(r"^        ext: P::(\w+),", body, re.M)
        if not witness or extensions[witness[1]] != "Never":
            result.add(name)
    return result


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


def readers(files):
    yield "JavaScript", cases(definition(files("js/emit.rs"), "\nfn lower_expr("), 8)
    yield "Go", cases(method(files("go/emit.rs"), "fn emit_into("), 12)
    for lang in ("rust", "swift"):
        yield lang, cases(method(files(f"{lang}/emit.rs"), "fn emit_expr("), 12)
    hs = files("haskell/native.rs")
    yield "Haskell pure", cases(method(hs, "fn emit_pure("), 12)
    yield "Haskell effectful", cases(method(hs, "fn emit_effectful("), 12)
    yield "Haskell children", cases(definition(hs, "fn routed_expr_children("), 8)
    wire = files("serialized_runtime_ir.rs")
    yield "runtime schema", set(re.findall(r"^    (\w+) \{", definition(wire, "enum RuntimeExpr {"), re.M))
    serializer = definition(wire, "fn runtime_expr_expected(")
    emitted = set()
    for arm in re.split(r"^        (?=Expr::)", serializer, flags=re.M):
        output = re.findall(r"\bRuntimeExpr::(\w+)\s*\{", arm)
        if output:
            tag = re.match(r"Expr::(\w+)", arm)[1]
            if output != [tag]:
                raise SystemExit(f"{tag} serialized as {output}")
            emitted.add(tag)
    yield "runtime writer", emitted
    java = method(files("java/runtime.java"), "private Object eval(")
    yield "Java", set(re.findall(r'^        case "(\w+)":', java, re.M))
    yield "Python", set(python_cases(files("python/runtime.py")))


def differences(tags, files):
    # Haskell can lift a pure leaf. A direct host call or a computed
    # type application always takes the effectful route. Check each
    # table independently so one route cannot mask a missing arm.
    leaves = {"Unit", "StrLit", "IntLit", "FloatLit", "BoolLit", "LowBoundRef",
              "LowHostFnValueRef", "LowModuleFnValueRef"}
    required = {
        "Haskell pure": tags - {"LowHostCall", "LowTypeApplication"},
        "Haskell effectful": tags - leaves,
        "Haskell children": tags - leaves,
    }
    for name, arms in readers(files):
        expected = required.get(name, tags)
        if name in {"JavaScript", "Go", "rust", "swift"}:
            # These exhaustive matches also eliminate impossible phase witnesses.
            arms &= tags
        if arms != expected:
            yield name, sorted(arms ^ expected)


def challenge(tags, files):
    # Keep both the real pure arm and a comment mentioning the missing
    # variant. Neither can implement a let that evaluates a host call.
    hs = files("haskell/native.rs")
    block = method(hs, "fn emit_effectful(")
    start = block.index("            Expr::Let {")
    end = block.index("\n            Expr::", start)
    edited = block[:start] + "            // Expr::Let { .. }" + block[end:]

    def omitted(path):
        return hs.replace(block, edited) if path == "haskell/native.rs" else files(path)

    if dict(differences(tags, omitted)) != {"Haskell effectful": ["Let"]}:
        raise SystemExit("failed to detect missing effectful let arm")


def main():
    root = Path(__file__).resolve().parents[3] / "kio-rs/src"
    tags = routed((root / "ast.rs").read_text(encoding="utf-8"))
    if not tags:
        raise SystemExit("no routed expressions found")

    def files(path):
        return (root / "backends" / path).read_text(encoding="utf-8")

    for name, changed in differences(tags, files):
        raise SystemExit(f"{name}: review changed dispatch {changed}")
    challenge(tags, files)
    build = (root / "cmd/build.rs").read_text(encoding="utf-8")
    for host in ("js", "ts"):
        if "backends::js::lower_package_to_factory_module_with_histories(" not in definition(
                build, f"fn {host}_backend("):
            raise SystemExit(f"review {host} body delegation")
    proof = Path(__file__).with_name("Backend.md").read_text(encoding="utf-8")
    section = proof.split("### Composing an expression body\n", 1)[1].split("\n### ", 1)[0]
    rows = re.findall(r"^\| ((?:`\w+`(?:, )?)+) \|", section, re.M)
    documented = re.findall(r"`(\w+)`", " ".join(rows))
    if sorted(documented) != sorted(tags):
        raise SystemExit(f"review body proof cases {documented} against {sorted(tags)}")
    print(f"Covered {len(tags)} routed forms in the body proof and host dispatch inventory")


if __name__ == "__main__":
    main()
