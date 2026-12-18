"""Compare initial and recursive alias measures at a real macro call."""
from itertools import product
from pathlib import Path
import subprocess
import sys


HEADER = """mod main;
import __comptime__;
import __intrinsics__;

"""

LOCAL = """type Twice[*F][A] = F[F[A]];
host type Pair[A][B];
type Wrap[T] = Pair[T];
type Dup[A] = Pair[A][A];
type Forget[_A] = .;
type Layer[X] = Twice[Wrap[.]][X];
"""

PROBE = """type State = . | .;

pure fn probe_impl(ct: __Comptime__, _source: __Type__, _value: __Checked_term__) -> __Checked_term__ {
  __structural_recur__(ct)[__Type__][State][__Checked_term__](
    __reflect_type__(ct)[ROOT],
    __left__[.][.](()),
    .(recur: (__Type__ & State) -> __Checked_term__, _fuel: __Type__, input: State) -> __Checked_term__ {
      __either__[.][.][__Checked_term__](
        input,
        .(_first: .) -> __Checked_term__ {
          recur(__reflect_type__(ct)[NEXT], __right__[.][.](()))
        },
        .(_last: .) -> __Checked_term__ { __term_unit__(ct) }
      )
    }
  )
}

macro probe : [Source] Source -> . { impl probe_impl }
pub fn run() { probe(()) }
"""

ORIGIN = """mod origin;
pub host type Outer[A][B];
"""

OPERATIONS = """pub type Forward[A] = [T] A -> T;
pub type Twice[*F][X] = F[F[X]];
pub type Wrap[T] = Outer[T];
"""

PROVIDER = "pub type T = . & .;\n"
OWN = "pub type Own = T & T;\n"

MIDDLE = """mod middle;
import origin { type Forward as Wrap }
import origin as src;
pub type Cross[T] = src.Twice[src.Wrap[T]][Wrap[T]];
"""

IMPORTS = """import origin as ext;
import middle { type Cross as Derived }
import origin { type Forward as Forwarding }"""

CALLER = """type T = . | (. & .);
type Local[T] = Forwarding[T];
"""


def matches(stderr, root, child):
    expected = f"(root={root}, current={root}, next={child})"
    return any("error[totality-error]" in line and expected in line for line in stderr.splitlines())


def compare(package, kio, template, rows, stage="local"):
    for (initial, root), (argument, child) in product(rows, repeat=2):
        source = template.replace("ROOT", initial).replace("NEXT", argument)
        (package / "main.kio").write_text(source, encoding="utf-8")
        reply = subprocess.run([kio, "check", "--no-cache"], cwd=package,
                               capture_output=True, text=True)
        key = f"root={root}, current={root}, next={child}"
        status = 0 if int(child) < int(root) else 16
        if reply.returncode != status or (status == 16 and not matches(reply.stderr, root, child)):
            sys.exit(f"{stage}, {initial} then {argument}: expected status {status} ({key}), got {reply.returncode}\n"
                     + reply.stdout + reply.stderr)


def main():
    wrong = "error[totality-error]: no descent (root=1, current=1, next=10)"
    if matches(wrong, 1, 1):
        sys.exit("measures compared by prefix")
    table, imported, work, kio = map(Path, sys.argv[1:])
    package = work / "alias-measures"
    package.mkdir()
    (package / "probe.pkg.kio").write_text("pkg probe;\nbuild { cache (); }\n", encoding="utf-8")
    rows = [line.split() for line in table.read_text(encoding="utf-8").splitlines()]
    if len(rows) != 8 or len({name for name, _ in rows}) != len(rows):
        sys.exit("incomplete alias table")
    compare(package, kio, HEADER + LOCAL + PROBE, rows)
    print("The compiler agrees with Lean on 64 local alias descent decisions.")

    rows = [line.split("\t") for line in imported.read_text(encoding="utf-8").splitlines()]
    if len(rows) != 12 or len({name for name, _ in rows}) != len(rows):
        sys.exit("incomplete imported alias table")
    (package / "middle.kio").write_text(MIDDLE, encoding="utf-8")
    for grown in (False, True):
        # Move an independent declaration ahead of a binder. Give the
        # caller another import with the same leaf under a new qualifier.
        origin = ORIGIN + OPERATIONS + PROVIDER + OWN
        imports = IMPORTS
        if grown:
            origin = ORIGIN + PROVIDER + OPERATIONS + OWN + "pub type Extra = .;\n"
            imports = "import other as spare;\n" + imports
            (package / "other.kio").write_text("mod other; pub type T = .;\n", encoding="utf-8")
        (package / "origin.kio").write_text(origin, encoding="utf-8")
        template = HEADER + imports + "\n" + CALLER + PROBE
        compare(package, kio, template, rows, "extended" if grown else "imported")
    print("The compiler agrees with Lean on 144 imported pairs before and after growth.")


if __name__ == "__main__":
    main()
