"""Compare receiver insertion to the Rust method and the normalized calls."""
from pathlib import Path
import re
import subprocess
import sys

from compare_native import compare, definition


MODULE = """mod main;
import __comptime__;

pure fn pair_impl(_ct: __Comptime__, _a: __Type__, _b: __Type__, inputs: __Checked_term__)
    -> __Checked_term__ { inputs }
pub macro joined : [A][B] (A & B) -> (A & B) { block product; impl pair_impl }

pure fn keep[A](x: A) -> A { x }
pure fn pair[A](x: A, y: A) -> (A & A) { (x,y) }
pure fn triple[A](x: A, y: A, z: A) -> (A & A & A) { (x,y,z) }
pure fn later[A](x: A) -> A -> A { .(_y: A) -> A { x } }
pure fn family[A](_x: A) -> [B] B -> B { keep }
pure fn before[A](x: A, y: A) -> A -> (A & A & A) { .(z: A) -> A & A & A { (x,y,z) } }
pure fn after[A](x: A) -> (A & A) -> (A & A & A) { .(p: A & A) -> A & A & A { (x,p) } }
"""


BLOCKS = """pub macro hold : [A][B] (A & (. -> B)) -> (A & (. -> B)) { block thunk; impl pair_impl }
pub macro steps : [S][T] (S & (S -> T)) -> (S & (S -> T)) { block sequence; impl pair_impl }

type { Box[A] : A { mk; get }; }
pure fn bind[A][B](v: Box[A], k: A -> Box[B]) -> Box[B] { k(Box.get(v)) }
pure fn run[S][T](p: S & (S -> T)) -> T { let .(s,f) = p; f(s) }
equiv lazy[A](a:A) { run(().>hold { let b = a; b }); a }
equiv seq[A](a:A,b:A) {
  run(bind.>steps { let x <- Box.mk(a); let z = b; let .(y: A) <- Box.mk(z); Box.mk((x,y)) });
  Box.mk((a,b))
}
type { Twin[A] : A & A { mk; get }; }
pure fn twice[A][B](v: Twin[A], k: A -> Twin[B]) -> Twin[B] {
  let .(x,y) = Twin.get(v);
  let .(l,_u) = Twin.get(k(x));
  let .(_v,r) = Twin.get(k(y));
  Twin.mk(l,r)
}
equiv many[A](a:A,b:A) {
  run(steps { Twin.mk((),()); let x <- Twin.mk(a,b); Twin.mk(x,x) }.<twice);
  Twin.mk(a,b)
}
equiv omitted() { run(().>hold {}); () }
equiv product[A](a:A,b:A) { ().>joined { a; b }; ((),(a,b)) }
host type Ticket;
type { Stop[A] : Ticket { mk; get }; }
pure fn skip[A][B](v: Stop[A], _k: A -> Stop[B]) -> Stop[B] { Stop.mk[B](Stop.get(v)) }
equiv never(a: Ticket, b: Ticket) {
  run(skip.>steps { let _x <- Stop.mk[.](a); Stop.mk[.](b) });
  Stop.mk[.](a)
}
"""


def run(kio, package, claims, status, message):
    (package / "main.kio").write_text(MODULE + claims, encoding="utf-8")
    result = subprocess.run([kio, "test", "--no-cache"], cwd=package, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if result.returncode != status or message not in result.stdout:
        sys.exit(f"expected {status} and {message!r} for {claims}\n{result.stdout}")
    return result.stdout


def claim(name, call, expected):
    used = set(re.findall(r"\b[abr]\b", f"{call} {expected}"))
    args = ", ".join(f"{p}: A" for p in "abr" if p in used)
    return f"equiv {name}[A]({args}) {{ {call}; {expected} }}\n"


def check(source, table, package, kio):
    body = "#[derive(Clone, Copy)]\n" + definition(source, "pub enum UfcsFlavor {")
    body += definition(source, "impl UfcsFlavor {")
    compare(table, package.parent, "splice", "production.rs", body)
    (package / "probe.pkg.kio").write_text(
        "pkg probe; build { cache (); } bridge { main; }\n", encoding="utf-8")
    cases = [line.split("|") for line in (package / "arms").read_text().splitlines()]
    rejected = (package / "reject").read_text().splitlines()
    if len(cases) != 28 or len(rejected) != 8:
        sys.exit("unexpected splice case count")
    text = "".join(claim(*case) for case in cases)
    result = run(kio, package, text, 0, "pass equiv")
    for name, _, _ in cases:
        if f"pass equiv `{name}`" not in result:
            sys.exit(f"missing {name}\n{result}")
    run(kio, package, claim("wrong", "r.>>pair(a)", "(r,a)"), 50, "fail equiv `wrong`")
    for call in rejected:
        run(kio, package, claim("bad", call, "r"), 11, "an explicitly empty UFCS argument list")
    result = run(kio, package, BLOCKS, 0, "pass equiv")
    for name in ("lazy", "seq", "many", "omitted", "product", "never"):
        if f"pass equiv `{name}`" not in result:
            sys.exit(f"missing {name}\n{result}")
    for bad, error in [
        ("().>hold { let x <- (); x }", "only in a sequence block"),
        ("().>joined { let x = (); x }", "independent expressions"),
        ("bind.>steps {}", "sequence block requires a final expression"),
        ("().>hold { let x = (); }", "thunk block requires a final expression"),
    ]:
        run(kio, package, BLOCKS + f"equiv bad() {{ {bad}; () }}\n", 14, error)
    print("Checked 516 insertion decisions, 34 equalities, a swapped receiver and 12 rejections.")


if __name__ == "__main__":
    ast = Path(__file__).resolve().parents[3] / "kio-rs/src/ast.rs"
    check(ast.read_text(encoding="utf-8"), *map(Path, sys.argv[1:]))
