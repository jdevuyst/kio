"""Reconcile Lean sources and axiom lists with this run's fresh build."""

import os
import re
import subprocess
import sys
from pathlib import Path


FOUNDATIONS = ("propext", "Quot.sound", "Classical.choice")


def fail(error):
    raise error


def check_assumptions(path):
    # A matching transcript can still have been regenerated after an
    # unproved assumption entered a theorem's dependency graph.
    rows = path.read_text(encoding="utf-8").splitlines()
    if not rows:
        raise SystemExit(f"{path}: empty axiom review")
    for line, row in enumerate(rows, 1):
        if re.fullmatch(r"'.+' does not depend on any axioms", row):
            continue
        result = re.fullmatch(r"'.+' depends on axioms: \[([^][]+)\]", row)
        if not result:
            raise SystemExit(f"{path}:{line}: invalid axiom report: {row}")
        extra = set(result[1].split(", ")) - set(FOUNDATIONS)
        if extra:
            raise SystemExit(f"{path}:{line}: unexpected axioms {sorted(extra)} in {row}")


def inspect_modules(build, modules, drivers):
    # An unreferenced helper need not occur in a driver's printed dependencies.
    # Check both imported declarations and the drivers' own proofs.
    def names(items):
        quoted = ("`" + ".".join(f"«{part}»" for part in name.split(".")) for name in items)
        return "[" + ", ".join(quoted) + "]"

    template = Path(__file__).with_name("assumptions.lean.in").read_text()
    review = build / "Assumptions.lean"
    review.write_text(template.replace("-- IMPORTS", "\n".join("import " + m for m in modules))
                      .replace("-- MODULES", names(modules))
                      .replace("-- DRIVERS", names(drivers))
                      .replace("-- FOUNDATIONS", names(FOUNDATIONS)))
    return subprocess.run(
        ["lean", "-DwarningAsError=true", review],
        cwd=build, env=dict(os.environ, LEAN_PATH=str(build / ".lake/build/lib/lean")),
        text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
    )


def inspect_library(build, inventory):
    modules, drivers = inventory
    # Each driver defines its own main. A fresh Lean process also releases
    # the memory mapped for the driver's imports before loading the next.
    if modules:
        yield inspect_modules(build, modules, [])
    for name in drivers:
        yield inspect_modules(build, [], [name])


def check_inventory(suite, build, *, model_only=False):
    objects = build / ".lake/build/lib/lean"
    checked = set((build / "checked").read_text().splitlines())
    skipped = []
    modules, drivers = [], []
    for directory, children, files in os.walk(suite, onerror=fail):
        children[:] = [name for name in children if not name.startswith(".")]
        for name in files:
            source = (Path(directory) / name).relative_to(suite)
            if name == "check.py" or (name.startswith("check_") and name.endswith(".py")):
                if (not model_only and source != Path("check_inventory.py")
                        and source.as_posix() not in checked):
                    skipped.append(source.as_posix())
                continue
            if not name.endswith((".lean", "axioms.expected")):
                continue
            if source.as_posix() in checked:
                if name.endswith("axioms.expected"):
                    check_assumptions(suite / source)
                elif (build / "drivers" / source.with_suffix(".olean")).is_file():
                    drivers.append(".".join(source.with_suffix("").parts))
                else:
                    skipped.append(source.as_posix())
                continue
            if source.suffix == ".lean" and (objects / source.with_suffix(".olean")).is_file():
                modules.append(".".join(source.with_suffix("").parts))
                continue
            skipped.append(source.as_posix())
    if skipped:
        raise SystemExit("Lean inputs not checked by the proof suite:\n" + "\n".join(sorted(skipped)))
    return sorted(modules), sorted(drivers)


if __name__ == "__main__":
    work = Path(sys.argv[1])
    if sys.argv[2:] not in ([], ["--model-only"]):
        sys.exit("usage: check_inventory.py BUILD [--model-only]")
    inventory = check_inventory(Path(__file__).resolve().parent, work, model_only=bool(sys.argv[2:]))
    for result in inspect_library(work, inventory):
        if result.returncode:
            print(result.stdout, end="", file=sys.stderr)
            if result.returncode < 0:
                sys.exit(f"Lean assumption check terminated by signal {-result.returncode}")
            sys.exit(result.returncode)
        print(result.stdout, end="")
