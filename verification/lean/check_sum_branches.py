"""Compare the two well-typed iota steps with Kio's symbolic normalizer."""

import subprocess
import sys
from pathlib import Path


def compare(compiler, folder, branch, expected_exit, message):
    # These are surface test claims. Both compilers have already checked
    # the explicit module before it receives an equivalence block.
    subject = folder / "api.kio"
    original = subject.read_text()
    expression = (folder / f"{branch}.kio-expr").read_text()
    try:
        # Distinct opaque values keep the two selected results distinguishable.
        subject.write_text(original + "\nhost type Opaque;\n"
                           "equiv dispatch(payload: Opaque, backup: Opaque) { "
                           "witness[Opaque](payload, backup); " +
                           expression + " }\n")
        result = subprocess.run([compiler, "test", "--no-cache"], cwd=folder,
                                text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if result.returncode != expected_exit or message not in result.stdout:
            sys.exit(f"{folder.name}/{branch}: exit {result.returncode}\n{result.stdout}")
    finally:
        subject.write_text(original)


if __name__ == "__main__":
    compiler, directory = sys.argv[1:]
    for side in ["left", "right"]:
        case = Path(directory) / f"sum-{side}"
        compare(compiler, case, "selected", 0, "1/1 equiv block passed")
        compare(compiler, case, "other", 50, "fail equiv `dispatch`")
        print(f"Iota {side}: selected handler agrees; choosing the other handler fails.")
