#!/bin/sh
# SUBJECT: Go semantic indices bind public generic construction, including recursive and opaque higher-kinded applications.
# CONTRACT: specs/backends/go.md, Package API and FFI surface.
set -eu

scratch=$PWD
cp "$scratch/host/go.mod" "$scratch/workdir/"
cd "$scratch/workdir"
"${KIO_BIN:?}" test >/dev/null
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir -p "$scratch/gotmp"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off
export GOTMPDIR="$scratch/gotmp"
mkdir -p probes/control "$scratch/bin"
cp "$scratch/host/main.go" probes/control/
set --
for source in "$scratch/host/"*.go.txt; do
  name=${source##*/}
  name=${name%.go.txt}
  probe=probes/$name
  case "$name" in
    wrong_kind) diagnostic='does not satisfy.*KioIndexKind' ;;
    private_constructor) diagnostic='Mk undefined' ;;
    private_projector) diagnostic='Get undefined' ;;
    hidden_witness) diagnostic='not enough type arguments|too many type arguments' ;;
    explicit_*) diagnostic='cannot convert' ;;
    *) diagnostic='cannot use|does not match inferred type' ;;
  esac
  set -- "$@" "driver/$probe" "$diagnostic"
  mkdir "$probe"
  cp "$scratch/host/main.go" "$probe/"
  cp "$source" "$probe/negative.go"
done

# One admitted Go driver checks each independent client in turn.
if go build -p=1 -json -o "$scratch/bin/" ./probes/... >"$scratch/build.jsonl"; then
  printf '%s\n' 'expected the invalid Go clients to fail compilation' >&2
  exit 1
fi
"${KIO_CASE_TOOL:?}" inspect go-build-failures "$scratch/build.jsonl" negative.go: "$@"
control=$scratch/bin/control
[ -f "$control" ] || control=$control.exe
"$control"
printf '%s\n' 'invalid semantic indices, kinds, conversions and private access rejected'
