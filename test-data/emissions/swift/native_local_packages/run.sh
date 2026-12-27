#!/bin/sh
# SUBJECT: Two generated local libraries are consumed together through the native package manager.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  # Only the target directory is compiler input. The manifest belongs to SwiftPM.
  test -f out/swift/Package.swift
  test -f out/swift/Sources/Alpha/API.swift
  swiftc -typecheck -warnings-as-errors -module-name Alpha \
    -module-cache-path "$scratch/module-cache" out/swift/Sources/Alpha/*.swift
)
(
  cd "$scratch/host/beta"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
mkdir Deps
ln -s ../../workdir/out/swift Deps/alpha
ln -s ../beta/out/swift Deps/beta
swift run Host
