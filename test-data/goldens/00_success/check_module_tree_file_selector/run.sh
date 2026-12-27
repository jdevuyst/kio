#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" check a.kio || exit
# Also discharge the modules' equiv blocks (ea, eb) so they are
# exercised here; stdout discarded to keep the selector snapshot empty.
"$KIO_BIN" test a.kio b.kio >/dev/null
