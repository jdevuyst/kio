#!/bin/sh
# SUBJECT: Ordinary Go documentation exposes source receivers, visible operations and exact public indices with chronological names.
# CONTRACT: specs/backends/go.md § Item naming
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-receivers.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

export GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off
cd out/go
go doc -all . > "$scratch/api"
go doc Records.Deliver | grep -q 'Deliver('
go doc Clash.Identity | grep -q 'Identity\['
go doc TicketOperations.Mk | grep -q 'Mk('
go doc ReceiptOperations.Get | grep -q 'Get('
go doc Index_records__Ticket > /dev/null
for private in TicketOperations.Get ReceiptOperations.Mk KioIndexNominal_M1_C7_recordsN6_Ticket; do
    if go doc "$private" > /dev/null 2>&1; then
        echo "unexpected public Go declaration $private" >&2
        exit 1
    fi
done
if grep -q '[Kk]ioIndexNominal_' "$scratch/api"; then
    echo "a public Go signature exposes an encoded nominal index" >&2
    exit 1
fi
cd "$scratch/host"
go run .
