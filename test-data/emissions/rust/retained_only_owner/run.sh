#!/bin/sh
# SUBJECT: Retained-only Rust owner modules and traits are deprecated without imposing a live host obligation.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
for feature in retired_module retired_trait; do
  if cargo check --offline --quiet --manifest-path "$scratch/host/Cargo.toml" --features "$feature" >"$scratch/$feature.log" 2>&1; then
    printf 'expected deprecated %s to be rejected\n' "$feature" >&2
    exit 1
  fi
  case $feature in
    retired_module) kind=module ;;
    retired_trait) kind=trait ;;
  esac
  grep -q "use of deprecated $kind" "$scratch/$feature.log" || { cat "$scratch/$feature.log" >&2; exit 1; }
done
