#!/bin/sh
# A removed export remains in history but is not a live Modify target.
# `sig status` rejects the incoherent history rather than resurrecting it.
set -u
cd workdir || exit 1
exec "$KIO_BIN" sig status
