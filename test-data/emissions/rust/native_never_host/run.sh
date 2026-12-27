#!/bin/sh
# SUBJECT: Rust preserves host bindings, saved parameters and effects even when a later argument cannot be supplied.
set -eu

scratch=$PWD
cd "$scratch/workdir"
for policy in local send_sync; do
    if [ "$policy" = send_sync ]; then
        sed 's/baseline v1_100/baseline v1_100; thread_safety send_sync/' native_never.pkg.kio >native_never.pkg.new
        mv native_never.pkg.new native_never.pkg.kio
    fi
    "${KIO_BIN:?}" build "${KIO_TARGET:?}"
    cargo rustc --offline --quiet --manifest-path out/rust/Cargo.toml --lib -- -F unreachable-code
    cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
    if cargo check --offline --quiet --manifest-path "$scratch/host/Cargo.toml" --features swapped >"$scratch/swapped.log" 2>&1; then
        echo "reversed generic parameter types compiled" >&2
        exit 1
    fi
    grep -qF 'error[E0308]' "$scratch/swapped.log" || { cat "$scratch/swapped.log" >&2; exit 1; }
done
