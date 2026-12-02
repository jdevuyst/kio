#!/bin/sh
# SUBJECT: Wheels with standard-library source names install under portable imports.
# CONTRACT: specs/backends/python.md § Output layout
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.portable-wheel-imports.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
set -- "$scratch/workdir/out/python"
for package in "$scratch/workdir"/peers/*; do
  set -- "$@" "$package/out/python"
done

python3 -m venv "$scratch/build"
build_python="$scratch/build/bin/python"
[ -x "$build_python" ] || build_python="$scratch/build/Scripts/python.exe"
"$build_python" -m pip install --quiet setuptools==78.1.1
"$build_python" -m pip wheel --quiet --no-index --no-build-isolation --no-deps \
  --wheel-dir "$scratch/wheels" "$@"

python3 -m venv "$scratch/venv"
host_python="$scratch/venv/bin/python"
[ -x "$host_python" ] || host_python="$scratch/venv/Scripts/python.exe"
"$host_python" -m pip install --quiet --no-index --no-deps "$scratch/wheels/"*.whl
cd "$scratch/host"
unset PYTHONPATH PYTHONHOME
"$host_python" consumer.py
pyright --project pyrightconfig.json --pythonpath "$host_python" consumer.py >&2
