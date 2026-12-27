#!/bin/sh
# SUBJECT: A module qualifier and source host type named H retain distinct roles.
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
  -module-name H \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/H.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libH.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lH \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
