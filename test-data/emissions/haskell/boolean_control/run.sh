#!/bin/sh
# SUBJECT: Canonical pure Boolean macros/operators use native Haskell operators without branch lambdas, while effectful branches retain native if.
# CONTRACT: evidence/backend-performance.md § Boolean operand recovery; shared strict Boolean selection.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_CASE_TOOL:?}" inspect haskell-boolean-control out/haskell/BooleanControl/Internal/Core.hs
