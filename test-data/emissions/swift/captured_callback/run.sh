#!/bin/sh
# SUBJECT: A callback retains its original host when relayed through nested calls between instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

out=workdir/out/swift
swiftc -Onone -parse-as-library -module-name Probe -module-cache-path .module-cache \
  -emit-module -emit-module-path Probe.swiftmodule -emit-library -static -o libProbe.a \
  "$out"/pkg.swift "$out"/host.swift "$out"/shapes.swift "$out"/ffi.swift "$out"/kio_runtime.swift
swiftc -Onone -module-cache-path .module-cache -I . -L . -lProbe host/driver.swift -o driver
./driver
