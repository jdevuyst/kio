#!/bin/sh
# SUBJECT: A module named KioType_0 cannot capture a callable generic binder.
set -eu

scratch=$PWD

rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

out="$scratch/workdir/out/swift/Sources/KioType_0"
host_build="$scratch/host-build"
mkdir -p "$host_build/.module-cache"
swiftc \
  -Onone \
  -module-name KioType_0 \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/KioType_0.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libKioType_0.a" \
  "$out"/*.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lKioType_0 \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
