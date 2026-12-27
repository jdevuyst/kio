#!/bin/sh
# SUBJECT: Retained live-boundary docs attach to Swift public symbols without changing generated code or host requirements.
# CONTRACT: specs/backends/swift.md, Native documentation.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_CASE_TOOL:?}" docs inject src/testapi/native.kio '/// NATIVE-DOC examples stay presentation only.' \
  '"\rCR-DOC remains commented.\u0000 NUL-DOC is visible.\ufeff BOM-DOC stays inert."'
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

"${KIO_CASE_TOOL:?}" docs markers swift out/swift \
  --once EXPORT-DOC FIRST-SAME-DOC SECOND-SAME-DOC HOST-FN-DOC HOST-TYPE-DOC HOST-GENERIC-DOC \
    NEWTYPE-DOC OPAQUE-DOC GENERIC-DOC EXISTENTIAL-DOC NATIVE-DOC CR-DOC NUL-DOC BOM-DOC \
  --forbid MODULE-DOC PRIVATE-DOC UNBRIDGED-DOC REPLACEMENT-DOC
"${KIO_CASE_TOOL:?}" docs swift-source out/swift
mkdir -p "$scratch/symbols" "$scratch/module-cache"
swiftc -emit-module -module-name NativeDocs \
  -module-cache-path "$scratch/module-cache" \
  -emit-module-path "$scratch/NativeDocs.swiftmodule" \
  -emit-symbol-graph -emit-symbol-graph-dir "$scratch/symbols" \
  out/swift/API.swift out/swift/HostRequirements.swift out/swift/Values.swift out/swift/Implementation.swift out/swift/KioRuntime.swift
# shellcheck disable=SC2016 # The backticks around testapi are literal Swift documentation.
"${KIO_CASE_TOOL:?}" docs swift-graph "$scratch/symbols/NativeDocs.symbols.json" '{
  "symbols": [
    ["host.testapiIo", "swift.func", "create(host:)", []],
    ["Obtain an instance", "swift.class", "Package", []],
    ["Conform to this protocol", "swift.protocol", "NativeDocsHost", []],
    ["No instance is needed", "swift.associatedtype", "TestapiProvider", ["NativeDocsHost"]],
    ["reads this property once", "swift.property", "testapiIo", ["NativeDocsHost"]],
    ["module under `testapi`", "swift.property", "testapi", ["Package"]],
    ["HOST-TYPE-DOC", "swift.associatedtype", "String", null],
    ["HOST-GENERIC-DOC", "swift.typealias", "Box", null],
    ["HOST-FN-DOC", "swift.method", "print", null],
    ["EXPORT-DOC", "swift.method", "main", null],
    ["TRIPLE-DOC", "swift.method", "multiple", null],
    ["result.asTuple3()", "swift.method", "multiple", null],
    ["FIRST-SAME-DOC", "swift.method", "same", null],
    ["SECOND-SAME-DOC", "swift.method", "same", null],
    ["NEWTYPE-DOC", "swift.struct", "Token", ["Package", "Testapi"]],
    ["OPAQUE-DOC", "swift.struct", "Opaque", ["Package", "Testapi"]],
    ["GENERIC-DOC", "swift.typealias", "Wrapper", ["Package", "Testapi"]],
    ["EXISTENTIAL-DOC", "swift.struct", "Packed", ["Package", "Testapi"]],
    ["NATIVE-DOC", "swift.method", "example", null],
    ["CR-DOC", "swift.method", "example", null],
    ["NUL-DOC", "swift.method", "example", null],
    ["BOM-DOC", "swift.method", "example", null]
  ],
  "members": [["main", "FIRST-SAME-DOC"], ["other", "SECOND-SAME-DOC"]],
  "native_marker": "NATIVE-DOC"
}'

cp -R . "$scratch/plain"
"${KIO_CASE_TOOL:?}" docs strip "$scratch/plain"
(
  cd "$scratch/plain"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
"${KIO_CASE_TOOL:?}" docs compare swift out/swift "$scratch/plain/out/swift"
printf 'native swift docs verified\n'
