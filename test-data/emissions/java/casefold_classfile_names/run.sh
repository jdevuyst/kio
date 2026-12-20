#!/bin/sh
# SUBJECT: Distinct Java facade identities produce distinct classfile paths under case-insensitive filesystem comparison.
# CONTRACT: specs/backends/README.md, Source-derived public names; specs/backends/java.md, Item naming.
set -eu

scratch=$PWD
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
    if path.name.startswith("PortableNames$"):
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
    "PortableNames$Api$FooBar.class",
    "PortableNames$Api$Foobar_.class",
}
actual = {path.name for path in classes}
expected.add("PortableNames$" + "A" * 80 + ".class")
expected.add("Shapes$" + "A" * 80 + "$Token.class")
assert expected <= actual, ("missing public classfiles", sorted(expected - actual))
PY
printf 'Java classfile identities remain distinct under case folding\n'
