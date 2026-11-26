#!/bin/sh
# SUBJECT: Live and retired structural contexts survive source alias collisions and provider history.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.swift.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
rm -rf "$scratch/workdir/out"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
out="$scratch/workdir/out/swift"
swiftc -module-name Collision -module-cache-path "$scratch/cache" \
  -emit-module -emit-module-path "$scratch/Collision.swiftmodule" \
  -emit-library -static -o "$scratch/libCollision.a" \
  "$out/pkg.swift" "$out/host.swift" "$out/shapes.swift" "$out/ffi.swift" "$out/kio_runtime.swift"
swiftc -module-cache-path "$scratch/cache" -I "$scratch" -L "$scratch" -lCollision \
  host/driver.swift -o "$scratch/driver"
"$scratch/driver"
