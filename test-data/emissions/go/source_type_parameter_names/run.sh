#!/bin/sh
# SUBJECT: Native concrete generic methods show declaration-head type names without changing scope or representations.
# CONTRACT: specs/backends/go.md § Exported items
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-case.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

mkdir -p "$scratch/gotmp" "$scratch/telemetry"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off
export GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
export GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry"
cd "$scratch/host"
go run .

go doc -all kio/pkg-owned >"$scratch/native-doc"
grep -Fq 'Identity[Item_ any](value Item_) Item_' "$scratch/native-doc"
grep -Fq 'Reserve[KioT0_ any](value KioT0_) KioT0_' "$scratch/native-doc"
grep -Fq 'Spare[KioT32 any](value KioT32) KioT32' "$scratch/native-doc"
grep -Fq 'Reshape[First any, Second any](first First, second Second) Product[Second, First]' "$scratch/native-doc"
grep -Fq 'Inspect[Element KioIndexKind_S](value List[Element]) InspectResult[Element]' "$scratch/native-doc"
grep -Fq 'Later[Element KioIndexKind_S](value List[Element]) LaterResult[Element]' "$scratch/native-doc"
grep -Fq 'Repeat[Item_ any, ItemN2 any](first Item_, second ItemN2) ItemN2' "$scratch/native-doc"
grep -Fq 'Exchange(value Value) Value' "$scratch/native-doc"
