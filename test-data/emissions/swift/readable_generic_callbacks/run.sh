#!/bin/sh
# SUBJECT: Swift hosts implement source-named and inline generic callbacks and transport their exact values.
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
  -module-name CallbackProbe \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/CallbackProbe.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libCallbackProbe.a" \
  "$out"/pkg.swift "$out"/host.swift "$out"/shapes.swift "$out"/ffi.swift "$out"/kio_runtime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lCallbackProbe \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
if swiftc -typecheck -module-cache-path "$host_build/.module-cache" -I "$host_build" "$scratch/host/negative.swift" > "$scratch/negative.log" 2>&1; then
  echo 'invalid specialization unexpectedly conformed' >&2
  exit 1
fi
grep -q 'negative.swift:6:.*error:' "$scratch/negative.log"
