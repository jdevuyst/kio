#!/bin/sh
# Verify the LSP source-authority model and the extracted production guards.
set -eu
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
subject=$root/verification/verus/lsp_snapshot
: "${TMPDIR:?Set TMPDIR to a suitable temporary root}"
: "${VERUS:?Set VERUS to the pinned Verus executable}"
scratch=$(mktemp -d "$TMPDIR/kio-verus-lsp.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
python3 "$subject/check_sources.py" "$root"
"$VERUS" --edition 2024 --triggers-mode silent "$subject/guard.rs"
python3 "$subject/prepare_model.py" "$scratch/model"
for variant in missing_saved_to_open missing_open_to_saved; do
  if "$VERUS" --edition 2024 --triggers-mode silent "$scratch/model/$variant.rs" >"$scratch/model-$variant.log" 2>&1; then
    printf '%s\n' "$variant model mutation unexpectedly verified" >&2; exit 1
  fi
  grep -q 'postcondition not satisfied' "$scratch/model-$variant.log"
done
python3 "$subject/prepare_focused.py" "$root" "$scratch/focused"
"$VERUS" --edition 2024 --triggers-mode silent "$scratch/focused/original.rs"
if "$VERUS" --edition 2024 --triggers-mode silent "$scratch/focused/negative.rs" >"$scratch/focused-negative.log" 2>&1; then
  printf '%s\n' 'focused watermark mutation unexpectedly verified' >&2; exit 1
fi
grep -q 'postcondition not satisfied' "$scratch/focused-negative.log"
python3 "$subject/prepare_native.py" "$root" "$scratch/native"
for variant in original missing_open_to_saved missing_saved_to_open; do
  rustc --edition 2024 -Awarnings "$scratch/native/$variant/harness.rs" -o "$scratch/native/$variant/control"
  if [ "$variant" = original ]; then
    "$scratch/native/$variant/control"
  elif "$scratch/native/$variant/control" >"$scratch/$variant.log" 2>&1; then
    printf '%s\n' "$variant mutation unexpectedly passed" >&2; exit 1
  else
    grep -q 'retained metadata disagrees with the source-authority cases' "$scratch/$variant.log"
  fi
done
printf '%s\n' 'LSP source-authority proof and source-derived controls passed'
