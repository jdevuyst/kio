#!/bin/sh
# An exact operation FQN selects its declaration from a complete recursive
# context, but that context cannot resurrect a removed member through Modify.
set -u
cd workdir || exit 1
exec "$KIO_BIN" sig status
