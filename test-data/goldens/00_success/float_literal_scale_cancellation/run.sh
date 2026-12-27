#!/bin/sh
set -eu
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")
cp workdir/float_literal_scale_cancellation.pkg.kio "$work/"
cd "$work"
mkdir src
awk 'BEGIN {
  print "mod main; host type Float role(f32); host type Double role(f64);"
  printf "equiv whole_scale() { 1"
  for (i = 0; i < 660000; i++) printf "1"
  print ".0e-660000[Float]; 1.1111111640930176[Float] }"
  printf "equiv fraction_scale() { -0."
  for (i = 0; i < 660000; i++) printf "0"
  print "1e660001[Double]; -1.0[Double] }"
}' > src/main.kio
"$KIO_BIN" test
