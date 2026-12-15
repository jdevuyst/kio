"""Compare the real forward UFCS filter and parameter order with Lean."""
import os
from pathlib import Path
import subprocess
import sys


def between(text, start, end):
    if text.count(start) != 1:
        raise SystemExit(f"expected exactly one {start}")
    i = text.index(start)
    return text[i:text.index(end, i)]


def check(table, work):
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src"
    base = src / "lsp/completion"
    candidates = (base / "eligibility.rs").read_text(encoding="utf-8")
    inference = (base / "eligibility/inference.rs").read_text(encoding="utf-8")
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    folder = work / "native-editor"
    folder.mkdir()
    methods = between(candidates, "pub(super) enum TypeEvidence {", "#[derive(Clone)]")
    packet = between(inference, "    pub(in super::super) fn packet(", "\n}")
    flavor = between(ast, "pub enum UfcsFlavor {", "\nimpl Eq for PathSegment")
    (folder / "main.rs").write_bytes((here / "completion.rs").read_bytes())
    (folder / "evidence.rs").write_text("#[derive(Debug, Clone)]\n" + methods, encoding="utf-8")
    (folder / "packet.rs").write_text("impl TypeEvidence {\n" + packet + "\n}\n", encoding="utf-8")
    (folder / "flavor.rs").write_text("#[derive(Clone, Copy)]\n" + flavor, encoding="utf-8")
    binary = folder / ("editor.exe" if os.name == "nt" else "editor")
    subprocess.run(["rustc", "--edition=2024", "-Adead_code", "main.rs", "-o", binary],
                   cwd=folder, check=True)
    subprocess.run([binary, table], check=True)
    print("Rust and Lean agree on the forward receiver and written argument checks.")


if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]))
