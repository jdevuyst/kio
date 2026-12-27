#!/bin/sh
# SUBJECT: Live and retired structural contexts survive source alias collisions and provider history.
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
out="$scratch/workdir/out/swift/Sources/Collision"
swiftc -module-name Collision -module-cache-path "$scratch/cache" \
  -emit-module -emit-module-path "$scratch/Collision.swiftmodule" \
  -emit-library -static -o "$scratch/libCollision.a" \
  "$out/API.swift" "$out/HostRequirements.swift" "$out/Values.swift" "$out/Implementation.swift" "$out/KioRuntime.swift"
swiftc -module-cache-path "$scratch/cache" -I "$scratch" -L "$scratch" -lCollision \
  host/driver.swift -o "$scratch/driver"
"$scratch/driver"
