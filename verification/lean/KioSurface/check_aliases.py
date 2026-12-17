"""Compare initial and recursive alias measures at a real macro call."""
from itertools import product
from pathlib import Path
import subprocess
import sys


SOURCE = """mod main;
import __comptime__;
import __intrinsics__;

type Twice[*F][A] = F[F[A]];
host type Pair[A][B];
type Wrap[T] = Pair[T];
type Dup[A] = Pair[A][A];
type Forget[_A] = .;
type Layer[X] = Twice[Wrap[.]][X];
type State = . | .;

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

def main():
    table, work, kio = map(Path, sys.argv[1:])
    package = work / "alias-measures"
    package.mkdir()
    (package / "probe.pkg.kio").write_text("pkg probe;\nbuild { cache (); }\n", encoding="utf-8")
    rows = [line.split() for line in table.read_text(encoding="utf-8").splitlines()]
    if len(rows) != 8 or len({name for name, _ in rows}) != len(rows):
        sys.exit("incomplete alias table")
    for (initial, root), (argument, child) in product(rows, repeat=2):
        source = SOURCE.replace("ROOT", initial).replace("NEXT", argument)
        (package / "main.kio").write_text(source, encoding="utf-8")
        reply = subprocess.run([kio, "check", "--no-cache"], cwd=package,
                               capture_output=True, text=True)
        key = f"root={root}, current={root}, next={child}"
        status = 0 if int(child) < int(root) else 16
        if reply.returncode != status or (status == 16 and key not in reply.stderr):
            sys.exit(f"{initial} then {argument}: expected status {status} ({key})\n"
                     + reply.stdout + reply.stderr)
    print("The compiler agrees with Lean on 64 alias descent decisions.")


if __name__ == "__main__":
    main()
