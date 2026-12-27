#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/lsp-rename.XXXXXXXX")
cp -R workdir "$scratch/project"
cd "$scratch/project"
"${KIO_CASE_TOOL:?}" lsp rename-reopen src/main.kio src/provider.kio
