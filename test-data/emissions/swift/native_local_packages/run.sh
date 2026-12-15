#!/bin/sh
# SUBJECT: Two generated local libraries are consumed together through the native package manager.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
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
