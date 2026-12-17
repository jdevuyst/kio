"""Compare admission decisions with real builds, including whole-tree hits."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


def build(kio, root, *args):
    env = dict(os.environ, KIO_DEBUG_TIMING="build")
    return subprocess.run([kio, *args], cwd=root, env=env, encoding="utf-8",
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def snapshot(root):
    return {p.relative_to(root): p.read_bytes() if p.is_file() else None
            for p in root.rglob("*")}


def check(kio, root, outputs, reference, markers, target, state, warm, expected):
    dest = outputs / target
    saved = root.parent / "original"
    dest.rename(saved)
    if state != "missing":
        dest.mkdir()
    if state in ("matching", "wrong", "unmarked"):
        (dest / "extra.bak").write_bytes(b"preserve if rejected")
    if state in ("matching", "wrong"):
        source = target if state == "matching" else next(key for key in markers if key != target)
        (dest / ".kio-generated").write_bytes(markers[source])
    before = snapshot(outputs)
    args = [] if warm else ["--no-cache"]
    run = build(kio, root, *args, "build", target)
    context = f"{target} {state} warm={warm} expected {expected}\n{run.stdout}"
    if expected == "reject":
        if (run.returncode != 40 or "without a matching" not in run.stdout
                or ".kio-generated" not in run.stdout or snapshot(outputs) != before):
            sys.exit(context)
    else:
        hit = int(expected == "restore")
        timing = f"target={target} backend={target} artifact_hit={hit} "
        if run.returncode or timing not in run.stdout or snapshot(outputs) != reference:
            sys.exit(context)
    dest.rename(root.parent / f"result-{target}-{state}-{warm}")
    saved.rename(dest)


def main():
    table, work, kio = map(Path, sys.argv[1:])
    specs = Path(__file__).resolve().parents[3] / "specs/backends"
    hosts = sorted(p.stem for p in specs.glob("*.md") if p.name != "README.md")
    if not hosts:
        sys.exit("no backend specs for output admission")
    targets = hosts + ["kio-prime"]
    cases = [line.split() for line in table.read_text(encoding="utf-8").splitlines()]
    if len(cases) != 10:
        sys.exit("incomplete admission comparison")
    with TemporaryDirectory(dir=work) as tmp:
        root = Path(tmp) / "package"
        root.mkdir()
        outputs = root / "out"
        blocks = " ".join(f'target {name} {{ out "out/{name}"; }};' for name in targets)
        (root / "app.pkg.kio").write_text(
            'pkg app; build { cache "cache"; ' + blocks + ' }; bridge { main; }\n',
            encoding="utf-8")
        (root / "main.kio").write_text("mod main; fn empty() -> . { () }\n", encoding="utf-8")
        cold = build(kio, root, "build")
        if cold.returncode:
            sys.exit(cold.stdout)
        reference = snapshot(outputs)
        markers = {t: (outputs / t / ".kio-generated").read_bytes() for t in targets}
        for target in targets:
            for state, warm, expected in cases:
                check(kio, root, outputs, reference, markers, target, state, int(warm), expected)
    print(f"Output admission matched Lean on {len(cases) * len(targets)} builds.")


if __name__ == "__main__":
    main()
