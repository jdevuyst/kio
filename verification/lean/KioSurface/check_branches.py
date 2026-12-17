"""Compare actual emitters at the match boundary, with opaque recursive calls."""
import os
from pathlib import Path
import re
import subprocess
import sys

from branch_packages import packages
from compare_native import definition, method

HERE = Path(__file__).resolve().parent


def extract(src):
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    code = "impl<P> Type<P> {\n"
    code += method(ast, "pub fn right_spine_sum_slot_for_arity(") + "}\n"
    backends = src / "backends"

    def read(path):
        return (backends / path).read_text(encoding="utf-8")

    js = read("js/emit.rs")
    code += "const JS_RESERVED_WORDS: &[&str] = &[];\n"
    for signature in ["fn mangle_js_ident(", "struct MatchEmit<'a> {",
                      "struct MatchArmEmit<'a> {", "fn lower_enriched_match(",
                      "fn lower_enriched_match_arm("]:
        code += definition(js, signature)
    # The test binders p1, p2, ... cannot be native keywords.
    code += "const RUST_STRICT_RESERVED: &[&str] = &[];\nconst RUST_KEYWORDS: &[&str] = &[];\n"
    code += definition(read("rust/emit.rs"), "fn escape_rust_keyword(")
    code += definition(read("swift/emit.rs"), "fn swift_local_ident(")
    hs = read("haskell/native.rs")
    for signature in ["fn hs_local(", "fn render_native_pure_let(", "fn render_native_strict_force("]:
        code += definition(hs, signature)
    code += 'fn paren_ty(ty: &str) -> String { assert_eq!(ty, "Rank"); ty.into() }\n'
    code += "impl Context {\n"
    for name, path in [("go", "go/emit.rs"), ("rs", "rust/emit.rs"),
                       ("sw", "swift/emit.rs"), ("hs", "haskell/native.rs")]:
        emit = method(read(path), "fn emit_match(")
        code += emit.replace("fn emit_match(", f"fn emit_{name}(", 1)
    code += method(hs, "fn emit_match_chain(") + "}\n"

    data = read("serialized_runtime_ir.rs")
    matches = re.findall(r"Expr::EnrichedMatch \{[^{}]*\} => \{(\s*let scrutinee_ty = .*?)\n        }",
                         data, re.S)
    if len(matches) != 1:
        sys.exit("review serialization of recovered matches")
    wire = definition(data, "struct RuntimeArm {") + """
fn emit(scrutinee: &Expr, arms: &[EnrichedArm], scrutinee_ty: &Type<Routed>,
        scope: &Scope) -> RuntimeExpr {
    let types = Types;
    let result_ty = &0;
    let nested = |s: &Expr| RuntimeExpr::Token(render(s, &[]));
    let with_expected = |e: &Expr, expected: Option<&usize>| {
        assert_eq!(expected, Some(&0));
        RuntimeExpr::Token(render(e, &scope.0.borrow()))
    };
""" + matches[0] + "\n}\n"
    return code, wire


def render(src, work):
    code, wire = extract(src)
    (work / "wire.rs").write_text(wire, encoding="utf-8")
    (work / "renderers.rs").write_text(code, encoding="utf-8")
    (work / "main.rs").write_bytes((HERE / "branch_native.rs").read_bytes())
    binary = work / ("dispatch.exe" if os.name == "nt" else "dispatch")
    subprocess.run(["rustc", "--edition=2024", "main.rs", "-o", binary], cwd=work, check=True)
    return subprocess.check_output([binary], text=True).splitlines()

# Match complete statements. Only the recursive expressions and the
# payload type are symbolic. A new rendering needs a new reading here.
RC = r"::std::rc::Rc<dyn ::std::any::Any>"
INDEXED = {
    "js": (r"\(\(\) => \{ const __sum = __kioSumPayload\(input, (\d+)\); switch \(__sum\[0\]\) \{ ",
           r"case (\d+): return \(\(p(\d+)\) => x(\d+)\)\(__sum\[1\]\); ",
           'default: throw new Error("sum payload out of bounds"); } })()'),
    "go": (r"_variant, _payload := kioSumPayload\(pkg.host, input, (\d+)\) switch _variant \{ ",
           r"case (\d+): p(\d+) := _payload _ = p\2 x(\d+) ",
           'default: panic("kio erased body: invalid sum variant") }'),
    "rs": (r"\{ let __m: " + RC + r" = input; let \(__variant, __payload\) = "
           r"crate::__kio_runtime::sum_payload\(__m, (\d+)\); match __variant \{ ",
           r"(\d+) => \{ let p(\d+): " + RC + r" = __payload\.clone\(\); x(\d+) \}, ",
           '_ => unreachable!("kio erased body: invalid sum variant") } }'),
    "sw": (r"\{ \(\) -> Any in let __m = input; let \(__variant, __payload\) = "
           r"kioSumPayload\(__m, (\d+)\); switch __variant \{ ",
           r"case (\d+): let k_p(\d+) = __payload; _ = k_p\2; return x(\d+); ",
           'default: Swift::fatalError("kio erased body: invalid sum variant") } }()'),
}


def decode(language, text):
    if language in INDEXED:
        start, branch, end = INDEXED[language]
        head = re.match(start, text)
        if head:
            pos = head.end()
            rows = [head[1]]
            while match := re.compile(branch).match(text, pos):
                rows.append(",".join(match.groups()))
                pos = match.end()
            if text[pos:] == end:
                return rows
    elif language == "wire":
        if re.fullmatch(r"p\d+=x\d+( p\d+=x\d+)*", text):
            return [f"{b},{x}" for b, x in re.findall(r"p(\d+)=x(\d+)", text)]
    elif language in ("hs", "rank"):
        left = re.compile(r"\(case \((input|__r)\) of \{ Left k_p(\d+) -> \(x(\d+)\); Right __r -> \(")
        pos = 0
        rows = []
        while match := left.match(text, pos):
            if match[1] != ("__r" if rows else "input"):
                raise ValueError("wrong Haskell scrutinee")
            rows.append(f"{match[2]},{match[3]}")
            pos = match.end()
        last = (r"\(let \{ k_p(\d+) = __r \} in k_p\1 `seq` \(x(\d+)\)\)" if language == "hs"
                else r"\(let \{ k_p(\d+) :: Rank; k_p\1 = __r \} in seq @Rank k_p\1 \(x(\d+)\)\)")
        close = ") })" * len(rows)
        if rows and text.endswith(close) and (match := re.fullmatch(last, text[pos:-len(close)])):
            return rows + [",".join(match.groups())]
    raise ValueError(f"review {language} match emission: {text}")


def main():
    table, work, kio = map(Path, sys.argv[1:])
    folder = work / "native-branches"
    folder.mkdir()
    output = render(HERE.parents[2] / "kio-rs/src", folder)
    with table.open("w", encoding="ascii", newline="\n") as stream:
        for line in output:
            count, lang, text = line.split(" ", 2)
            print(count, lang, *decode(lang, text), file=stream)
        for n, host, parts in packages(work, kio):
            print(n, host, *parts, file=stream)


if __name__ == "__main__":
    main()
