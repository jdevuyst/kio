#!/bin/sh
set -eu
cd workdir
"${KIO_CASE_TOOL:?}" lsp auto-import-refresh main.kio provider.kio
