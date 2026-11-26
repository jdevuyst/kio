#!/bin/sh
# SUBJECT: Typed named product aliases share exact canonical representations through generic boundaries.
# CONTRACT: specs/backends/ts.md § Named product aliases.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.ts-named-rows.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
python3 - <<'PYTHON'
from pathlib import Path

declarations = Path("out/ts/named_rows.d.ts").read_text()
def operations(name):
    marker = f"    {name}: {{"
    return declarations.split(marker, 1)[1].split("\n    };", 1)[0]

assert operations("HostContact").count('NamedRowsApply<B["contacts"]["Box"], readonly [Contact]>') == 2
assert operations("BoxedContact").count('HostContact<B>["_1"]') == 2
assert operations("AddressBook").count("readonly entry: Contact; readonly tagged: Contact") == 2
assert operations("CopiesRow").count("readonly copies: PairData<T>") == 2
assert operations("Archive").count("readonly packed: PackedValue<B>") == 2
assert operations("Packet").count('readonly packed: Packet<B>["_1"]') == 2
assert 'readonly token: Permissions<B>["_0"]; readonly readable: string' in operations("Permissions")
assert 'readonly token: string; readonly readable: Permissions<B>["_1"]' in operations("Permissions")
PYTHON
(cd "$scratch/host"; tsc --strict --target es2020 --module nodenext --moduleResolution nodenext --outDir "$scratch/compiled" check.mts)
node "$scratch/compiled/check.mjs"
