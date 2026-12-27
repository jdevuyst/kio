#!/bin/sh
# SUBJECT: An exported module and generated provider namespace coexist when their native names collide.
set -eu

scratch=$PWD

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
  -module-name ExportNs_M_foo \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/ExportNs_M_foo.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libExportNs_M_foo.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lExportNs_M_foo \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
