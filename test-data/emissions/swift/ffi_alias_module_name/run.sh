#!/bin/sh
# SUBJECT: A contextual structural alias remains accessible under the configured Swift module name.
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
  -module-name Exp_api__run_arg0 \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/Exp_api__run_arg0.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libExp_api__run_arg0.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lExp_api__run_arg0 \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
