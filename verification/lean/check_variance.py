"""Compare the release compiler's finite variance algebra with Lean's results."""

from pathlib import Path
import os
import subprocess
import sys


def main():
    expected, work = map(Path, sys.argv[1:])
    source = Path(__file__).resolve().parents[2] / "kio-rs/src/pass/typecheck_core/variance.rs"
    rust = source.read_text(encoding="utf-8")
    # The whole impl is compiled in the fixture, including production changes
    # to any match arm. Leave its following compiler-dependent types outside.
    start = "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum Variance {"
    end = "\n/// Per-newtype variance table"
    if rust.count(start) != 1 or rust.count(end) != 1:
        sys.exit("update the boundaries of the production Variance declaration and impl")
    body = rust[rust.index(start):rust.index(end)]
    fixture = work / "native-variance"
    fixture.mkdir()
    (fixture / "variance.rs").write_text(body, encoding="utf-8")
    driver = Path(__file__).with_name("KioPrime") / "variance_table.rs"
    (fixture / "main.rs").write_bytes(driver.read_bytes())
    binary = fixture / ("table.exe" if os.name == "nt" else "table")
    subprocess.run(["rustc", "--edition=2024", "main.rs", "-o", binary], cwd=fixture, check=True)
    observed = subprocess.check_output([binary], cwd=fixture, text=True).splitlines()
    wanted = expected.read_text(encoding="utf-8").splitlines()
    if len(wanted) != 36 or observed != wanted:
        sys.exit(f"variance table differs\nLean: {wanted}\nRust: {observed}")
    print("Rust and Lean agree on all 4 acceptance, 16 join and 16 composition inputs.")


if __name__ == "__main__":
    main()
