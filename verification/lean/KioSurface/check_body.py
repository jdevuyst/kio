"""Check the scope of the body proof against actual expression dispatches."""
from pathlib import Path
import re

from compare_native import definition, method


def cases(rust):
    return set(re.findall(r"\bExpr::(\w+)\s*\{", rust))


def routed(ast):
    phase = definition(ast, "impl Phase for Routed {")
    extensions = dict(re.findall(r"^    type (Expr\w+) = ([^;]+);", phase, re.M))
    variants = definition(ast, "pub enum Expr<P: Phase = Surface> {")
    result = set()
    for name, body in re.findall(r"^    (\w+) \{\n(.*?)^    \},", variants, re.S | re.M):
        witness = re.search(r"^        ext: P::(\w+),", body, re.M)
        if not witness or extensions[witness[1]] != "Never":
            result.add(name)
    return result


def readers(files):
    yield "JavaScript", cases(definition(files("js/emit.rs"), "\nfn lower_expr("))
    yield "Go", cases(method(files("go/emit.rs"), "fn emit_into("))
    for lang in ("rust", "swift"):
        yield lang, cases(method(files(f"{lang}/emit.rs"), "fn emit_expr("))
    hs = files("haskell/native.rs")
    yield "Haskell", cases(method(hs, "fn emit_pure(") + method(hs, "fn emit_effectful("))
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
    python = files("python/runtime.py").split("    def eval(")[1].split("\n    def ")[0]
    yield "Java", set(re.findall(r'case "(\w+)":', java))
    yield "Python", set(re.findall(r'"(\w+)"', "\n".join(
        line for line in python.splitlines() if "if tag " in line)))


def main():
    root = Path(__file__).resolve().parents[3] / "kio-rs/src"
    tags = routed((root / "ast.rs").read_text(encoding="utf-8"))
    if not tags:
        raise SystemExit("no routed expressions found")
    for name, arms in readers(lambda file: (root / "backends" / file).read_text(encoding="utf-8")):
        if name in {"Java", "Python", "runtime schema", "runtime writer"} and arms != tags:
            raise SystemExit(f"{name}: review changed dispatch {sorted(arms ^ tags)}")
        if tags - arms:
            raise SystemExit(f"{name}: missing expression arms {sorted(tags - arms)}")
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
