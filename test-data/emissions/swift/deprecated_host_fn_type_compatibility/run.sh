#!/bin/sh
# SUBJECT: Swift retains a removed host method and its inference-only associated type as deprecated optional history without live dispatch.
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
  -module-name App \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/App.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libApp.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lApp \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver" 2>"$scratch/legacy.log" || {
    cat "$scratch/legacy.log" >&2
    exit 1
  }
if ! grep -q "warning: 'Retired' is deprecated" "$scratch/legacy.log"; then
  cat "$scratch/legacy.log" >&2
  echo 'expected a warning for use of the retired associated type' >&2
  exit 1
fi
"$host_build/driver"
if swiftc -typecheck -module-cache-path "$host_build/.module-cache" -I "$host_build" "$scratch/host/negative.swift" > "$scratch/negative.log" 2>&1; then
  echo 'invalid Swift retained type unexpectedly conformed' >&2
  exit 1
fi
if ! grep -q 'negative.swift:.*error:.*Retired.*ExpressibleByStringLiteral' "$scratch/negative.log"; then
  cat "$scratch/negative.log" >&2
  exit 1
fi
swiftc -typecheck -warnings-as-errors -module-cache-path "$host_build/.module-cache" -I "$host_build" "$scratch/host/live_no_warning.swift"
if swiftc -typecheck -warnings-as-errors -module-cache-path "$host_build/.module-cache" -I "$host_build" "$scratch/host/retired_warning.swift" > "$scratch/retired.log" 2>&1; then
  echo 'retained-only provider unexpectedly had no deprecation warning' >&2
  exit 1
fi
if ! grep -q 'retired_warning.swift:12:.*deprecated' "$scratch/retired.log"; then
  cat "$scratch/retired.log" >&2
  exit 1
fi
