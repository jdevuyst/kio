"""Exercise the proof entry with a transitive import and a caller-supplied object."""

import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from check_inventory import check_inventory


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
    (inputs / "axioms.expected").touch()
    (inputs / ".lake").mkdir()
    (inputs / ".lake/Hidden.lean").touch()
    receipt = build / "checked"
    receipt.write_text("Run.lean\naxioms.expected\n")
    check_inventory(inputs, build)
    (inputs / "KioPrime/Unused.lean").touch()
    (inputs / "KioPrime/Unused.olean").touch()
    (ambient / "Unused.olean").touch()
    (inputs / "extra-axioms.expected").touch()
    receipt.write_text("axioms.expected\n")
    try:
        check_inventory(inputs, build)
    except SystemExit as failure:
        if str(failure).splitlines()[1:] != ["KioPrime/Unused.lean", "Run.lean", "extra-axioms.expected"]:
            raise
    else:
        raise SystemExit("unexecuted Lean inputs went undetected")
    print("Lean inventory: missing driver, missing import and skipped axiom comparison detected")
