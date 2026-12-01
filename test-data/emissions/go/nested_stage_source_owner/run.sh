#!/bin/sh
# SUBJECT: One Go stage helper serves an exact nominal product field through its members and callable boundaries.
# CONTRACT: specs/backends/go.md § Item naming, Type-stage helpers
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-case.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir -p "$scratch/gocache" "$scratch/gotmp" "$scratch/telemetry"
cd "$scratch/host"
run_test() {
  GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off \
    GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0 \
    GOCACHE="${GOCACHE:-$scratch/gocache}" GOTMPDIR="$scratch/gotmp" \
    TEST_TELEMETRY_DIR="$scratch/telemetry" go test -count=1
}
if ! run_test >"$scratch/test.log" 2>&1; then
  cat "$scratch/test.log" >&2
  exit 1
fi
cp obsolete.go.fixture obsolete_test.go
if run_test >"$scratch/test.log" 2>&1; then
  echo "redundant contextual stage helpers remain public" >&2
  exit 1
fi
for helper in NewRelayValueF1Stage NewRoundValueF1Stage NewParcelMkResultF1Stage \
  NewParcelGetF1Stage NewMirrorMkResultF1Stage NewMirrorGetF1Stage; do
  if ! grep -F "undefined: k.$helper" "$scratch/test.log" >/dev/null; then
    cat "$scratch/test.log" >&2
    exit 1
  fi
done
printf 'ok\n'
