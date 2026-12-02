#!/bin/sh
# A Java package named shapes coexists with the generated Shapes support class.
set -u
cd workdir || exit
"$KIO_BIN" build
