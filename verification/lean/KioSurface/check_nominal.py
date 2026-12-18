"""Exercise bridge selection and newtype projections on distinct declarations."""
from pathlib import Path
import re
import sys

from check_macros import PACKAGE, run
from compare_native import compare, definition, method


def constructors(work, full, prime):
    # The two hidden variables can occur in the opposite order to their
    # declaration. Both occurrences of the repeated variable must agree.
    rows = (work / "constructors.tsv").read_text(encoding="utf-8").splitlines()
    if len(rows) != 28 or len({row.rsplit("\t", 1)[0] for row in rows}) != 28:
        raise ValueError("expected 28 distinct constructor calls")
    accepted = 0
    for index, row in enumerate(rows):
        decl, payload, supplied, expected = row.split("\t")
        source = f"""mod api;
pub type {{ Box[A] <X> <Y>: {decl} {{ pub mk; pub get }} }}
pub fn seal[Tag][First][Second](payload: {payload}) -> Box[Tag] {{
  Box.mk{supplied}(payload)
}}
"""
        for role, compiler in (("full", full), ("prime", prime)):
            case = work / f"constructor-{index}-{role}"
            case.mkdir()
            (case / "probe.pkg.kio").write_text(PACKAGE, encoding="utf-8")
            (case / "api.kio").write_text(source, encoding="utf-8")
            if expected == "reject":
                run([compiler, "check", "--no-cache"], case, 14, contains="error[type-error]")
                continue
            run([compiler, "build", "kio-prime", "--no-cache"], case)
            emitted = case / "out" / "prime"
            run([prime, "check", "--no-cache"], emitted)
            # Rechecking alone could re-infer arguments that the compiler
            # forgot to materialize. Read the actual application as well.
            text = (emitted / "api.kio").read_text(encoding="utf-8")
            calls = re.findall(r"Box\.mk((?:\[\w+\])*)\(payload\)", "".join(text.split()))
            if calls != [expected]:
                raise ValueError(f"{case.name}: expected {expected}, found {calls}")
        accepted += expected != "reject"
    if accepted != 6:
        raise ValueError(f"expected six accepted constructor prefixes, got {accepted}")
    print("Both compilers produced six explicit witness lists and rejected 22 other calls.")


def members(work, ast, resolve):
    # Use the real memo and public lookup. Use the same two
    # kind vectors as the Lean graph enumeration.
    code = "#[derive(Clone, Debug, PartialEq, Eq)]\n" + definition(ast, "pub enum Kind {")
    code += "impl Kind {\n" + method(ast, "pub fn arrow_chain(") + "}\n"
    code += "#[derive(Clone)]\n" + definition(resolve, "enum IdentityAliasNode {")
    start = resolve.index("type IdentityAliasKey =")
    end = resolve.index("\n\n", start)
    code += resolve[start:end] + "\n"
    code += definition(resolve, "pub(crate) struct IdentityAliasNewtypeIndex {")
    code += "impl IdentityAliasNewtypeIndex {\n"
    code += method(resolve, "fn from_nodes(nodes:")
    code += method(resolve, "fn resolve_alias(")
    code += method(resolve, "pub(crate) fn terminal_key(")
    code += "}\n"
    compare(work / "members.tsv", work, "members", "index.rs", code)
    print("Lean and the Rust resolver agree on 1,000 alias graphs in six traversal orders.")


def arguments(work, full, prime):
    routes = {
        "local": ("", "Box"),
        "import": ("import origin { type Box }", "Box"),
        "rename": ("import origin { type Box as Root }", "Root"),
        "qualify": ("import origin as source;", "source.Box"),
    }
    rows = (work / "arguments.tsv").read_text(encoding="utf-8").splitlines()
    cases = {tuple(row.split("\t")[:3]) for row in rows}
    args = ["A", "B", ".", "A & B"]
    if len(rows) != 64 or cases != {(r, a, b) for r in routes for a in args for b in args}:
        raise ValueError("incomplete alias argument table")
    # Every alias body is legal. Use a phantom payload so that a failed
    # constructor lookup cannot be caused by a change in the payload type.
    box = "pub type { Box[A][B]: . { pub mk; pub get } }"
    for role, compiler in (("full", full), ("prime", prime)):
        case = work / f"forwarding-{role}"
        case.mkdir()
        (case / "origin.kio").write_text(f"mod origin;\n{box}\n", encoding="utf-8")
        package = PACKAGE.replace("bridge { api }", "bridge { api; origin; }")
        (case / "probe.pkg.kio").write_text(package, encoding="utf-8")
        api = case / "api.kio"
        for row in rows:
            route, a, b, outcome = row.split("\t")
            imports, head = routes[route]
            decl = box if route == "local" else ""
            source = f"mod api;\n{imports}\n{decl}\npub type Alias[A][B] = {head}[{a}][{b}];\n"
            result = "Box" if route == "local" else "direct.Box"
            if route != "local":
                source = source.replace("mod api;", "mod api; import origin as direct;")
            api.write_text(source, encoding="utf-8")
            run([compiler, "check", "--no-cache"], case)
            call = f"pub fn probe[A][B]() -> {result}[A][B] {{ Alias.mk[A][B](()) }}\n"
            api.write_text(source + call, encoding="utf-8")
            if outcome == "reject":
                run([compiler, "check", "--no-cache"], case, 14, diagnostic=["Alias.mk"])
            elif outcome == ("local" if route == "local" else "origin"):
                run([compiler, "check", "--no-cache"], case)
            else:
                raise ValueError(f"incorrect alias owner in {row}")
    print("Both compilers checked 64 legal aliases and their member lookups.")


def aliases(work, full, prime):
    # The member route and the type written in the signature need not
    # agree on a spelling. They must still reach the same declaration.
    box = "pub type { Box[A][B] <X> <Y>: A & Y & B & X & Y { pub mk; pub get } }"
    modules = {
        "origin": box,
        "other": box,
        "middle": "import origin as selected; pub type Wrap[A][B] = selected.Box[A][B];",
        "facade": "import middle { type Wrap as Root } pub type Wrap[P][Q] = Root[P][Q];",
        "api": """import facade { type Wrap as Alias }
import origin as source;
pub fn seal[A][B][L][R](p: A & R & B & L & R) -> source.Box[A][B] {
  Alias.mk[A][B](p)
}
pub fn open[A][B](box: source.Box[A][B]) -> B {
  Alias.get[A][B](box)[B](.[X][Y](_a: A, _y: Y, b: B, _x: X, _z: Y) { b })
}
""",
    }
    for role, compiler in (("full", full), ("prime", prime)):
        case = work / f"aliases-{role}"
        case.mkdir()

        def write(owner, body):
            (case / f"{owner}.kio").write_text(f"mod {owner};\n{body}\n", encoding="utf-8")

        for owner, body in modules.items():
            write(owner, body)

        def bridge(owners):
            text = PACKAGE.replace("bridge { api }", "bridge { api; " + owners + " }")
            (case / "probe.pkg.kio").write_text(text, encoding="utf-8")

        def accepted():
            run([compiler, "build", "kio-prime", "--no-cache"], case)
            out = case / "out" / "prime"
            run([prime, "check", "--no-cache"], out)
            text = "".join((out / "api.kio").read_text(encoding="utf-8").split())
            if text.count("Alias.mk[A][B][L][R](p)") != 1:
                raise ValueError(f"{role}: expected witnesses in terminal declaration order")

        bridge("origin;")
        accepted()
        grown = "import other as decoy;\n" + modules["api"]
        write("api", grown)
        accepted()
        if role == "full":
            # Construct through the alias, open directly, then ask a
            # neutral observer which hidden arguments it received.
            claim = """
host type L;
host type R;
host type Result;
equiv open_alias(observe: [U][V] . -> Result, x: L, y: R) {
  source.Box.get[.][.](seal[.][.][L][R](((), y, (), x, y)))[Result](.[X][Y](_a: ., _y: Y, _b: ., _x: X, _z: Y) {
    observe[X][Y](())
  });
  observe[L][R](());
}
"""
            write("api", grown + claim)
            run([full, "test", "--no-cache"], case, contains="pass equiv `open_alias`")
            write("api", grown + claim.replace("observe[L][R]", "observe[R][L]"))
            run([full, "test", "--no-cache"], case, 50, contains="fail equiv `open_alias`")
            write("api", grown)
        for owner, old, new, code, text in [
            ("origin", "pub mk", "mk", 14, "Alias.mk"),
            ("origin", "pub get", "get", 14, "Alias.get"),
            ("facade", "pub type", "type", 12, "Wrap"),
            ("middle", "Box[A][B]", "Box[B][A]", 14, "Alias.mk"),
            ("middle", "import origin", "import other", 14, "type mismatch"),
        ]:
            write(owner, modules[owner].replace(old, new))
            run([compiler, "check", "--no-cache"], case, code, diagnostic=[text])
            write(owner, modules[owner])
        # The bridge also needs each alias named by an exported type.
        write("api", grown.replace("source.Box", "Alias"))
        for names, missing in [("origin;", "facade.Wrap"), ("origin; facade;", "middle.Wrap"),
                               ("facade; middle;", "origin.Box")]:
            bridge(names)
            run([compiler, "check", "--no-cache"], case, 20, diagnostic=["bridge-error", missing])
        bridge("origin; middle; facade;")
        accepted()
    print("Both compilers retained the alias owner and rejected eight broken routes each.")


def main():
    table, work, full, prime = map(Path, sys.argv[1:])
    constructors(work, full, prime)
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    resolve = (src / "pass/resolve.rs").read_text(encoding="utf-8")
    members(work, ast, resolve)
    arguments(work, full, prime)
    aliases(work, full, prime)
    code = definition(ast, "pub enum Visibility {")
    code += "impl Visibility {\n"
    code += method(ast, "pub fn is_exported(&self)")
    code += "}\n"
    code += definition(ast, "pub(crate) enum NewtypeHostSurface<'a, P: Phase> {")
    code += definition(ast, "impl<'a, P: Phase> NewtypeHostSurface<'a, P> {")
    code += "impl<P: Phase> Newtype<P> {\n"
    code += method(ast, "pub(crate) fn is_host_exported(&self)")
    code += method(ast, "pub(crate) fn host_surface(&self)")
    code += "}\n"
    code += definition(resolve, "pub fn bridged_module_paths<P: Phase>(")
    code += definition(resolve, "pub(crate) struct IndexedNewtypeHostSurface<'a, P: Phase> {")
    code += definition(resolve, "pub(crate) fn public_newtype_host_surfaces<P: Phase>(")
    code += definition(resolve, "pub(crate) fn glob_matches(")
    code += definition(resolve, "fn glob_matches_at(")
    compare(table, work, "nominal", "surface.rs", code)
    print("The bridge and newtype surface agree with Lean on 54 visibility combinations.")


if __name__ == "__main__":
    main()
