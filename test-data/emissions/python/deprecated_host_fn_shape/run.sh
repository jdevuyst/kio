#!/bin/sh
# SUBJECT: Python omits the complete sealed host-function history from both artifacts while retaining the exact current surface.
# CONTRACT: specs/backends/python.md § Deprecated host items
# Literal backticks below quote generated declarations in failure diagnostics.
# shellcheck disable=SC2016
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-deprecated-shape.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
rm -rf "$scratch/workdir/out"

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

app_py=out/python/src/app/__init__.py
app_stub=out/python/src/app
if grep -qF 'archived' "$app_py" || grep -qF 'log' "$app_py" ||
   grep -R -qF 'archived' "$app_stub" || grep -R -qF 'log' "$app_stub"; then
  printf 'Python artifacts: removed host history must be absent\n' >&2
  exit 1
fi

for declaration in \
  '"frame":"M1_C3_apiN3_Str"' \
  '"str_to_kio"' \
  '"str_from_kio"' \
  '"name":"open"' \
  '"name":"echo"'
do
  grep -qF "$declaration" "$app_py" || {
    printf 'app.py: missing live exact Python declaration `%s`\n' "$declaration" >&2
    exit 1
  }
done

host_type=$(sed -n 's/^class App(.*\.Generic\[\([[:alnum:]_]*\)\]):$/\1/p' "$app_stub"/*.pyi)
provider_type=$(sed -n 's/^class _AppHost_api(.*\.Protocol\[\([[:alnum:]_]*\)\]):$/\1/p' "$app_stub"/*.pyi)
test -n "$host_type"
test -n "$provider_type"

for declaration in \
  "$host_type = __kio_typing__.TypeVar('$host_type')" \
  'str_to_kio' \
  'str_from_kio' \
  "def open(self) -> $provider_type: ..." \
  "def echo(self, s: $host_type, /) -> $host_type: ..."
do
  grep -R -qF "$declaration" "$app_stub" || {
    printf 'app stub package: missing live exact Python declaration `%s`\n' "$declaration" >&2
    exit 1
  }
done
