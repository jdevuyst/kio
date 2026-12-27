#!/bin/sh
# SUBJECT: Retained live-boundary docs attach as inert Rustdoc without changing generated code or host requirements.
# CONTRACT: specs/backends/rust.md, Native documentation.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_CASE_TOOL:?}" docs inject src/testapi/native.kio '/// NATIVE-DOC examples stay presentation only.' \
  '"\rCR-DOC remains commented.\ufeff BOM-DOC stays inert."'
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

"${KIO_CASE_TOOL:?}" docs markers rust out/rust/src \
  --once EXPORT-DOC FIRST-SAME-DOC SECOND-SAME-DOC HOST-FN-DOC HOST-TYPE-DOC NEWTYPE-DOC \
    OPAQUE-DOC GENERIC-DOC EXISTENTIAL-DOC NATIVE-DOC CR-DOC BOM-DOC \
  --twice-text HOST-GENERIC-DOC \
  --forbid MODULE-DOC PRIVATE-DOC UNBRIDGED-DOC REPLACEMENT-DOC
"${KIO_CASE_TOOL:?}" docs rust-source out/rust/src

(
  cd out/rust
  if ! cargo test --doc --offline --quiet >"$scratch/rustdoc.log" 2>&1; then
    cat "$scratch/rustdoc.log" >&2
    exit 1
  fi
  RUSTDOCFLAGS="${RUSTDOCFLAGS-} -D rustdoc::broken_intra_doc_links" \
    cargo doc --no-deps --offline --quiet
)
grep -q 'running 0 tests' "$scratch/rustdoc.log"
pages=out/rust/target/doc/NativeDocs
"${KIO_CASE_TOOL:?}" docs text "$pages/fn.create.html" \
  'host::testapi::Host' 'host::testapi::io::Host' -- 'host::testapi::native::Host'
"${KIO_CASE_TOOL:?}" docs text "$pages/host/trait.Host.html" 'implemented automatically'
"${KIO_CASE_TOOL:?}" docs text "$pages/shapes/struct.Product.html" 'let (first, rest) = ('
"${KIO_CASE_TOOL:?}" docs html-text "$pages" \
  '<a href="UnknownKioType"><strong>relative</strong> <code>resource</code></a>' \
  'href="https://example.invalid/guide"'
"${KIO_CASE_TOOL:?}" docs section rustdoc-method "$pages/exports/testapi/struct.Main.html" \
  same FIRST-SAME-DOC -- SECOND-SAME-DOC
"${KIO_CASE_TOOL:?}" docs section rustdoc-method "$pages/exports/testapi/struct.Other.html" \
  same SECOND-SAME-DOC -- FIRST-SAME-DOC

# Only authored doc lines are removed from the second compiler input.
cp -R . "$scratch/plain"
"${KIO_CASE_TOOL:?}" docs strip "$scratch/plain"
(
  cd "$scratch/plain"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
"${KIO_CASE_TOOL:?}" docs compare rust out/rust "$scratch/plain/out/rust"
printf 'native rust docs verified\n'
