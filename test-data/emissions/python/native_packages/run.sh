#!/bin/sh
# SUBJECT: Independently installed Python libraries retain shared types and uninstall independently.
# CONTRACT: specs/backends/python.md § Output layout and Typed stub.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-packages.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
for order in normal reverse; do
  mkdir "$scratch/$order"
  cp -R "$scratch/workdir" "$scratch/$order/workdir"
  cp -R "$scratch/host" "$scratch/$order/host"
done
# Swap the effective namespaces for the same two source artifacts: the
# installer then discovers their shared portions in the opposite order.
python3 - "$scratch/reverse" <<'PY'
from pathlib import Path
import sys
root = Path(sys.argv[1])
for file, ns in [(root / 'workdir/stages_first.pkg.kio', 'stages_second'),
                 (root / 'workdir/peer/stages_second.pkg.kio', 'stages_first')]:
    text = file.read_text()
    file.write_text(text.replace('baseline v3_10', f'baseline v3_10;\n    namespace "{ns}"'))
for file in (root / 'host').glob('*.py'):
    text = file.read_text().replace('stages_first', 'STAGES_SWAP')
    file.write_text(text.replace('stages_second', 'stages_first').replace('STAGES_SWAP', 'stages_second'))
PY
python3 -m venv "$scratch/build-env"
build_python="$scratch/build-env/bin/python"
[ -x "$build_python" ] || build_python="$scratch/build-env/Scripts/python.exe"
"$build_python" -m pip install setuptools==78.1.1 > "$scratch/build-dependency.log" 2>&1
for order in normal reverse; do
  work="$scratch/$order/workdir"
  (cd "$work" && "${KIO_BIN:?}" build "${KIO_TARGET:?}")
  for package in "$work/out/python" "$work/peer/out/python"; do
    test -f "$package/pyproject.toml" || { printf 'missing generated Python project metadata\n' >&2; exit 1; }
    test -f "$package/src/kio_static/py.typed"
  done
  mkdir "$scratch/$order/wheels" "$scratch/$order/sdists" "$scratch/$order/sdist-wheels"
  for package in "$work/out/python" "$work/peer/out/python"; do
    (cd "$package" && "$build_python" -c 'import setuptools.build_meta as b; b.build_sdist("'"$scratch/$order"'/sdists")') > "$scratch/sdist.log" 2>&1
    "$build_python" -m pip wheel --no-index --no-build-isolation --no-deps --wheel-dir "$scratch/$order/wheels" "$package" > "$scratch/wheel.log" 2>&1
  done
  "$build_python" -m pip wheel --no-index --no-build-isolation --no-deps --wheel-dir "$scratch/$order/sdist-wheels" "$scratch/$order"/sdists/*.tar.gz > "$scratch/sdist-wheel.log" 2>&1
  python3 -m venv "$scratch/$order/venv"
  host_python="$scratch/$order/venv/bin/python"
  [ -x "$host_python" ] || host_python="$scratch/$order/venv/Scripts/python.exe"
  if [ "$order" = normal ]; then wheels="$scratch/$order/wheels"; keep=second_only.py; ns=stages_second; else wheels="$scratch/$order/sdist-wheels"; keep=first_only.py; ns=stages_second; fi
  "$host_python" -m pip install --no-index "$wheels"/*.whl > "$scratch/install.log" 2>&1
  cat > "$scratch/$order/host/installed.json" <<JSON
{"typeCheckingMode":"strict","venvPath":"$scratch/$order","venv":"venv","pythonVersion":"3.10"}
JSON
  cd "$scratch/$order/host"
  "$host_python" consumer.py > "$scratch/runtime.log" 2>&1
  installed=$("$host_python" -c 'from sysconfig import get_path; print(get_path("purelib"))')
  pyright --project installed.json consumer.py "$installed"/stages_first/*.pyi "$installed"/stages_second/*.pyi > "$scratch/positive.log" 2>&1 || { cat "$scratch/positive.log" >&2; exit 1; }
  mypy --strict --python-version 3.10 --python-executable "$host_python" --no-incremental --cache-dir "$scratch/mypy" consumer.py > "$scratch/mypy.log" 2>&1
  if pyright --project installed.json --outputjson negative.py > "$scratch/negative.json" 2> "$scratch/negative.stderr"; then exit 1; fi
  if mypy --strict --python-version 3.10 --python-executable "$host_python" --no-incremental --cache-dir "$scratch/mypy" negative.py > "$scratch/mypy-negative.log" 2>&1; then exit 1; fi
  python3 - "$scratch/negative.json" "$scratch/mypy-negative.log" <<'PYCHECK'
import json
import re
import sys
from pathlib import Path
errors = [d for d in json.loads(Path(sys.argv[1]).read_text())["generalDiagnostics"] if d["severity"] == "error"]
expected = {6: "reportArgumentType", 12: "reportArgumentType", 16: "reportReturnType", 20: "reportReturnType", 24: "reportReturnType", 28: "reportReturnType", 38: "reportArgumentType"}
assert len(errors) == len(expected)
assert {e["range"]["start"]["line"]: e.get("rule") for e in errors} == expected
assert all(Path(e["file"]).name == "negative.py" for e in errors)
mypy = Path(sys.argv[2]).read_text()
assert len(re.findall(r"^negative.py:\d+: error:", mypy, re.MULTILINE)) == 7
assert "Token" in mypy and "[arg-type]" in mypy and "[return-value]" in mypy
PYCHECK
  if [ "$order" = normal ]; then
    "$host_python" - <<'PYOLD'
from types import SimpleNamespace
from stages_first import create_stages_first
package = create_stages_first(SimpleNamespace(api=SimpleNamespace(mark=lambda: None)))
assert not hasattr(package.api, "package_refresh_marker")
PYOLD
    printf '\npub fn package_refresh_marker() { () }\n' >> "$work/api.kio"
    (cd "$work" && "$KIO_BIN" build "$KIO_TARGET")
    mkdir "$scratch/refresh"
    "$build_python" -m pip wheel --no-index --no-build-isolation --no-deps --wheel-dir "$scratch/refresh" "$work/out/python" > "$scratch/refresh-wheel.log" 2>&1
    "$host_python" -m pip install --no-index --force-reinstall "$scratch"/refresh/*.whl > "$scratch/reinstall.log" 2>&1
    "$host_python" - <<'PYNEW'
from types import SimpleNamespace
from stages_first import create_stages_first
package = create_stages_first(SimpleNamespace(api=SimpleNamespace(mark=lambda: None)))
package.api.package_refresh_marker()
PYNEW
  fi
  "$host_python" -m pip uninstall -y kio-s-stages-first > "$scratch/uninstall.log" 2>&1
  "$host_python" - "$ns" <<'PYHOST'
import importlib
import sys
from types import SimpleNamespace
name = sys.argv[1]
module = importlib.import_module(name)
package = getattr(module, "create_" + name)(SimpleNamespace(api=SimpleNamespace(mark=lambda: None)))
assert package.api.poly().advance()(19) == 19
PYHOST
  pyright --project installed.json "$keep" > "$scratch/after.log" 2>&1
  mypy --strict --python-version 3.10 --python-executable "$host_python" --no-incremental --cache-dir "$scratch/mypy" "$keep" > "$scratch/after-mypy.log" 2>&1
done
# Names commonly used by setuptools must remain ordinary import namespaces.
mkdir "$scratch/collision-wheels"
for ns in build setuptools; do
  cp -R "$scratch/normal/workdir" "$scratch/collision-$ns"
  rm -rf "$scratch/collision-$ns/peer" "$scratch/collision-$ns/out"
  python3 - "$scratch/collision-$ns/stages_first.pkg.kio" "$ns" <<'PYNS'
from pathlib import Path
import sys
p = Path(sys.argv[1])
p.write_text(p.read_text().replace('baseline v3_10', 'baseline v3_10;\n    namespace "' + sys.argv[2] + '"'))
PYNS
  (cd "$scratch/collision-$ns" && "$KIO_BIN" build "$KIO_TARGET")
  "$build_python" -m pip wheel --no-index --no-build-isolation --no-deps --wheel-dir "$scratch/collision-wheels" "$scratch/collision-$ns/out/python" > "$scratch/collision-build.log" 2>&1
done
python3 -m venv "$scratch/collision-venv"
collision_python="$scratch/collision-venv/bin/python"
[ -x "$collision_python" ] || collision_python="$scratch/collision-venv/Scripts/python.exe"
"$collision_python" -m pip install --no-index "$scratch"/collision-wheels/*.whl > "$scratch/collision-install.log" 2>&1
(cd "$scratch" && "$collision_python" - <<'PYIMPORT'
from importlib import import_module
for name in ('build', 'setuptools'):
    module = import_module(name)
    assert callable(getattr(module, 'create_' + name))
PYIMPORT
)
printf 'installed Python packages ok\n'
