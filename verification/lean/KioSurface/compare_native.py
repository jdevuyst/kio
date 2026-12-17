"""Compile extracted Rust operations and run them on Lean witnesses."""
import os
from pathlib import Path
import subprocess
import sys


def definition(source, signature):
    if source.count(signature) != 1:
        sys.exit(f"expected one declaration of {signature}")
    start = source.index(signature)
    return source[start:source.index("\n}", start) + 2] + "\n"


def method(text, signature):
    tag = "    " + signature
    if text.count(tag) != 1:
        sys.exit(f"expected one {signature}")
    start = text.index(tag)
    return text[start:text.index("\n    }", start) + 6] + "\n"


def compare(table, work, name, include, body, *, flags=()):
    folder = work / ("native-" + name)
    folder.mkdir()
    here = Path(__file__).resolve().parent
    (folder / include).write_text(body, encoding="utf-8")
    (folder / "main.rs").write_bytes((here / (name + ".rs")).read_bytes())
    binary = folder / (name + ".exe" if os.name == "nt" else name)
    subprocess.run(["rustc", "--edition=2024", "-Adead_code", *flags, "main.rs", "-o", binary],
                   cwd=folder, check=True)
    if table is None:
        subprocess.run([binary], stdin=subprocess.DEVNULL, check=True)
        return
    with table.open("rb") as data:
        subprocess.run([binary], stdin=data, check=True)
