"""Prove the scanner used to insert Send and Sync on emitted Rust trait objects."""
from pathlib import Path
import subprocess
import sys
import tempfile


def split(text, marker):
    if text.count(marker) != 1:
        sys.exit(f"review the Rust marker scan at {marker!r}")
    return text.split(marker)


def extract(source, template):
    _, start = split(source, "fn matching_angle(bytes: &[u8], open: usize) -> Option<usize> {\n"
                             "    debug_assert_eq!(bytes[open], b'<');\n")
    before, loop = split(start.split("\n}", 1)[0], "    while i < bytes.len() {\n")
    inner, after = split(loop, "\n    }\n")
    # Combine the two successive arms for the same byte, preserving their
    # guard and bodies. No other pattern can intervene on a false guard.
    previous, rest = split(inner, "            b'>' if ")
    cond, bodies = rest.split(" => {\n", 1)
    arrow, close = split(bodies, "            }\n            b'>' => {\n")
    if any(line.strip() and not line.lstrip().startswith("//") for line in arrow.splitlines()):
        sys.exit("review the guarded arrow arm")
    inner = previous + "            b'>' => if " + cond + " {\n" + arrow + "            } else {\n" + close
    for marker, code in [("    // INITIAL", before.rstrip()), ("        // ADVANCE", inner),
                         ("    // END", after)]:
        template = code.join(split(template, marker))
    return template


def check(executable, source, template):
    with tempfile.TemporaryDirectory() as work:
        def verify(name, code, negative=False):
            path = Path(work) / f"{name}.rs"
            path.write_text(extract(code, template), encoding="utf-8")
            run = subprocess.run([executable, "--edition", "2024", path], text=True,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            if negative:
                if run.returncode != 1 or "error: postcondition not satisfied" not in run.stdout:
                    sys.exit(f"{name}: expected the scan contract to fail\n{run.stdout}")
            elif run.returncode or "3 verified, 0 errors" not in run.stdout:
                sys.exit(f"{name}: could not verify the matching close\n{run.stdout}")

        verify("original", source)
        for name, old, new in [
            ("arrow", "i > 0 && bytes[i - 1] == b'-'", "i > 0 && bytes[i - 1] == b'+'"),
            ("inner", "if depth == 0", "if depth <= 1"),
            ("opening", "return Some(i);", "return Some(open);"),
        ]:
            start, rest = split(source, "fn matching_angle(")
            body, tail = rest.split("\n}", 1)
            verify(name, start + "fn matching_angle(" + new.join(split(body, old)) + "\n}" + tail, True)
    print("Rust callback marker placement verified. Three incorrect closing rules rejected.")


if __name__ == "__main__":
    here = Path(__file__).resolve().parent
    rust = here.parents[2] / "kio-rs/src/backends/rust/thread_safety.rs"
    check(sys.argv[1], rust.read_text(encoding="utf-8"),
          (here / "angle.rs.in").read_text(encoding="utf-8"))
