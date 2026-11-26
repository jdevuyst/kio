#!/bin/sh
# SUBJECT: Rust hosts use explicit, compact, roleless-payload, and same-leaf nominal types through declaration-keyed public paths.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
# Independent negative clients check operations, not only absence of facade methods.
for case in hidden_get hidden_mk raw_constructor internal_runtime; do
  cp "$scratch/host/negative/$case.rs" "$scratch/host/src/main.rs"
  if cargo check --offline --quiet --manifest-path "$scratch/host/Cargo.toml" >"$scratch/$case.log" 2>&1; then
    printf '%s unexpectedly compiled\n' "$case" >&2; exit 1
  fi
  case "$case" in
    hidden_get) expected="error\[E0599\].*\`get\`.*WriteOnly" ;;
    hidden_mk) expected="error\[E0599\].*\`mk\`.*ReadOnly" ;;
    raw_constructor) expected='private' ;;
    internal_runtime) expected="error\[E0603\].*\`__kio_runtime\`.*private" ;;
  esac
  grep -Eq "$expected" "$scratch/$case.log" || { cat "$scratch/$case.log" >&2; exit 1; }
done
