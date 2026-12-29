#!/bin/sh
# SUBJECT: Canonical Boolean macros and operators use native control without delayed inline branch functions; opaque callbacks and eager factories retain their stages.
# CONTRACT: evidence/backend-performance.md § Boolean operand recovery; shared strict Boolean selection.
set -eu

if command -v mise >/dev/null 2>&1; then
  tsc_path=$(MISE_ENABLE_TOOLS="${MISE_ENABLE_TOOLS:+$MISE_ENABLE_TOOLS,}npm:typescript" mise which tsc)
else
  tsc_path=${KIO_CASE_TSC:?}
fi
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_CASE_TOOL:?}" compiler node "$scratch/inspect.cjs" out/js/boolean_control.js "$tsc_path"
