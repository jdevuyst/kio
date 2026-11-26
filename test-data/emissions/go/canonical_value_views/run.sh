#!/bin/sh
# SUBJECT: Native Go box arguments determine ordinary assignability. Typed views preserve role ownership and opaque access.
# CONTRACT: specs/backends/go.md, Abstract values and typed views.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-values.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
mkdir -p "$scratch/host/artifact" "$scratch/host/.gocache" "$scratch/host/.gotmp"
cp "$scratch/workdir/out/go/"*.go "$scratch/host/artifact/"
cd "$scratch/host"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off
export GOCACHE="$scratch/host/.gocache" GOTMPDIR="$scratch/host/.gotmp"
go run .
for negative in wrong_index distinct_native_boxes private_payload wrong_view_prepare wrong_view_recover; do
  cp "$negative.go.txt" negative.go
  if go build -o negative . >negative.log 2>&1; then
    echo "$negative unexpectedly compiled" >&2
    exit 1
  fi
  case "$negative" in
    wrong_index) grep -q 'cannot use.*box' negative.log ;;
    distinct_native_boxes) grep -q 'cannot use box.*in argument to pkg.Api.UnboxCount' negative.log ;;
    private_payload) grep -q 'unexported field body' negative.log ;;
    wrong_view_prepare) grep -q 'cannot use.*in argument to .*Prepare' negative.log ;;
    wrong_view_recover) grep -q 'cannot use prepared.*in argument to .*Unprepare' negative.log ;;
  esac
  rm negative.go
done
