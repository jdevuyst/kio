#!/bin/sh
# SUBJECT: Canonical inline Boolean operands lower to native Go operators or statements without branch closures, retaining opaque callback invocation.
# CONTRACT: evidence/backend-performance.md § Boolean operand recovery; shared strict Boolean selection.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_CASE_TOOL:?}" inspect go-boolean-control out/go/pkg.go
