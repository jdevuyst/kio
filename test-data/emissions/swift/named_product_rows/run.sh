#!/bin/sh
# SUBJECT: Swift named Product rows preserve canonical carrier identity and independently expose directional members and escaping closures.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.swift.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM

cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

out="$scratch/workdir/out/swift"
host_build="$scratch/host-build"
mkdir -p "$host_build/.module-cache"
swiftc \
  -Onone \
  -module-name ContactProbe \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/ContactProbe.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libContactProbe.a" \
  "$out"/pkg.swift "$out"/host.swift "$out"/shapes.swift "$out"/ffi.swift "$out"/kio_runtime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lContactProbe \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
if swiftc -typecheck -module-cache-path "$host_build/.module-cache" -I "$host_build" "$scratch/host/negative.swift" > "$scratch/negative.log" 2>&1; then
  echo 'invalid named row operations unexpectedly typechecked' >&2
  exit 1
fi
for line in 4 9 13 17; do
  if ! grep -Eq "negative\.swift:$line:[0-9]+: error:" "$scratch/negative.log"; then
    echo "expected Swift to reject negative.swift line $line" >&2
    cat "$scratch/negative.log" >&2
    exit 1
  fi
done
