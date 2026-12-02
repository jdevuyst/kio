#!/bin/sh
# SUBJECT: Direct generic exports infer native values and require a descriptor for structural values across independent existential openings.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-generic-representation.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
for policy in local send_sync; do
    if [ "$policy" = send_sync ]; then
        sed 's/baseline v1_100/baseline v1_100; thread_safety send_sync/' identity.pkg.kio >identity.pkg.new
        mv identity.pkg.new identity.pkg.kio
    fi
    "${KIO_BIN:?}" build "${KIO_TARGET:?}"
    rustc --edition=2024 --crate-name=identity --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
    rustc --edition=2021 "$scratch/host/main.rs" --extern "identity=$scratch/libidentity.rlib" -o "$scratch/driver"
    "$scratch/driver"
    for position in input output; do
        if rustc --edition=2021 --crate-type=lib --cfg "$position" "$scratch/host/ambiguous.rs" --extern "identity=$scratch/libidentity.rlib" --out-dir "$scratch" 2>"$scratch/negative.stderr"; then
            echo "ambiguous generic product $position compiled" >&2
            exit 1
        fi
        grep -F 'error[E0283]' "$scratch/negative.stderr" >/dev/null || {
            cat "$scratch/negative.stderr" >&2
            exit 1
        }
    done
done
