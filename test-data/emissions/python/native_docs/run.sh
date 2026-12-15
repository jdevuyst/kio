#!/bin/sh
# SUBJECT: Generated Python stub methods and nominal classes expose actual native docstrings, with private prose excluded.
# CONTRACT: specs/backends/python.md § Boundary documentation
set -eu
scratch=$PWD
cp -R workdir "$scratch/original"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
python3 "$scratch/inspect.py" out/python/src
cp -R out/python/src/native_docs "$scratch/documented"
python3 "$scratch/inspect.py" --edit-source .
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
python3 "$scratch/inspect.py" out/python/src --edited
python3 "$scratch/inspect.py" --strip-source .
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
python3 "$scratch/inspect.py" out/python/src "$scratch/documented" --absent
cp -R "$scratch/original/." .
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
python3 "$scratch/inspect.py" out/python/src
