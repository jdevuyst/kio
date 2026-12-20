#!/bin/sh
# Check the pinned proofs and compare modeled explicit applications with both front ends.
set -eu
suite=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
resolve() {
    found=$(command -v -- "$1") || { echo "missing executable: $1" >&2; return 1; }
    case "$found" in
      /*) printf '%s\n' "$found" ;;
      *) printf '%s/%s\n' "$(pwd)" "$found" ;;
    esac
}
case "$#" in
  0) model_only=false ;;
  1) [ "$1" = --model-only ] || { echo "usage: $0 [--model-only]" >&2; exit 2; }
     model_only=true ;;
  *) echo "usage: $0 [--model-only]" >&2; exit 2 ;;
esac
if [ "$model_only" = false ]; then
    full=$(resolve "${KIO:-kio}")
    prime=$(resolve "${KIO_PRIME:-kio-prime}")
fi
cd "$suite"
lean=$(resolve lean)
pin=$(sed 's/^leanprover\/lean4:v//' lean-toolchain)
case "$("$lean" --version)" in
  "Lean (version $pin,"*) ;;
  *) echo "expected Lean $pin (see $suite/lean-toolchain)" >&2; exit 1 ;;
esac

build=$(mktemp -d)
trap 'rm -rf "$build"' EXIT
# Restore the imports of these executable proofs into a fresh Lake project.
# Only this run's dependencies are available to Lean and the mutation checks.
lake=$("$lean" --print-prefix)/bin/lake
cp -R KioPrime KioSurface Correspondence.lean lakefile.toml lake-manifest.json lean-toolchain "$build/"
export LEAN_PATH="$build/.lake/build/lib/lean"
# Each source driver prints the transitive axiom lists and writes its examples.
check_axioms() {
  expected=$1
  shift
  module=$(printf '%s' "${1%.lean}" | tr '/' '.')
  LAKE_CACHE_DIR=${LAKE_CACHE_DIR-"$suite/../../target/verification/lean-cache"} \
    "$lake" -d "$build" --no-cache --rehash build "+$module:deps"
  # Retain the driver's own declarations outside the library import path.
  object="$build/drivers/${1%.lean}.olean"
  mkdir -p "$(dirname "$object")"
  "$lean" -DwarningAsError=true -o "$object" --run "$@" > "$build/axioms" || {
    status=$?
    cat "$build/axioms" >&2
    return "$status"
  }
  diff -u "$expected" "$build/axioms"
  printf '%s\n' "$1" "$expected" >> "$build/checked"
}
# A comparison counts only after its driver exits successfully.
run_check() {
  python3 -B "$@" || return "$?"
  printf '%s\n' "$1" >> "$build/checked"
}
check_axioms axioms.expected Correspondence.lean "$build/cases"
cat "$build/axioms"
check_axioms KioPrime/sum-axioms.expected KioPrime/SumExamples.lean "$build/cases"
check_axioms KioPrime/head-reduction-axioms.expected KioPrime/HeadReductionExamples.lean "$build/cases"
check_axioms KioPrime/execution-axioms.expected KioPrime/ExecutionExamples.lean
check_axioms KioPrime/boundary-axioms.expected KioPrime/BoundaryExamples.lean "$build/constructors.tsv" "$build/cases"
check_axioms KioPrime/normalization-axioms.expected KioPrime/NormalizationExamples.lean "$build/cases"
check_axioms KioPrime/modules-axioms.expected KioPrime/ModulesExamples.lean "$build/cases"
check_axioms KioPrime/header-axioms.expected KioPrime/HeaderExamples.lean "$build/header.tsv" "$build/cases"
check_axioms KioPrime/positivity-axioms.expected KioPrime/PositivityExamples.lean "$build/variance.tsv" "$build/cases"
check_axioms KioSurface/pair-axioms.expected KioSurface/PairExamples.lean "$build/macro-pairs.tsv"
check_axioms KioSurface/axioms.expected KioSurface/MacroExamples.lean "$build/macro-examples.tsv"
check_axioms KioSurface/ordinary-axioms.expected KioSurface/OrdinaryExamples.lean \
  "$build/ordinary.tsv" "$build/returned-stage.tsv"
check_axioms KioSurface/visibility-axioms.expected KioSurface/VisibilityExamples.lean "$build/visible.tsv"
check_axioms KioSurface/goal-union-axioms.expected KioSurface/GoalUnionExamples.lean "$build/goal-union.tsv"
check_axioms KioSurface/zonk-axioms.expected KioSurface/ZonkExamples.lean "$build/zonk.tsv"
check_axioms KioSurface/goal-occurs-axioms.expected KioSurface/GoalOccursExamples.lean "$build/goal-occurs.tsv"
check_axioms KioSurface/splice-axioms.expected KioSurface/SpliceExamples.lean "$build/splice.tsv" "$build/splice"
check_axioms KioSurface/selecting-axioms.expected KioSurface/SelectingExamples.lean "$build/selecting.tsv"
check_axioms KioSurface/editor-axioms.expected KioSurface/EditorExamples.lean "$build/editor.tsv"
check_axioms KioSurface/equiv-axioms.expected KioSurface/EquivExamples.lean "$build/equiv.tsv" "$build/faults.tsv"
check_axioms KioSurface/residual-axioms.expected KioSurface/ResidualExamples.lean "$build/residual.tsv"
check_axioms KioSurface/repl-axioms.expected KioSurface/ReplExamples.lean
check_axioms KioSurface/saved-axioms.expected KioSurface/SavedExamples.lean
check_axioms KioSurface/backend-axioms.expected KioSurface/BackendExamples.lean "$build/allocations.tsv" "$build/recorded.tsv"
projections=--model-only
if [ "$model_only" = false ]; then
    projections="$build/projections.tsv"
    run_check KioSurface/check_projections.py "$projections" "$build" "$full"
fi
check_axioms KioSurface/projection-axioms.expected KioSurface/ProjectionExamples.lean "$projections"
branches=--model-only
if [ "$model_only" = false ]; then
    branches="$build/branches.tsv"
    run_check KioSurface/check_branches.py "$branches" "$build" "$full"
fi
check_axioms KioSurface/branch-axioms.expected KioSurface/BranchExamples.lean "$branches"
check_axioms KioSurface/packets-axioms.expected KioSurface/PacketExamples.lean "$build/packets.tsv"
check_axioms KioSurface/carrier-axioms.expected KioSurface/CarrierExamples.lean "$build/carriers.tsv"
check_axioms KioSurface/nominal-axioms.expected KioSurface/NominalExamples.lean "$build/nominal.tsv" "$build/members.tsv" "$build/arguments.tsv"
check_axioms KioSurface/spelling-axioms.expected KioSurface/SpellingExamples.lean "$build/spelling.tsv"
check_axioms KioSurface/bounded-axioms.expected KioSurface/BoundedExamples.lean "$build/bounded.tsv"
check_axioms KioSurface/boolean-axioms.expected KioSurface/BooleanExamples.lean "$build/boolean.tsv"
check_axioms KioSurface/receiver-axioms.expected KioSurface/ReceiverExamples.lean "$build/receivers.tsv"
check_axioms KioSurface/enrichment-axioms.expected KioSurface/EnrichmentExamples.lean "$build/enrichment.tsv"
check_axioms KioSurface/admission-axioms.expected KioSurface/AdmissionExamples.lean "$build/admission.tsv"
check_axioms KioSurface/recovery-axioms.expected KioSurface/RecoveryExamples.lean "$build/recovery.tsv"
check_axioms KioSurface/propagation-axioms.expected KioSurface/PropagationExamples.lean "$build/propagation.tsv"
check_axioms KioSurface/purity-axioms.expected KioSurface/PurityExamples.lean "$build/purity.tsv"
check_axioms KioSurface/optimizer-axioms.expected KioSurface/OptimizerExamples.lean "$build/optimization.tsv"
check_axioms KioSurface/annotation-axioms.expected KioSurface/AnnotationCases.lean "$build/annotations.tsv"
check_axioms KioSurface/termination-axioms.expected KioSurface/TerminationExamples.lean "$build/loop.tsv"
check_axioms KioSurface/fuel-axioms.expected KioSurface/FuelExamples.lean "$build/fuel.tsv" "$build/ropes.tsv"
check_axioms KioSurface/alias-axioms.expected KioSurface/AliasExamples.lean "$build/aliases.tsv" "$build/imported-aliases.tsv"
check_axioms KioSurface/fold-axioms.expected KioSurface/FoldExamples.lean "$build/fold.tsv"
check_axioms KioSurface/operation-axioms.expected KioSurface/OperationExamples.lean "$build/operations.tsv"
check_axioms KioSurface/extraction-axioms.expected KioSurface/ExtractionExamples.lean "$build/extraction.tsv"
if [ "$model_only" = false ]; then
    run_check KioSurface/check_macros.py "$full" "$prime" "$build"
    run_check KioSurface/check_pairs.py "$full" "$prime" "$build"
    run_check KioSurface/check_ordinary.py "$full" "$prime" "$build"
    run_check KioSurface/check_visibility.py "$full" "$prime" "$build"
    run_check KioSurface/check_goal_union.py "$build/goal-union.tsv" "$build"
    run_check KioSurface/check_zonk.py "$build/zonk.tsv" "$build"
    run_check KioSurface/check_goal_occurs.py "$build/goal-occurs.tsv" "$build"
    run_check KioSurface/check_splice.py "$build/splice.tsv" "$build/splice" "$full"
    run_check KioSurface/check_selecting.py "$build/selecting.tsv" "$build"
    run_check KioSurface/check_allocation.py "$build/allocations.tsv" "$build/recorded.tsv" "$build"
    run_check KioSurface/check_packets.py "$build/packets.tsv" "$build" "$full"
    run_check KioSurface/check_carriers.py "$build/carriers.tsv" "$build"
    run_check KioSurface/check_nominal.py "$build/nominal.tsv" "$build" "$full" "$prime"
    run_check KioSurface/check_spelling.py "$build/spelling.tsv" "$build"
    run_check KioSurface/check_body.py
    run_check KioSurface/check_numbers.py "$build"
    run_check KioSurface/check_strings.py "$build"
    run_check KioSurface/check_bounded.py "$build/bounded.tsv" "$build"
    run_check KioSurface/check_boolean.py "$build/boolean.tsv" "$build"
    run_check KioSurface/check_receivers.py "$build/receivers.tsv" "$build"
    run_check KioSurface/check_enrichment.py "$build/enrichment.tsv" "$build"
    run_check KioSurface/check_admission.py "$build/admission.tsv" "$build" "$full"
    run_check KioSurface/check_recovery.py "$build/recovery.tsv" "$build"
    run_check KioSurface/check_propagation.py "$build/propagation.tsv" "$build"
    run_check KioSurface/check_purity.py "$build/purity.tsv" "$build"
    run_check KioSurface/check_optimization.py "$build/optimization.tsv" "$build"
    run_check KioSurface/check_editor.py "$build/editor.tsv" "$build"
    run_check KioSurface/check_equiv.py "$build/equiv.tsv" "$build/faults.tsv" "$build" "$full"
    run_check KioSurface/check_loop.py "$build/loop.tsv" "$build" "$full" "$prime"
    run_check KioSurface/check_residual.py "$build/residual.tsv" "$build" "$full"
    run_check KioSurface/check_header.py "$build/header.tsv" "$build" "$full"
    run_check KioSurface/check_fold.py "$build/fold.tsv" "$build"
    run_check KioSurface/check_operations.py "$build/operations.tsv" "$build"
    run_check KioSurface/check_aliases.py "$build/aliases.tsv" "$build/imported-aliases.tsv" "$build" "$full"
    run_check KioSurface/check_extraction.py "$build/extraction.tsv" "$build"
    run_check KioSurface/check_annotations.py "$full" "$prime" "$build"
fi
run_check check_mutations.py "$lean" "$build"
if [ "$model_only" = false ]; then
    run_check surface-let/check.py "$lean" "$build" "$full" "$prime"
    failures=0
    for sample in "$build"/cases/*; do
        expected=$(cat "$sample/expected.exit")
        before=$failures
        for compiler in "$full" "$prime"; do
            status=0
            (cd "$sample" && "$compiler" check --no-cache) > "$build/compiler.log" 2>&1 || status=$?
            if [ "$status" -ne "$expected" ] ||
                { [ -f "$sample/expected.diagnostic" ] &&
                    ! grep -Fq -f "$sample/expected.diagnostic" "$build/compiler.log"; }; then
                cat "$build/compiler.log" >&2
                echo "${sample##*/}: $compiler exited $status without matching the model's exit $expected and diagnostic" >&2
                failures=$((failures + 1))
            fi
        done
        if [ "$before" -eq "$failures" ]; then
            printf '%s: full and standalone agree with the model (%s)\n' "${sample##*/}" "$expected"
        fi
    done
    [ "$failures" -eq 0 ]
    run_check check_sum_branches.py "$full" "$build/cases"
    run_check KioSurface/check_fuel.py "$build/fuel.tsv" "$build/ropes.tsv" "$build"
    run_check check_import_cache.py
    run_check check_variance.py "$build/variance.tsv" "$build"
else
    run_check surface-let/check.py "$lean" "$build"
fi
python3 -B check_inventory.py "$build" "$@"
