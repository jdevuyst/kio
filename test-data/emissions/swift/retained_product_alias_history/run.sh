#!/bin/sh
# SUBJECT: A retained product survives a later module in its scope. Only history-only row operations warn.
# CONTRACT: specs/backends/swift.md § Deprecated host items.
set -eu

scratch=$PWD

rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

out="$scratch/workdir/out/swift"
host_build="$scratch/host-build"
mkdir -p "$host_build/.module-cache"
swiftc \
  -Onone \
  -warnings-as-errors \
  -module-name Archive \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/Archive.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libArchive.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc -typecheck -warnings-as-errors -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" "$scratch/host/driver.swift"
swiftc \
  -Onone \
  -D LEGACY \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lArchive \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver" 2>"$host_build/legacy.log" || {
    cat "$host_build/legacy.log" >&2
    exit 1
  }
for operation in 'Former' 'init(name:email:)' 'email' 'init(tuple:)' 'asTuple4()'; do
  if ! grep -F "'$operation' is deprecated" "$host_build/legacy.log" >/dev/null; then
    cat "$host_build/legacy.log" >&2
    echo "missing deprecation for $operation" >&2
    exit 1
  fi
done
"$host_build/driver"
