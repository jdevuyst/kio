"""Compare the production representative loop and packet cursor with Lean."""
from itertools import product
import os
from pathlib import Path
import re
import subprocess
import sys

from compare_native import compare, definition


def opening(root, kio):
    # The observer is opaque. Each type and value operand stays visible
    # even when two inputs have identical types.
    root.mkdir()
    for change in ("none", "values", "witnesses", "unit", "unit-reversed"):
        # Reversing pairs also changes the argument. A unit observer
        # distinguishes the type applications even with identical values.
        unit = change in ("unit", "unit-reversed")
        lines = ["mod main;", "host type Text role(str);"]
        lines.extend(f"host type H{i};" for i in range(4))
        names = []
        for width in range(2, 5):
            types = list("ABCD"[:width])
            binders = "".join(f"[{t}]" for t in types)
            hidden = " ".join(f"<{t}>" for t in types)
            local = "_v" if unit else "v"
            args = ", ".join(f"{local}{i}: {t}" for i, t in enumerate(types))
            fields = " & ".join(types)
            domain = "." if unit else f"({fields})"
            values = "()" if unit else ", ".join(f"v{i}" for i in range(width))
            observer = f"{binders} {domain} -> Text"
            for public in range(3):
                name = f"open{width}{public}"
                names.append(name)
                box = f"Box{width}{public}"
                prefix = "".join(f"[{t}]" for t in "XY"[:public])
                fixed = "[.]" * public
                # Use every universal in the payload but exclude them
                # from the type arguments handed to the observer.
                layout = "".join(f"{t} & " for t in "XY"[:public])
                skipped = "".join(f"_tag{i}: ., " for i in range(public))
                slots = [f"H{i}" for i in range(width)]
                terms = [f"x{i}" for i in range(width)]
                params = ", ".join(f"{x}: {t}" for x, t in zip(terms, slots, strict=True))
                inputs = ", ".join(terms)
                partial = "".join(f"[{t}]" for t in slots[:-1])
                packed = "(), " * public + ", ".join(terms)
                if unit:
                    terms = ["()"]
                if change == "values":
                    terms[0] = "_second"
                if change in ("witnesses", "unit-reversed"):
                    slots.reverse()
                if change == "witnesses":
                    terms.reverse()
                expected = "".join(f"[{t}]" for t in slots)
                lines.append(f"""type {{ {box}{prefix} {hidden}: {layout}{fields} }}
fn reveal{width}{public}(observe: {observer}, {params}) -> Text {{
  let make = {box}.mk{fixed}{partial};
  let pack = make[H{width - 1}](({packed}));
  {box}.get{fixed}(pack)[Text](.{binders}({skipped}{args}) {{ observe{binders}({values}) }});
}}
equiv {name}(observe: {observer}, {params}, _second: H0) {{
  reveal{width}{public}(observe, {inputs});
  observe{expected}({", ".join(terms)});
}}""")
        (root / "main.kio").write_text("\n".join(lines) + "\n", encoding="utf-8")
        result = subprocess.run([kio, "test", "--no-cache"], cwd=root, capture_output=True)
        status, word = (0, "pass") if change in ("none", "unit") else (50, "fail")
        if result.returncode != status or any(
            f"{word} equiv `{name}` in main" not in result.stdout.decode() for name in names
        ):
            raise ValueError((change, result))
    print("Verified 18 openings and rejected 27 changes of witness order, payload or both.")


def replay(root, kio):
    root.mkdir()
    (root / "probe.pkg.kio").write_text(
        'pkg probe;\nbuild { cache "out/cache/"; }\nbridge { client; provider; }\n',
        encoding="utf-8")
    (root / "client.kio").write_text("""mod client;
import provider as q;
import provider { fn answer as renamed; fn delayed as callback }

equiv immediate() { renamed(); .t[q.Bool]; }
equiv qualified(q: .) { (q, q.answer()); (q, .t[q.Bool]); }
equiv invoke() { callback()(()); .t[q.Bool]; }
equiv delayed() { callback(); .(_x: .) -> q.Bool { .t[q.Bool] }; }
equiv shadow(renamed: .) { renamed; renamed; }
""", encoding="utf-8")
    names = {"immediate", "qualified", "invoke", "delayed", "shadow"}

    def run(status, hits):
        result = subprocess.run([kio, "test"], cwd=root, capture_output=True,
                                env={**os.environ, "KIO_DEBUG_EQUIV_CACHE": "1"})
        fresh = subprocess.run([kio, "test", "--no-cache"], cwd=root, capture_output=True)
        if not (result.returncode == fresh.returncode == status and result.stdout == fresh.stdout):
            raise ValueError((result, fresh))
        events = re.findall(r"^equiv-cache: (hit|miss) [a-f0-9]{64} client\.(\w+)",
                            result.stderr.decode(), re.MULTILINE)
        expected = [("hit" if name in hits else "miss", name) for name in names]
        if sorted(events) != sorted(expected):
            raise ValueError((events, expected, result.stderr))

    for flag, status, expected in [("t", 0, set()), ("f", 50, {"shadow"})]:
        (root / "provider.kio").write_text("""mod provider;
host type Bool role(bool);
fn hidden() -> Bool { .%s[Bool] }
pub fn answer() -> Bool { hidden() }
pub fn delayed() -> . -> Bool { .(_x: .) -> Bool { hidden() } }
""" % flag, encoding="utf-8")
        run(status, expected)
        run(status, names)
    print("Replayed passing and failing claims across private edits and comparison-time calls.")


def faults(root, kio, table):
    root.mkdir()
    (root / "app.pkg.kio").write_text("pkg app;\n", encoding="utf-8")
    header = """mod main;
import __comptime__;
pure fn narrow(ct: __Comptime__) {
  __structural_recur__(ct)[.][.][.](
    (), (), .(again: ((.) & .) -> ., _fuel: ., _state: .) -> . { again((), ()) }
  )
}
pure fn broad(ct: __Comptime__) {
  __structural_recur__(ct)[. & .][.][.](
    ((), ()), (), .(again: ((. & .) & .) -> ., _fuel: . & ., _state: .) -> . { again(((), ()), ()) }
  )
}
equiv timing(ct: __Comptime__) {
"""
    arms = {
        "a": ".(_unit: .) { () }",
        "n": ".(_unit: .) { narrow(ct) }",
        "b": ".(_unit: .) { broad(ct) }",
        "N": ".{ let _ignored = narrow(ct); .(_unit: .) { () } }()",
        "B": ".{ let _ignored = broad(ct); .(_unit: .) { () } }()",
    }
    claim = header.count("\n")
    seen = set()
    for row in table.read_text(encoding="utf-8").splitlines():
        case, expected = row.split(":", 1)
        seen.add(case)
        source = header + "".join(f"  {arms[c]};\n" for c in case) + "}\n"
        (root / "main.kio").write_text(source, encoding="utf-8")
        result = subprocess.run([kio, "test", "--no-cache"], cwd=root, capture_output=True,
                                text=True, env={**os.environ, "NO_COLOR": "1"})
        errors = [s for s in result.stderr.splitlines() if "error[" in s]
        if expected == "pass":
            if result.returncode or errors or "pass equiv `timing`" not in result.stdout:
                raise ValueError((row, result))
            continue
        site, size = expected.split(":")
        line, col = (claim, 1) if site == "claim" else (claim + 1 + int(site), 3)
        location = f"main.kio:{line}:{col}: error[totality-error]: "
        measure = f"(root={size}, current={size}, next={size})"
        if not (result.returncode == 16 and len(errors) == 1
                and errors[0].startswith(location) and errors[0].endswith(measure)):
            raise ValueError((row, result))
    if seen != {"".join(xs) for n in (2, 3) for xs in product(arms, repeat=n)}:
        raise ValueError("incomplete evaluation and comparison trials")
    print(f"Checked {len(seen)} claim outcomes including fault precedence, measure and span.")


def main():
    table, trials, work, kio = map(Path, sys.argv[1:])
    faults(work / "equiv-faults", kio, trials)
    opening(work / "equiv-opening", kio)
    replay(work / "equiv-replay", kio)
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    groups = (src / "cmd/test.rs").read_text(encoding="utf-8")
    cursor = (src / "normalization/execution/comparison.rs").read_text(encoding="utf-8")
    body = definition(groups, "fn group_by_nf_eq_checked(")
    for header in ("enum Tail {", "struct Args {", "impl Args {"):
        body += definition(cursor, header)
    compare(table, work, "equiv", "production.rs", body)
    print("Rust and Lean agree on 10,930 groupings or faults and 585 packet traversals.")


if __name__ == "__main__":
    main()
