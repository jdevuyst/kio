"""Build the regular report targets and classify direct libFuzzer runs."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[2]
WORKSPACE = ROOT / "kio-rs"
FUZZ = WORKSPACE / "fuzz"
CARGO_FUZZ = ["sh", str(ROOT / "ci" / "cargo.sh"), "fuzz"]
FINDINGS = {70: "timeout", 71: "oom", 77: "crash"}


def run_target(binary, corpus, artifacts, budget):
    target = binary.stem
    corpus.mkdir(parents=True, exist_ok=True)
    artifacts.mkdir(parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix="run-", dir=artifacts))
    per_input = min(3, budget)
    deadline = budget + per_input + 2
    command = [
        binary,
        corpus,
        f"-artifact_prefix={run}{os.sep}",
        f"-max_total_time={budget}",
        f"-timeout={per_input}",
    ]
    print(f"\n---- fuzz target: {target} (budget {budget}s, watchdog {deadline}s) ----", flush=True)
    try:
        status = subprocess.run(command, timeout=deadline, check=False).returncode
        finding = FINDINGS.get(status)
        if finding:
            inputs = sorted(path for path in run.glob(f"{finding}-*") if path.is_file())
            if inputs:
                for path in inputs:
                    print(f"fuzz/{target}: {finding} finding: {path}")
                return True
        if status == 0 and not any(run.iterdir()):
            print(f"fuzz/{target}: no findings within budget")
            return True
        print(f"fuzz/{target}: unexpected libFuzzer exit {status}", file=sys.stderr)
    except subprocess.TimeoutExpired:
        print(f"fuzz/{target}: watchdog stopped an incomplete run after {deadline}s", file=sys.stderr)
    except OSError as error:
        print(f"fuzz/{target}: cannot run libFuzzer: {error}", file=sys.stderr)
    finally:
        if any(run.iterdir()):
            print(f"fuzz/{target}: retained artifacts in {run}")
        else:
            run.rmdir()
    return False


def main(budget, selected):
    targets = subprocess.check_output(CARGO_FUZZ + ["list"], cwd=WORKSPACE, text=True).split()
    if not targets:
        raise ValueError("the fuzz package declares no targets")
    if selected and selected not in targets:
        raise ValueError(f"unknown fuzz target: {selected}")
    rust = subprocess.check_output([os.environ["RUSTC"], "-vV"], text=True)
    host, = (line.removeprefix("host: ") for line in rust.splitlines() if line.startswith("host: "))
    target_dir = (WORKSPACE / (os.environ.get("CARGO_TARGET_DIR") or "fuzz/target")).resolve()
    build = CARGO_FUZZ + ["build", "--sanitizer", "none", "--target", host, "--target-dir", target_dir]
    if selected:
        build.append(selected)
        targets = [selected]
    subprocess.run(build, cwd=WORKSPACE, check=True)
    extension = ".exe" if os.name == "nt" else ""
    for target in targets:
        binary = target_dir / host / "release" / (target + extension)
        if not run_target(binary, FUZZ / "corpus" / target, FUZZ / "artifacts" / target, budget):
            return 1
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(int(sys.argv[1]), sys.argv[2]))
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"fuzz report: {error}", file=sys.stderr)
        sys.exit(1)
