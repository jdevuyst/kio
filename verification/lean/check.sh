#!/bin/sh
# Check the pinned proofs and compare modeled explicit applications with both front ends.
set -eu
suite=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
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
mkdir -p "$build/KioPrime" "$build/KioSurface"
export LEAN_PATH="$build"
"$lean" -DwarningAsError=true -o "$build/KioPrime/Types.olean" KioPrime/Types.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/TypeSubstitution.olean" KioPrime/TypeSubstitution.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/Source.olean" KioPrime/Source.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/Kinding.olean" KioPrime/Kinding.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/Typing.olean" KioPrime/Typing.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/Render.olean" KioPrime/Render.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/Sums.olean" KioPrime/Sums.lean
"$lean" -DwarningAsError=true --run Correspondence.lean "$build/cases" > "$build/axioms"
cat "$build/axioms"
# Print every dependency of each named theorem. An unreviewed admission or a
# newly introduced axiom changes this output and fails the check.
diff -u axioms.expected "$build/axioms"

"$lean" -DwarningAsError=true --run KioPrime/SumExamples.lean "$build/cases" > "$build/sum-axioms"
diff -u KioPrime/sum-axioms.expected "$build/sum-axioms"

"$lean" -DwarningAsError=true -o "$build/KioPrime/ValueReduction.olean" KioPrime/ValueReduction.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/TypeReduction.olean" KioPrime/TypeReduction.lean
"$lean" -DwarningAsError=true -o "$build/KioPrime/CompatibleReduction.olean" KioPrime/CompatibleReduction.lean
"$lean" -DwarningAsError=true --run KioPrime/HeadReductionExamples.lean "$build/cases" > "$build/head-reduction-axioms"
diff -u KioPrime/head-reduction-axioms.expected "$build/head-reduction-axioms"

# The surface model shares the explicit Kio′ term and typing judgments.
"$lean" -DwarningAsError=true -o "$build/KioSurface/Macros.olean" KioSurface/Macros.lean
"$lean" -DwarningAsError=true -o "$build/KioSurface/Implementation.olean" KioSurface/Implementation.lean
"$lean" -DwarningAsError=true -o "$build/KioSurface/Equations.olean" KioSurface/Equations.lean
"$lean" -DwarningAsError=true --run KioSurface/PairExamples.lean "$build/macro-pairs.tsv" > "$build/pair-axioms"
diff -u KioSurface/pair-axioms.expected "$build/pair-axioms"
"$lean" -DwarningAsError=true --run KioSurface/MacroExamples.lean "$build/macro-examples.tsv" > "$build/macro-axioms"
diff -u KioSurface/axioms.expected "$build/macro-axioms"
"$lean" -DwarningAsError=true -o "$build/KioSurface/Ordinary.olean" KioSurface/Ordinary.lean
"$lean" -DwarningAsError=true -o "$build/KioSurface/ReturnedStage.olean" KioSurface/ReturnedStage.lean
"$lean" -DwarningAsError=true --run KioSurface/OrdinaryExamples.lean "$build/ordinary.tsv" "$build/returned-stage.tsv" > "$build/ordinary-axioms"
diff -u KioSurface/ordinary-axioms.expected "$build/ordinary-axioms"
"$lean" -DwarningAsError=true -o "$build/KioSurface/Annotation.olean" KioSurface/Annotation.lean
"$lean" -DwarningAsError=true --run KioSurface/AnnotationCases.lean "$build/annotations.tsv" > "$build/annotation-axioms"
diff -u KioSurface/annotation-axioms.expected "$build/annotation-axioms"
if [ "$model_only" = false ]; then
    python3 KioSurface/check_macros.py "$full" "$prime" "$build"
    python3 -B KioSurface/check_pairs.py "$full" "$prime" "$build"
    python3 -B KioSurface/check_ordinary.py "$full" "$prime" "$build"
    python3 -B KioSurface/check_annotations.py "$full" "$prime" "$build"
fi
python3 check_mutations.py "$lean" "$build"
if [ "$model_only" = false ]; then
    python3 surface-let/check.py "$lean" "$build" "$full" "$prime"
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
    python3 check_sum_branches.py "$full" "$build/cases"
else
    python3 surface-let/check.py "$lean" "$build"
fi
