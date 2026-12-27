#!/bin/sh
set -eu
cd workdir
"${KIO_CASE_TOOL:?}" lsp auto-import-refresh src/main.kio src/provider.kio
