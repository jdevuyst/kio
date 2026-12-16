#!/bin/sh
set -eu


"$KIO_BIN" doc build --format=md --format=html

# Emit every rendered page, sorted, with a path banner before each,
# so the run-tests diff harness byte-checks the rendered output.
# `_assets/` is skipped — it's the fixed stylesheet / script bundle.
find out -type f \( -name '*.md' -o -name '*.html' \) \
  | grep -v '/_assets/' \
  | LC_ALL=C sort \
  | while IFS= read -r page; do
      if [ "${first_page:-1}" = 0 ]; then
        printf '\n'
      fi
      first_page=0
      printf '==== %s ====\n' "$page"
      cat "$page"
    done
