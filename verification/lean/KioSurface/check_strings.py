"""Check every scalar in the production string encoders against host token rules."""
from pathlib import Path
import sys

from compare_native import compare, definition


def encoders(src):
    files = [
        ("go/emit.rs", "fn go_string_lit"),
        ("haskell/native.rs", "fn haskell_string_lit"),
        ("java/emit.rs", "fn escape_java"),
        ("java/emit.rs", "fn java_string_literal"),
        ("java/emit.rs", "fn java_chunked_string_builder"),
        ("js/emit.rs", "fn push_js_escaped"),
        ("python/emit.rs", "fn python_string_literal"),
        ("python/emit.rs", "fn python_chunked_string_literal"),
        ("rust/emit.rs", "fn rust_str_borrowed"),
        ("swift/emit.rs", "pub(crate) fn swift_string_lit"),
    ]
    return "".join(definition((src / name).read_text(encoding="utf-8"), start + "(")
                   for name, start in files)


if __name__ == "__main__":
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/backends"
    compare(None, Path(sys.argv[1]), "strings", "encode.rs", encoders(src), flags=("-O",))
