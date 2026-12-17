"""Compare scheduled recursion with Lean at every possible cut in a short run."""

import sys
from pathlib import Path

from check_macros import PACKAGE, run


def source(mask, rows):
    lines = [
        "mod api;", "import __intrinsics__;", "host type Token;",
        "host fn expired[R]() -> R;",
        "fn drive0[S][R](_step: S -> (S | R), _s: S) -> R { expired[R]() }",
    ]
    for i in range(7):
        lines.append(f"host fn event{i}(v: Token) -> Token;")
        lines.append(
            f"fn drive{i+1}[S][R](step: S -> (S | R), s: S) -> R {{ "
            f"__either__(step(s), .(u: S) {{ drive{i}[S][R](step,u) }}, .(r: R) {{ r }}) }}"
        )
    claims = []
    for limit in range(8):
        lines.append(f"rec(drive{limit}) {{")
        for i in range(4):
            body = f"event{i}(v)"
            if i < 3:
                save = (mask >> i) & 1
                call = "recur(cont)" if save else "recur"
                body = f"{call} part{limit}_at{i+1}({body})"
                if save:
                    body = f"event{i+4}({body})"
            public = "pub " if i == 0 else ""
            lines.append(f"  {public}fn part{limit}_at{i}(v: Token) -> Token {{ {body} }};")
        lines.append("}")
        # Opaque applications distinguish resumes in reverse order, including
        # rewrites that leave the right answer but consume the wrong turn.
        expected = rows[mask, limit]
        term = "expired[Token]()" if expected == "expired" else "seed"
        if expected != "expired":
            for event in expected.split(","):
                term = f"event{int(event)}({term})"
        claims.append(f"equiv agrees{limit}(seed: Token) {{ part{limit}_at0(seed); {term} }}")
    claims.append("equiv wrong(seed: Token) { part7_at0(seed); seed }")
    return "\n".join(lines) + "\n", "\n".join(claims) + "\n"


def compare(full, case):
    report = run([full, "test", "--no-cache"], case, 50, contains="fail equiv `wrong`")
    for limit in range(8):
        if f"pass equiv `agrees{limit}`" not in report:
            raise SystemExit(f"{case}: unexpected loop result at {limit}\n{report}")


def check(table, build, full, prime):
    rows = {}
    for row in Path(table).read_text().splitlines():
        mask, limit, events = row.split()
        key = int(mask), int(limit)
        if key in rows:
            raise SystemExit(f"duplicate loop observation {key}")
        rows[key] = events
    if set(rows) != {(m, n) for m in range(8) for n in range(8)}:
        raise SystemExit("wrong loop observations")
    for mask in range(8):
        case = Path(build) / f"loop-{mask}"
        case.mkdir()
        (case / "probe.pkg.kio").write_text(PACKAGE)
        code, claims = source(mask, rows)
        (case / "api.kio").write_text(code + claims)
        compare(full, case)
        run([full, "build", "kio-prime", "--no-cache"], case)
        emitted = case / "out/prime"
        run([prime, "check", "--no-cache"], emitted)
        with (emitted / "api.kio").open("a") as module:
            module.write("\n" + claims)
        compare(full, emitted)
    print("64 recursive call and resume observations on source and emitted Kio′")


if __name__ == "__main__":
    check(*sys.argv[1:])
