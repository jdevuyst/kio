"""Exercise production case binders and name restoration under both scope orders."""
from pathlib import Path
import re
import subprocess
import sys
import textwrap

from compare_native import compare, definition


def check_claims(kio, work):
    package = work / "residual-claims"
    package.mkdir()
    (package / "law.pkg.kio").write_text("pkg law;\nbuild { cache (); }\n", encoding="utf-8")
    (package / "law.kio").write_text("""mod law;
import __intrinsics__;
fn swap[A](s: A | A) -> A | A {
  __either__[A][A][A | A](s, .(l) { __right__[A][A](l) }, .(r) { __left__[A][A](r) })
}
equiv twice[A](s: A | A) { swap[A](swap[A](s)); s }
equiv once[A](s: A | A) { swap[A](s); s }
equiv restore[A](p: A & A) {
  __pair__[A][A](__fst__[A][A](p), __snd__[A][A](p)); p
}
equiv different[A](p: A & A, q: A & A) {
  __pair__[A][A](__fst__[A][A](p), __snd__[A][A](q)); p
}
equiv nested[A](s: A | A, t: A | A) {
  __either__(s, .(x) { __either__(t, .(_a) { x }, .(b) { b }) }, .(y) { y });
  __either__(s, .(u) { __either__(t, .(_b) { u }, .(a) { a }) }, .(v) { v })
}
equiv capture[A](s: A | A, t: A | A) {
  __either__(s, .(x) { __either__(t, .(_a) { x }, .(b) { b }) }, .(y) { y });
  __either__(s, .(_u) { __either__(t, .(b) { b }, .(a) { a }) }, .(v) { v })
}
""", encoding="utf-8")
    result = subprocess.run([kio, "test"], cwd=package, capture_output=True, text=True)
    expected = {"pass": {"twice", "restore", "nested"}, "fail": {"once", "different", "capture"}}
    lines = re.findall(r"^  (pass|fail) equiv `([a-z]+)` in law", result.stdout, re.MULTILINE)
    want = {(status, name) for status, names in expected.items() for name in names}
    if result.returncode != 50 or len(lines) != len(want) or set(lines) != want:
        sys.exit("incorrect residual verdicts\n" + result.stdout + result.stderr)
    print("The compiler accepts three symbolic identities and distinguishes all three controls.")


def main():
    table, work, kio = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    core = (src / "normalization.rs").read_text(encoding="utf-8")
    code = (src / "normalization/execution/comparison.rs").read_text(encoding="utf-8")
    body = definition(code, "#[derive(Clone, Copy)]\nstruct Scope {")
    body += definition(code, "#[derive(Default)]\nstruct Names {")
    body += definition(core, "fn atom_eq_under(") + definition(core, "fn restore_renaming(")
    methods = textwrap.dedent(code[code.index("    fn maps("):code.index("    fn probe(")])
    body += "impl Engine {\n" + definition(methods, "fn maps(")
    body += definition(methods, "fn branch(") + "}\n"
    start = code.index("Some(Frame::Restore {")
    stop = code.index("_ => unreachable!", start)
    body += """impl Engine {
    fn restore(&mut self, equal: bool) -> Control {
        match self.frames.pop() {
""" + code[start:stop] + """
            None => panic!("missing branch restoration"),
        }
    }
}
"""
    compare(table, work, "residual", "production.rs", body)
    check_claims(kio, work)
    print("Case bindings agree in both orientations on 29,241 Lean comparisons.")


if __name__ == "__main__":
    main()
