#!/bin/sh
# Source admits one complete mutual recursive group. The sealed signature must
# not split that maximal component across two independently written contexts.
set -u
cd workdir || exit 1
exec "$KIO_BIN" sig status
