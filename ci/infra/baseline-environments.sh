#!/bin/sh
# Baseline identities refer to provisioning environments, never version pins.
set -eu
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$script_dir/python.sh"
implementations=$script_dir/baseline-implementations.tsv
catalog=$(awk -v implementations="$implementations" -f "$script_dir/baseline-catalog.awk" \
  "$implementations" "$script_dir/baseline-environments.tsv") || exit 2
case "${1:-}" in
  catalog) printf '%s\n' "$catalog" ;;
  requirements)
    [ "$#" -eq 3 ] || { printf 'usage: baseline-environments.sh requirements LANGUAGES sample|upper\n' >&2; exit 2; }
    case "$3" in sample|upper) ;; *) printf 'error: unknown baseline environment policy: %s\n' "$3" >&2; exit 2 ;; esac
    awk -v languages="$2" -v mode="$3" '
      BEGIN { n = split(languages, requested, ","); for (i = 1; i <= n; i++) wanted[requested[i]] = 1 }
      /^#/ || NF == 0 { next }
      $1 in wanted {
        found[$1] = 1
        if (mode == "sample" && $5 != "locked-quickjs" && !seen[$1, $3]++) print $1 "\t" $3
        if (!seen[$1, $4]++) print $1 "\t" $4
      }
      END { for (language in wanted) if (!(language in found)) exit 2 }
    ' <<EOF || { printf 'error: unknown target language in baseline requirements: %s\n' "$2" >&2; exit 2; }
$catalog
EOF
    ;;
  select)
    # Decide eligibility for the entire requested pool before any case draws.
    # The aggregate launcher shares the resulting inventory with its workers.
    [ "$#" -eq 5 ] || { printf 'usage: baseline-environments.sh select LANGUAGES MODE auto|list|full PROBE\n' >&2; exit 2; }
    case "$3" in any|upper) policy=$3 ;; sample|lower|both) policy=sample ;; *) exit 2 ;; esac
    case "$4" in auto|list|full) ;; *) exit 2 ;; esac
    sh "$0" probe "$2" "$policy" >"$5" || exit 2
    awk -F '\t' -v mode="$3" -v pool="$4" '
      function report(message) { print message | "cat >&2" }
      !seen[$1]++ { names[++n] = $1 }
      $4 == "missing" {
        if ($3 == "lower" && mode == "sample" && pool != "full") {
          report("sampling kio@" $1 " without " $2)
          next
        }
        if (pool != "auto") {
          what = ($3 == "lower" ? "test version" : "implementation")
          report("error: required " what " unavailable: kio@" $1 " (" $2 ")")
          failed = 1
        } else report("skipping kio@" $1 " (missing " $2 ")")
        unavailable[$1] = 1
      }
      END {
        if (failed) exit 2
        for (i = 1; i <= n; i++) if (!(names[i] in unavailable)) {
          printf "%skio@%s", sep, names[i]; sep = ","
        }
        if (!sep) { report("error: no available host implementations"); exit 2 }
      }
    ' "$5"
    ;;
  probe)
    [ "$#" -eq 3 ] || { printf 'usage: baseline-environments.sh probe LANGUAGES any|sample|upper\n' >&2; exit 2; }
    if [ "$3" = any ]; then
      exec "$CI_PYTHON" "$script_dir/baseline-local.py" "$2" <<EOF
$catalog
EOF
    fi
    # Check the exact owned tools. A PATH shim alone cannot run a case.
    requirements=$(sh "$0" requirements "$2" "$3") || exit 2
    upper=$(sh "$0" requirements "$2" upper) || exit 2
    tab=$(printf '\t')
    while IFS="$tab" read -r language environment; do
      role=lower
      if printf '%s\n' "$upper" | grep -Fxq "$language$tab$environment"; then role=upper; fi
      if log=$(sh "$script_dir/../impl-toolchain.sh" toolchain-verify "$language" --environment "$environment" 2>&1); then
        state=ready
      else
        state=missing
        printf 'unavailable: %s/%s\n%s\n' "$language" "$environment" "$log" >&2
      fi
      printf '%s\t%s\t%s\t%s\n' "$language" "$environment" "$role" "$state"
    done <<EOF
$requirements
EOF
    ;;
  prepare)
    [ "$#" -eq 5 ] || { printf 'usage: baseline-environments.sh prepare BACKEND ID PROBE OUTPUT\n' >&2; exit 2; }
    case "$3" in
      local-*)
        "$CI_PYTHON" "$script_dir/baseline-local.py" activate "$2" "$3" <"$4" >"$5" ;;
      *)
        sh "$script_dir/../impl-toolchain.sh" toolchain-env "$2" --environment "$3" >"$5"
        sh "$script_dir/../impl-toolchain.sh" toolchain-plan "$2" --environment "$3" ;;
    esac
    chmod 0444 "$5"
    ;;
  resolve)
    [ "$#" -eq 4 ] || { printf 'usage: baseline-environments.sh resolve BACKEND BASELINE lower|upper|both\n' >&2; exit 2; }
    # Keep the original installer endpoint spellings valid for existing callers.
    case "$4" in minimum) endpoint=lower ;; current-tested) endpoint=upper ;; *) endpoint=$4 ;; esac
    awk -v backend="$2" -v baseline="$3" -v endpoint="$endpoint" '
      /^#/ || NF == 0 { next }
      $1 == backend && ($2 == baseline || baseline == "latest") {
        found = 1; lower = $3; upper = $4
      }
      END {
        if (!found) exit 2
        if (endpoint == "lower") print lower
        else if (endpoint == "upper") print upper
        else if (endpoint == "both") { print lower; if (upper != lower) print upper }
        else exit 2
      }
    ' <<EOF || { printf 'error: unknown baseline or endpoint: %s/%s/%s\n' "$2" "$3" "$4" >&2; exit 2; }
$catalog
EOF
    ;;
  expand)
    [ "$#" -eq 8 ] || [ "$#" -eq 9 ] || { printf 'usage: baseline-environments.sh expand ROWS POLICIES MODE SEED SCOPE CASES_DIR OUTPUT [PROBE]\n' >&2; exit 2; }
    case "$4" in any|sample|lower|upper|both) ;; *) printf 'error: unknown version policy: %s\n' "$4" >&2; exit 2 ;; esac
    probe=${9:-/dev/null}
    LC_ALL=C awk -F '\t' -v table=- -v policies="$3" \
      -v probe="$probe" -v mode="$4" -v seed="$5" -v scope="$6" -v cases_dir="$7" \
      -f "$script_dir/baseline-plan.awk" - "$probe" "$3" "$2" >"$8" <<EOF
$catalog
EOF
    ;;
  *) printf 'usage: baseline-environments.sh catalog|resolve|requirements|select|probe|prepare|expand ...\n' >&2; exit 2 ;;
esac
