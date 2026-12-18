"""Run the Rust evaluator's value and projection walkers on Lean's witnesses."""
from pathlib import Path
import os
import re
import subprocess
import sys


def extract(text, start, end):
    if text.count(start) != 1 or text.count(end) != 1:
        sys.exit(f"update the fuel walker boundaries between {start} and {end}")
    first, last = text.index(start), text.index(end)
    if first >= last:
        sys.exit("fuel walker boundaries are out of order")
    return text[first:last]


def arguments(src, here, folder):
    aliases = (src / "pass/typecheck_core/aliases.rs").read_text(encoding="utf-8")
    ids = extract(aliases, "struct AliasViewId(", "enum AliasViewScope<")
    active = extract(aliases, "    fn activate_arena(", "    fn context(&self,")
    length = extract(aliases, "    fn arg_rope_len(", "    fn alloc_context(")
    methods = extract(aliases, "    fn arg_leaf(", "    fn resolve_alias(\n")
    text = ("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n" + ids +
            "impl Arena {\n" + active + length + methods + "}\n")
    (folder / "materializer.rs").write_text(text, encoding="utf-8")
    (folder / "arguments.rs").write_bytes((here / "arguments.rs").read_bytes())


def inventory(src, folder):
    # Compile the production guards independently of the proof's
    # exhaustive match. Keep each guard paired with the call it guards.
    catalog = (src / "comptime.rs").read_text(encoding="utf-8")
    declaration, = re.findall(r"^(pub enum ComptimeBuiltin \{\n[^{}]+)\n\}$", catalog, re.M)
    variants = [line.strip().removesuffix(",") for line in declaration.splitlines()[1:]]
    if not all(name.isidentifier() for name in variants):
        sys.exit("review compile-time builtin declarations")
    names = ", ".join("Self::" + name for name in variants)
    types = extract(catalog, "    pub fn is_type_name(", "    pub fn is_value_name(")
    folds = extract(catalog, "    pub fn is_fold(", "    pub fn is_term_helper(")
    engine = (src / "normalization/execution.rs").read_text(encoding="utf-8")
    branch = (src / "normalization/execution/branch_callback.rs").read_text(encoding="utf-8")
    primitive = extract(engine, "    fn primitive(", "    fn reflect(")
    reflect = extract(engine, "    fn reflect(", "    fn structural_recur(")
    guards = {}
    for test, body in re.findall(r"^        if (matches!\(\n +builtin,\n[^)]+\)) \{\n"
                                 r"(.*?)^        \}$", reflect, re.M | re.S):
        call, = re.findall(r"return self\.(\w+)\(", body)
        if call in guards:
            sys.exit(f"duplicate reflection route to {call}")
        guards[call] = test
    calls = re.findall(r"return self\.(\w+)\(", reflect)
    if (set(guards) != {"fold_items", "type_fold", "binder_callback", "reflected_branch"}
            or sorted(calls) != sorted([*guards, "structural_recur"])):
        sys.exit("review primitive dispatch guards")
    guards["thunk"], = re.findall(r"if (builtin == ComptimeBuiltin::\w+) \{", primitive)
    guards["recur"], = re.findall(r"if (builtin == ComptimeBuiltin::\w+)\s+&& let Some\(\[fuel,", reflect)
    boolean, = re.findall(r"if (matches!\(\s+source\.builtin,\s+[^)]+\)) \{[^{}]*"
                          r"\{\s*return None;\s*\}\s*return Some\(\(Finish::Boolean,", branch)
    guards["boolean"] = boolean.replace("source.builtin", "builtin")
    for block, target in [(primitive, "return self.task(Task::Handler {"),
                          (reflect, "return self.structural_recur(fuel, input, step, result);"),
                          (reflect, "reflect_leaf(builtin, &args, self.ctx)")]:
        if block.count(target) != 1:
            sys.exit("review primitive call to " + target)
    predicates = "".join(f"fn {name}(builtin: ComptimeBuiltin) -> bool {{ {test} }}\n"
                         for name, test in guards.items())
    (folder / "builtins.rs").write_text(
        "#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n" + declaration + "\n}\n"
        "impl ComptimeBuiltin {\n" + types + folds +
        f"const ALL: &[Self] = &[{names}];\n}}\n" + predicates, encoding="utf-8")


def main():
    table, ropes, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src"
    recur = (src / "normalization/structural_recursion.rs").read_text(encoding="utf-8")
    fills = (src / "pass/typecheck_core/apply/fills.rs").read_text(encoding="utf-8")
    methods = extract(fills, "    pub(crate) fn structural_measure(",
                      "    pub(crate) fn authenticates_fill_destination(")
    project = extract(fills, "fn projected_type_measure(", "pub(crate) fn projected_term_type(")
    walker = extract(recur, "enum FuelMeasureMode {", "fn refl_type_measure(")
    folder = work / "native-fuel"
    folder.mkdir()
    arguments(src, here, folder)
    inventory(src, folder)
    (folder / "main.rs").write_bytes((here / "fuel_table.rs").read_bytes())
    (folder / "inventory.rs").write_bytes((here / "inventory.rs").read_bytes())
    (folder / "walkers.rs").write_text(
        "impl Projected {\n" + methods + "}\n" + project +
        "#[derive(Clone, Copy)]\n" + walker, encoding="utf-8")
    binary = folder / ("fuel.exe" if os.name == "nt" else "fuel")
    subprocess.run(["rustc", "--edition=2024", "--cfg", 'feature="surface"',
                    "-Adead_code", "main.rs", "-o", binary], cwd=folder, check=True)
    rows = table.read_text(encoding="utf-8").splitlines()
    labels = {row.split(" ", 1)[0] for row in rows}
    seeds = {name for name in labels if "/" not in name}
    wanted = seeds | {a + "/" + b for a in seeds for b in seeds | {""}}
    if len(seeds) < 34 or labels != wanted or len(labels) != len(rows):
        sys.exit("expected all fuel witnesses, wrappers and ordered pairs")
    with table.open("rb") as data:
        subprocess.run([binary, ropes], stdin=data, check=True)
    print(f"Rust and Lean agree on {len(rows)} inputs at entry and on recursive edges.")


if __name__ == "__main__":
    main()
