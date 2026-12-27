#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/lsp-multiple-packages.XXXXXXXX")
cp -R workdir "$scratch/project"
cd "$scratch/project"
mkdir nested
printf 'pkg nested;\nbridge { main }\n' > nested/nested.pkg.kio
cp main.kio nested/main.kio
"${KIO_CASE_TOOL:?}" lsp independent-diagnostics main.kio nested/main.kio nested/nested.pkg.kio nested/main
