#!/bin/sh
# SUBJECT: Distinct Java facade identities produce distinct classfile paths under case-insensitive filesystem comparison.
# CONTRACT: specs/backends/README.md, Source-derived public names; specs/backends/java.md, Item naming.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-classfile-names.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir "$scratch/java-tmp"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -d "$scratch/classes" out/java/portable_names/*.java

python3 - "$scratch/classes" <<'PY'
from pathlib import Path
import sys

root = Path(sys.argv[1])
classes = sorted(root.rglob("*.class"))
assert classes, "native compiler produced no classfiles"
physical = {}
for path in classes:
    relative = path.relative_to(root).as_posix()
    key = relative.casefold()
    assert key not in physical, (physical.get(key), relative)
    physical[key] = relative
    if path.name.startswith("Shapes$"):
        assert len(path.name.encode("ascii")) <= 255, path.name
    if path.name.startswith("PortableNames$Ns_"):
        assert len(path.name.encode("ascii")) <= 255, path.name
expected = {
    "Shapes$Api$Types_.class",
    "Shapes$Api$Types$Token.class",
    "Shapes$Api$FooBar__.class",
    "Shapes$Api$Foobar___.class",
    "Shapes$Api$FooBar$Token.class",
    "Shapes$Api$Foobar_$Token.class",
    "Shapes$Api$KiomoduleTypes.class",
    "Shapes$Api$KiotypeShapes.class",
    "Shapes$Api$KionominalHost.class",
    "PortableNames$Ns_M_api__M_foo_ubar.class",
    "PortableNames$Ns_M_api__M_foobar.class",
}
actual = {path.name for path in classes}
def digest(identity):
    value = 0xcbf29ce484222325
    for byte in identity.encode("ascii"):
        value = ((value ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
    return f"{value:016x}"

long_module = "_".join(["a"] * 80)
exact_module = long_module.replace("_", "_u")
namespace_handle = "Ns_M_" + exact_module
if len("PortableNames$" + namespace_handle + ".class") > 255:
    namespace_handle = "Ns_H" + digest(namespace_handle)
expected.add("PortableNames$" + namespace_handle + ".class")
expected.add("Shapes$" + "A" * 80 + "$Token.class")
assert expected <= actual, ("missing public classfiles", sorted(expected - actual))
PY
printf 'Java classfile identities remain distinct under case folding\n'
