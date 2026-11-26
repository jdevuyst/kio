#!/bin/sh
# SUBJECT: Canonical readable callback interfaces and their helpers fit native classfile filenames.
# CONTRACT: specs/backends/java.md, FFI type mapping and Item naming.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.bounded-public-names.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

python3 - <<'PY'
from pathlib import Path
import re

shapes = Path("out/java/bounded_names/Shapes.java").read_text()
host = Path("out/java/bounded_names/BoundedNamesHost.java").read_text()
package = Path("out/java/bounded_names/BoundedNames.java").read_text()
assert re.search(r"public record Product<L, R>\(L left, R right\)", shapes)
assert re.search(r"public sealed interface Sum<L, R>", shapes)

def title(source):
    return "".join(word[0].upper() + word[1:] for word in source.split("_"))

def stage(method):
    match = re.search(rf"\b{method}\(Shapes\.Callbacks\.([\w]+) value\)", host)
    assert match, method
    return match.group(1)

identity = stage("KioItem_short")
assert identity == stage("applyPolymorphicIdentityWithADeliberatelyLongPublicName")
assert shapes.count(f"public interface {identity} {{") == 1, "one interface for both public uses"
threaded = re.search(r"\b(Shapes\.Callbacks\.[\w]+) passStage\(\1 value\)", package)
assert threaded, "the exported parameter and result share an interface"
assert {identity, threaded.group(1).rsplit(".", 1)[1]} == {"Callback", "Callback_"}
for width in (8, 30, 128):
    assert stage(f"dependent{width}") == f"Dependent{width}Value"

long = re.search(r"^host fn (verify_the_complete_native_[a-z_]+)\(", Path("api.kio").read_text(), re.M)
assert long, "the overlong host declaration is present"
source_name = title(long.group(1))
leaf_budget = 255 - len("Shapes$Callbacks$.class")
preferred = source_name + "Value"
assert len(preferred) > leaf_budget
shortened = preferred[:leaf_budget]
assert stage(source_name[0].lower() + source_name[1:]) == shortened

Path("ShapeHost.java").write_text(f"""class ShapeHost {{
  bounded_names.Shapes.Callbacks.Callback first;
  bounded_names.Shapes.Callbacks.Callback_ second;
  bounded_names.Shapes.Callbacks.Dependent8Value eight;
  bounded_names.Shapes.Callbacks.Dependent30Value thirty;
  bounded_names.Shapes.Callbacks.Dependent128Value large;
  bounded_names.Shapes.Callbacks.{shortened} limited;
}}
""")
PY

javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/bounded_names/*.java ShapeHost.java
python3 - "$scratch/classes" <<'PY'
from pathlib import Path
import sys

files = list(Path(sys.argv[1]).rglob("*.class"))
assert files and all(len(file.name.encode("ascii")) <= 255 for file in files)
assert any(
    file.name.startswith("Shapes$Callbacks$") and len(file.name.encode("ascii")) == 255
    for file in files
), "the shortened authored callback reaches the native filename budget"
PY
printf 'bounded public names compile\n'
