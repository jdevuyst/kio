"""Compare the source hole and provider binder chosen for each generated alias."""

from itertools import product
from pathlib import Path
import sys

from check_macros import PACKAGE, run


FIELDS = ("closed", "first", "second", "bound-first", "bound-second")
USE = "pub fn probe() { consume(.(value: Outer[_][_]) { () }) }"
WRITTEN = """mod api;
import provider { type Outer }
fn consume(callback: Outer[.][.] -> .) { () }
""" + USE + "\n"


def field(choice, prefix):
    if choice == "closed":
        return "."
    formal = "First" if choice.endswith("first") else "Second"
    if choice.startswith("bound-"):
        return f"([{prefix}_outer][{prefix}_inner] {formal} -> {prefix}_inner)"
    return formal


def selects(output, hole, column):
    primary = [line for line in output.splitlines() if ": error[" in line]
    providers = [line.strip() for line in output.splitlines() if line.strip().startswith("--> ")]
    return (len(primary) == 1 and primary[0].startswith(f"api.kio:4:{hole}: error[type-error]:")
            and "cannot appear beneath a `forall`" in primary[0]
            and providers == [f"--> provider.kio:2:{column}"])


def check(full, prime, build):
    rows = [line.split("\t") for line in (build / "annotations.tsv").read_text().splitlines()]
    if [tuple(row[:2]) for row in rows] != list(product(FIELDS, repeat=2)):
        raise SystemExit("annotation comparisons do not enumerate the agreed source family")
    admitted = 0
    for left, right, prediction, expected_type in rows:
        case = build / f"annotation-{left}-{right}"
        case.mkdir()
        (case / "probe.pkg.kio").write_text(PACKAGE)
        (case / "api.kio").write_text(WRITTEN)
        alias = f"pub type Inner[First][Second] = {field(left, 'Left')} & {field(right, 'Right')};"
        (case / "provider.kio").write_text("mod provider;\n" + alias +
            "\npub type Outer[A][B] = Inner[B][A];\n")
        if prediction == "ok":
            if not expected_type:
                raise SystemExit(f"{case.name}: missing predicted structural type")
            shape = "fn shape(value: Outer[(. -> .)][(. & .)]) -> "
            (case / "api.kio").write_text(WRITTEN + shape + expected_type + " { value }\n")
            run([full, "build", "kio-prime", "--no-cache"], case)
            run([prime, "check", "--no-cache"], case / "out" / "prime")
            if (left, right) == ("first", "second"):
                (case / "api.kio").write_text(WRITTEN + shape + "((. -> .) & (. & .)) { value }\n")
                run([full, "check", "--no-cache"], case, 14, diagnostic=("type mismatch",))
            admitted += 1
        else:
            source, binder = map(int, prediction.split(":"))
            hole = [i + 1 for i, char in enumerate(USE) if char == "_"][source]
            # The secondary span starts at the provider's opening bracket.
            binder_name = ("Left_outer", "Left_inner", "Right_outer", "Right_inner")[binder]
            column = alias.index("[" + binder_name + "]") + 1
            output = run([full, "check", "--no-cache"], case, 14)
            if not selects(output, hole, column):
                raise SystemExit(f"{case.name}: expected hole column {hole}, "
                                 f"provider binder column {column}\n{output}")
    print(f"Annotation routes: {len(rows)} programs, {admitted} admitted, "
          f"{len(rows) - admitted} matched source and provider locations.")


if __name__ == "__main__":
    check(sys.argv[1], sys.argv[2], Path(sys.argv[3]))
