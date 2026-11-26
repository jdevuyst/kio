#!/bin/sh
# SUBJECT: A module named Package keeps its own qualifier and a distinct handle.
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
  -module-name Package \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/Package.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libPackage.a" \
  "$out"/pkg.swift "$out"/host.swift "$out"/shapes.swift "$out"/ffi.swift "$out"/kio_runtime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lPackage \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
