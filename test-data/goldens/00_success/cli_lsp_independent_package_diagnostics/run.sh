#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/lsp-multiple-packages.XXXXXXXX")
cp -R workdir "$scratch/project"
cd "$scratch/project"
mkdir -p src/nested/src
printf 'pkg nested;\nbridge { main }\n' > src/nested/nested.pkg.kio
cp src/main.kio src/nested/src/main.kio
"${KIO_CASE_TOOL:?}" lsp independent-diagnostics \
  src/main.kio src/nested/src/main.kio src/nested/nested.pkg.kio nested/src/main
