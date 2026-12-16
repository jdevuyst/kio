#!/bin/sh
# SUBJECT: JavaScript re-entry, host receiver, nominal and deferred callback checks.
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build
)

node host/client.mjs
