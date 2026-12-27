#!/bin/sh
# SUBJECT: Never inputs and results compile without warnings and preserve argument effects through direct calls and callbacks.
# CONTRACT: specs/backends/swift.md
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
out="$PWD/out/swift"
cd "$scratch/host/void_result"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
void="$PWD/out/swift"
cd "$scratch"
mkdir host-build
cd host-build
swiftc -parse-as-library -warnings-as-errors -module-name VoidResult \
  -module-cache-path .module-cache -emit-module -emit-library -static -o libVoidResult.a \
  "$void"/API.swift "$void"/HostRequirements.swift "$void"/Implementation.swift "$void"/KioRuntime.swift "$void"/Values.swift
swiftc -parse-as-library -warnings-as-errors -module-name Terminal \
  -module-cache-path .module-cache -emit-module -emit-library -static -o libTerminal.a \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Implementation.swift "$out"/KioRuntime.swift "$out"/Values.swift
swiftc -warnings-as-errors -module-cache-path .module-cache -I . -L . -lTerminal \
  "$scratch/host/main.swift" -o client
if swiftc -typecheck -D SHIFTED -module-cache-path .module-cache -I . \
    "$scratch/host/main.swift" >shifted.log 2>&1; then
  echo 'shifted provider signature unexpectedly conformed' >&2
  exit 1
fi
if ! grep -q "type 'Client' does not conform to protocol" shifted.log; then
  cat shifted.log >&2
  exit 1
fi
./client
for call in direct callback staged; do
  status=0
  ./client "$call" || status=$?
  test "$status" -eq 37
done
