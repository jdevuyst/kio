#!/bin/sh
set -eu

# Grouped existing references preserve the selected function, including a
# finalizer's explicit absence. Distinct closed polymorphic values make each
# equivalence sensitive to choosing the wrong operand or function. Inputs
# retain grouping deliberately; this compiler-only case emits no host code.
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")
cp package.input "$work/semantic.pkg.kio"
mkdir "$work/src"
cp main.input "$work/src/main.kio"
(cd "$work" && "$KIO_BIN" --no-cache test) >"$work/result"
grep -Fq 'result: 5/5 equiv blocks passed' "$work/result"
printf '%s\n' 'grouped references preserve meaning'
