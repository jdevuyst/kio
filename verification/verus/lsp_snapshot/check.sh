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
for variant in missing_inventory_size missing_closed_bytes; do
  if "$VERUS" --edition 2024 --triggers-mode silent "$scratch/model/$variant.rs" >"$scratch/model-$variant.log" 2>&1; then
    printf '%s\n' "$variant unexpectedly verified" >&2; exit 1
  fi
  grep -Eq 'precondition not satisfied|assertion failed|postcondition not satisfied' "$scratch/model-$variant.log"
done
python3 "$subject/prepare_focused.py" "$root" "$scratch/focused"
"$VERUS" --edition 2024 --triggers-mode silent "$scratch/focused/original.rs"
if "$VERUS" --edition 2024 --triggers-mode silent "$scratch/focused/negative.rs" >"$scratch/focused-negative.log" 2>&1; then
  printf '%s\n' 'focused watermark mutation unexpectedly verified' >&2; exit 1
fi
grep -q 'postcondition not satisfied' "$scratch/focused-negative.log"
python3 "$subject/prepare_scheduling_proof.py" "$root" "$scratch/scheduling-proof"
"$VERUS" --edition 2024 --crate-type=lib --triggers-mode silent "$scratch/scheduling-proof/original.rs"
for variant in retire_before_receive failed_analysis_keeps_lease receive_wrong_id \
  discard_deferred_root cancel_parallel_root lose_pending_root duplicate_advances_lease; do
  if "$VERUS" --edition 2024 --crate-type=lib --triggers-mode silent \
    "$scratch/scheduling-proof/$variant.rs" >"$scratch/$variant.log" 2>&1; then
    printf '%s\n' "$variant scheduling mutation unexpectedly verified" >&2; exit 1
  fi
  grep -q 'postcondition not satisfied' "$scratch/$variant.log"
done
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
python3 "$subject/prepare_scheduling.py" "$root" "$scratch/scheduling"
for variant in original ignored_root ignored_focus ignored_generation canceled_work cross_root_replacement; do
  rustc --edition 2024 "$scratch/scheduling/$variant/control.rs" -o "$scratch/scheduling/$variant/run"
  if [ "$variant" = original ]; then
    "$scratch/scheduling/$variant/run"
  elif "$scratch/scheduling/$variant/run" >"$scratch/$variant.log" 2>&1; then
    printf '%s\n' "$variant mutation unexpectedly passed" >&2; exit 1
  else
    grep -Eq 'foreground lease disagrees|substitution disagrees' "$scratch/$variant.log"
  fi
done
printf '%s\n' 'LSP source-authority proof and source-derived controls passed'
