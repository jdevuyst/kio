#!/bin/sh
# SUBJECT: A named sum payload and a freely instantiated generic row remain usable without duplicate public aliases.
# CONTRACT: specs/backends/go.md § Structural and nominal types.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
go run .
if go build -tags=redundant . >"$scratch/diagnostics" 2>&1; then
    echo "redundant sum aliases are publicly accessible" >&2
    exit 1
fi
grep -F 'undefined: api.LabelRankSum' "$scratch/diagnostics" >/dev/null
grep -F 'undefined: api.KioFacade_Sum_K2_B5_LabelB4_Rank_Row' "$scratch/diagnostics" >/dev/null
grep -F 'undefined: api.KioFacade_Product_K2_B5_LabelB4_Rank' "$scratch/diagnostics" >/dev/null
grep -F 'undefined: api.KioIndexUnit' "$scratch/diagnostics" >/dev/null
grep -F 'undefined: api.NewKioSum_Rank' "$scratch/diagnostics" >/dev/null
grep -F 'undefined: api.KioSum_Rank_Case' "$scratch/diagnostics" >/dev/null
grep -F 'undefined: api.LookupResultRecordValue' "$scratch/diagnostics" >/dev/null
