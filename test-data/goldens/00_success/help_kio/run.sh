#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

# --- Locate specs/cli.md (walk up from the case's working directory) ------
# This run.sh executes in place inside the repo checkout, so the repo's
# specs/cli.md sits at some ancestor's `specs/cli.md`.
cli=
walk=$(pwd)
while [ "$walk" != / ]; do
  if [ -f "$walk/specs/cli.md" ]; then
    cli="$walk/specs/cli.md"
    break
  fi
  walk=$(dirname "$walk")
done
[ -n "$cli" ] || fail "cannot locate specs/cli.md from $(pwd) (repo root not found)"

# --- Valid heading slugs of specs/cli.md ----------------------------------
# GitHub renders a `##`/`###` heading to an anchor slug: lowercase the
# text, drop backticks, brackets, angle-brackets, and dots, and turn each
# space into a dash. Every `See <BASE>/specs/cli.md#<anchor>` footer must
# name one of these.
valid_slugs=$(grep -E '^(##|###) ' "$cli" \
  | sed 's/^#* //' \
  | tr '[:upper:]' '[:lower:]' \
  | tr -d '`[]<>.' \
  | tr ' ' '-')
[ -n "$valid_slugs" ] || fail "no headings parsed from $cli"

# check_anchors <help-text> <label>: every `specs/cli.md#<anchor>` the help
# text emits must name a real heading slug of specs/cli.md.
check_anchors() {
  ca_text=$1
  ca_label=$2
  ca_anchors=$(printf '%s\n' "$ca_text" \
    | grep -oE '/specs/cli\.md#[A-Za-z0-9._-]+' \
    | sed 's|.*cli\.md#||')
  for ca_anchor in $ca_anchors; do
    printf '%s\n' "$valid_slugs" | grep -qxF "$ca_anchor" \
      || fail "$ca_label: 'specs/cli.md#$ca_anchor' names no heading in specs/cli.md (dangling anchor)"
  done
}

# check_surface <words>: the §C2 structural checks plus anchor resolution
# for one help surface. <words> is the subcommand path after `kio`, e.g.
# `check` or `doc build`.
check_surface() {
  cs_words=$1
  # shellcheck disable=SC2086 # cs_words is a controlled subcommand path.
  cs_out=$("$KIO_BIN" $cs_words --help) || fail "kio $cs_words --help: non-zero exit"
  [ -n "$cs_out" ] || fail "kio $cs_words --help: empty stdout"

  # A child command needs its own synopsis, including the full command path.
  cs_first=$(printf '%s\n' "$cs_out" | sed -n '1p')
  case "$cs_first" in
    "Usage: kio $cs_words"|"Usage: kio $cs_words "*) ;;
    *) fail "kio $cs_words --help: missing command-specific usage" ;;
  esac

  # §C2.2 — offline command first, matching pinned URL retained.
  printf '%s\n' "$cs_out" | grep -qF "Exit codes (per kio manual cat specs/exit-codes.md ($base/specs/exit-codes.md)" \
    || fail "kio $cs_words --help: missing offline-first Exit-codes block"

  cs_codes=
  case "$cs_words" in
    fmt) cs_codes='1 2' ;;
    check) cs_codes='1 2 20 90' ;;
    build | sig | 'sig '*) cs_codes='1 2 20 40' ;;
    test)
      cs_codes='1 2 16 20 50'
      case "$cs_first" in
        *--include-deps*) ;;
        *) fail 'kio test --help: synopsis omits --include-deps' ;;
      esac ;;
  esac
  cs_exit=$(printf '%s\n' "$cs_out" | sed -n '/^Exit codes/,/^$/p')
  for cs_code in $cs_codes; do
    printf '%s\n' "$cs_exit" | grep -qE "(^|[[:space:]])${cs_code}([[:space:];.)]|$)" \
      || fail "kio $cs_words --help: missing exit category $cs_code"
  done
  if [ "$cs_words" = dep ]; then
    if printf '%s\n' "$cs_exit" | grep -qF 'no named dependency matched'; then
      fail 'kio dep --help: an unknown dependency is not a successful selector'
    fi
  fi

  # §C2.3 — spec footer `See <BASE>/specs/cli.md#<anchor> …`.
  printf '%s\n' "$cs_out" | grep -qF "See kio manual cat specs/cli.md ($base/specs/cli.md#" \
    || fail "kio $cs_words --help: missing offline-first spec footer"

  check_manual_paths "$cs_out" "kio $cs_words --help"

  # Anchor resolution — every cli.md anchor the footer emits is a real slug.
  check_anchors "$cs_out" "kio $cs_words --help"
}

check_manual_paths() {
  cmp_text=$1
  cmp_label=$2
  cmp_paths=$(printf '%s\n' "$cmp_text" | grep -oE 'kio manual cat [A-Za-z0-9_./-]+' | sed 's/^kio manual cat //' | sort -u)
  [ -n "$cmp_paths" ] || fail "$cmp_label: no offline documentation commands"
  for cmp_path in $cmp_paths; do
    "$KIO_BIN" manual cat "$cmp_path" >/dev/null \
      || fail "$cmp_label: offline operand does not resolve: $cmp_path"
  done
}

# container_children <container>: the child subcommand names a container
# dispatches to. Prefer the `Subcommands:` block (`kio doc` / `cache` /
# `dep`); fall back to the multi-line `Usage:` synopsis (`kio sig`, which
# lists one `kio sig <child> …` line per child and no Subcommands block).
container_children() {
  cc_container=$1
  cc_help=$("$KIO_BIN" "$cc_container" --help 2>/dev/null) || return 1
  cc_kids=$(printf '%s\n' "$cc_help" \
    | awk '/^Subcommands:/{f=1;next} /^Options:|^Exit codes|^See /{f=0} f && /^  [a-z]/{print $1}')
  if [ -z "$cc_kids" ]; then
    cc_kids=$(printf '%s\n' "$cc_help" \
      | sed -n "s/^[[:space:]]*\(Usage:[[:space:]]*\)\{0,1\}kio $cc_container \([a-z][a-z-]*\).*/\2/p")
  fi
  printf '%s\n' "$cc_kids"
}

# --- Top-level `kio --help` (§C4) -----------------------------------------
top=$("$KIO_BIN" --help) || fail "kio --help: non-zero exit"
[ -n "$top" ] || fail "kio --help: empty stdout"

# Anchor <BASE> from the top-level `See <BASE>/specs/cli.md` footer.
base=$(printf '%s\n' "$top" | sed -n 's#^See kio manual cat specs/cli\.md (\(https://[^ ]*\)/specs/cli\.md).*#\1#p')
case "$base" in
  https://*) ;;
  *) fail "kio --help: missing 'See <BASE>/specs/cli.md' footer (cannot anchor docs base)" ;;
esac

# §C4: the `--no-cache` global appears under Options.
printf '%s\n' "$top" | grep -q -- '--no-cache' \
  || fail "kio --help: '--no-cache' missing from Options"

# The top-level footer carries no `#anchor` today; validate defensively so a
# future anchored top-level footer is held to the same resolution contract.
check_anchors "$top" "kio --help"
check_manual_paths "$top" "kio --help"
printf '%s\n' "$top" | grep -qF 'manual' || fail "top-level help omits offline manual"

# --- Advertised subcommand list (from the `Subcommands:` block) -----------
subs=$(printf '%s\n' "$top" | awk '/^Subcommands:/{f=1;next} /^Options:/{f=0} f && /^  [a-z]/{print $1}')
[ -n "$subs" ] || fail "kio --help: no subcommands parsed from the Subcommands: block"

# A help-parse regression would silently empty the loop, so require the
# always-present core subcommands (lsp / repl are feature-gated and only
# checked when the binary ships them).
for want in init setup manual explain check build fmt test sig doc cache dep completions; do
  printf '%s\n' "$subs" | grep -qxF "$want" \
    || fail "Subcommands: block missing core subcommand '$want' (help-parse regression?)"
done

# --- Per-subcommand `kio <sub> --help` (§C2 + anchor resolution) ----------
for sub in $subs; do
  check_surface "$sub"
done

# --- Container children `kio <container> <child> --help` (§C2 + anchors) --
# `doc` / `cache` / `dep` / `sig` are containers (asserted present in the
# core list above); a help-parse regression that emptied a container's
# child list would silently skip all its child coverage, so require each
# to yield children.
for container in doc cache dep sig manual; do
  kids=$(container_children "$container") \
    || fail "kio $container --help: non-zero exit"
  [ -n "$kids" ] || fail "kio $container --help: no child subcommands parsed (help-parse regression?)"
  if [ "$container" = manual ]; then
    for operation in ls tree cat skill export; do
      printf '%s\n' "$kids" | grep -qxF "$operation" \
        || fail "manual help omits operation $operation"
    done
  fi
  for kid in $kids; do
    check_surface "$container $kid"
  done
done
