#!/bin/sh
# SUBJECT: Rank-N row aliases share typed callbacks across sites and nested host containers.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-rank-n.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
for threading in local shared; do
    if [ "$threading" = shared ]; then
        sed 's/baseline v1_100/baseline v1_100; thread_safety send_sync/' contacts.pkg.kio > threaded.kio.new
        mv threaded.kio.new contacts.pkg.kio
    fi
    "${KIO_BIN:?}" build "${KIO_TARGET:?}"
    rustc --edition=2024 --crate-name=contacts --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
    rustc --edition=2024 "$scratch/host/main.rs" --extern "contacts=$scratch/libcontacts.rlib" -o "$scratch/driver"
    "$scratch/driver"
done
