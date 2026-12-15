#!/bin/sh
# SUBJECT: TypeScript JSDoc attaches live callable and nominal docs while the declaration skin remains strictly valid.
# CONTRACT: specs/backends/ts.md § Boundary documentation
set -eu
if command -v mise >/dev/null 2>&1; then
  tsc_path=$(MISE_ENABLE_TOOLS="${MISE_ENABLE_TOOLS:+$MISE_ENABLE_TOOLS,}npm:typescript" mise which tsc)
else
  tsc_path=$(command -v tsc)
fi
scratch=$PWD
cp -R workdir "$scratch/original"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
tsc --noEmit --strict --target ES2020 out/ts/native_docs.d.ts
node "$scratch/inspect.cjs" out/ts/native_docs.d.ts "$tsc_path"
cp out/ts/native_docs.d.ts "$scratch/documented.d.ts"
node "$scratch/inspect.cjs" --edit-source .
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/inspect.cjs" out/ts/native_docs.d.ts "$tsc_path" --edited
node "$scratch/inspect.cjs" --strip-source .
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/inspect.cjs" out/ts/native_docs.d.ts "$tsc_path" "$scratch/documented.d.ts" --absent
cp -R "$scratch/original/." .
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/inspect.cjs" out/ts/native_docs.d.ts "$tsc_path"
