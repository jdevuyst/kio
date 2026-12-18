"""Exercise the proof entry with a transitive import and a caller-supplied object."""

import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from check_inventory import check_inventory, inspect_library


suite = Path(__file__).resolve().parent
with tempfile.TemporaryDirectory() as work:
    root = Path(work)
    project = root / 'verification' / 'lean'
    project.mkdir(parents=True)
    for name in ('check.sh', 'lakefile.toml', 'lake-manifest.json', 'lean-toolchain'):
        shutil.copyfile(suite / name, project / name)
    for library in ('KioPrime', 'KioSurface'):
        (project / library).mkdir()
        for source in (suite / library).glob('*.lean'):
            (project / library / source.name).touch()
    leaf = project / 'KioPrime/Types.lean'
    leaf.write_text('def digit : Nat := 7\n')
    (project / 'KioPrime/Kinding.lean').write_text('import KioPrime.Types\n')
    consumer = project / 'KioPrime/Typing.lean'
    consumer.write_text('import KioPrime.Kinding\ntheorem checkedDigit : digit = 7 := rfl\n')
    driver = project / 'Correspondence.lean'
    driver.write_text('import KioPrime.Typing\n#print axioms checkedDigit\ndef main : IO Unit := pure ()\n')
    # This first driver stops at the axiom comparison after its imports pass.
    (project / 'axioms.expected').write_text('axiom comparison sentinel\n')
    ambient = root / 'ambient'
    ambient.mkdir()
    shutil.copyfile(suite / 'lean-toolchain', ambient / 'lean-toolchain')
    (ambient / 'ForeignProof.lean').write_text('theorem foreignProof : True := True.intro\n')
    subprocess.run(['lean', '-o', 'ForeignProof.olean', 'ForeignProof.lean'], cwd=ambient, check=True)
    env = dict(os.environ, LAKE_CACHE_DIR=str(root / 'cache'), LEAN_PATH=str(ambient))

    def check(message):
        run = subprocess.run(['sh', project / 'check.sh', '--model-only'], env=env,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if run.returncode != 1 or message not in run.stdout:
            raise SystemExit(f'expected {message!r} in the proof check\n{run.stdout}')
        return run.stdout

    proof = "'checkedDigit' does not depend on any axioms"
    built = 'Built KioPrime.Typing'
    if built not in check(proof) or built in check(proof):
        raise SystemExit('the transitive proof must elaborate once across two fresh runs')
    previous = leaf.stat()
    leaf.write_text('def digit : Nat := 8\n')
    os.utime(leaf, ns=(previous.st_atime_ns, previous.st_mtime_ns))
    check('Typing.lean:2:')
    consumer.unlink()
    check("bad import 'KioPrime.Typing'")
    consumer.write_text('import ForeignProof\ntheorem checkedDigit : True := foreignProof\n')
    check("Typing.lean:1:0: unknown module prefix 'ForeignProof'")
    driver.write_text('import ForeignProof\n#print axioms foreignProof\ndef main : IO Unit := pure ()\n')
    check("Correspondence.lean:1:0: error: unknown module prefix 'ForeignProof'")
    print('Lean import cache: warm reuse, preserved timestamp, removed source and external import checked')

    # Exercise a completed driver and a restored dependency. A spare file
    # under the checkout or an ambient object must never cover an omission.
    build = root / "work"
    objects = build / ".lake/build/lib/lean"
    (objects / "KioPrime").mkdir(parents=True)
    (objects / "KioPrime/Types.olean").touch()
    inputs = root / "sources"
    (inputs / "KioPrime").mkdir(parents=True)
    (inputs / "KioPrime/Types.lean").touch()
    (inputs / "Run.lean").touch()
    (inputs / "axioms.expected").write_text(proof + "\n")
    (inputs / ".lake").mkdir()
    (inputs / ".lake/Hidden.lean").touch()
    receipt = build / "checked"
    receipt.write_text("Run.lean\naxioms.expected\n")
    drivers = build / "drivers"
    drivers.mkdir()
    # Keep the printed report identical, then add an axiom to a private proof.
    program = inputs / "Run.lean"
    program.write_text("theorem checkedDigit : 7 = 7 := rfl\n#print axioms checkedDigit\n"
                       "def main : IO Unit := pure ()\n"
                       "axiom hiddenDriver : False\nprivate theorem concealed : False := hiddenDriver\n")
    output = subprocess.check_output(["lean", "-DwarningAsError=true", "-o", drivers / "Run.olean",
                                      "--run", "Run.lean"], cwd=inputs, text=True)
    if output.strip() != proof:
        raise SystemExit(f"unexpected driver report: {output}")
    check_inventory(inputs, build)
    # A successful Lean proof alone does not run a compiler comparison.
    comparison = inputs / "KioSurface/check_example.py"
    comparison.parent.mkdir(exist_ok=True)
    comparison.touch()
    (comparison.parent / "support.py").touch()
    check_inventory(inputs, build, model_only=True)
    try:
        check_inventory(inputs, build)
    except SystemExit as failure:
        if str(failure).splitlines()[1:] != ["KioSurface/check_example.py"]:
            raise
    else:
        raise SystemExit("skipped compiler comparison went undetected")
    with receipt.open("a") as log:
        log.write("KioSurface/check_example.py\n")
    check_inventory(inputs, build)
    print("Lean inventory: a missing compiler comparison fails the full suite")
    report = inputs / "axioms.expected"
    for row, reason in [
        ("", "empty axiom review"),
        ("'checkedDigit' depends on axioms: [propext, skippedCheck]", "unexpected axioms ['skippedCheck']"),
        ("'checkedDigit' depends on axioms: [sorryAx]", "unexpected axioms ['sorryAx']"),
        ("'checkedDigit' depends on axioms: ", "invalid axiom report"),
    ]:
        report.write_text(row)
        try:
            check_inventory(inputs, build)
        except SystemExit as failure:
            if reason not in str(failure):
                raise
        else:
            raise SystemExit(f"axiom review accepted {row!r}")
    report.write_text(proof + "\n")
    # This proof never appears in the driver's report. Inspect the actual
    # imported object, with the approved report still in place.
    helper = inputs / "KioPrime/Types.lean"
    helper.write_text("axiom skippedCheck : False\nprivate theorem unused : False := skippedCheck\n")
    subprocess.run(["lean", "-DwarningAsError=true", "-o", objects / "KioPrime/Types.olean",
                    "KioPrime/Types.lean"], cwd=inputs, check=True)
    library, driver = inspect_library(build, check_inventory(inputs, build))
    for review, axiom in [(library, "skippedCheck"), (driver, "hiddenDriver")]:
        if (review.returncode != 1 or f"unproved declaration {axiom}" not in review.stdout
                or f"unexpected assumption {axiom} in" not in review.stdout):
            raise SystemExit(f"expected rejection of an unreported assumption\n{review.stdout}")
    print("Lean inventory: unreported assumptions, unchecked premises and missing reports detected")
    (inputs / "KioPrime/Unused.lean").touch()
    (inputs / "KioPrime/Unused.olean").touch()
    (ambient / "Unused.olean").touch()
    (inputs / "extra-axioms.expected").touch()
    receipt.write_text("axioms.expected\nKioSurface/check_example.py\n")
    try:
        check_inventory(inputs, build)
    except SystemExit as failure:
        if str(failure).splitlines()[1:] != ["KioPrime/Unused.lean", "Run.lean", "extra-axioms.expected"]:
            raise
    else:
        raise SystemExit("unexecuted Lean inputs went undetected")
    print("Lean inventory: missing driver, missing import and skipped axiom comparison detected")
