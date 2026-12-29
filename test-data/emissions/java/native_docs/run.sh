#!/bin/sh
# SUBJECT: Native boundary documentation preserves live prose and retained deprecation without changing executable artifacts.
# CONTRACT: specs/backends/java.md, Doc comments.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_CASE_TOOL:?}" docs inject src/testapi/main.kio '/// EXPORT-DOC main.' \
  '" big.Int.\rCR-DOC remains commentary."'
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

javadoc -quiet -Xdoclint:all,-missing -d "$scratch/docs" out/java/src/main/java/native_docs/*.java >"$scratch/javadoc.log" 2>&1 || {
  cat "$scratch/javadoc.log" >&2
  exit 1
}

"${KIO_CASE_TOOL:?}" docs markers html "$scratch/docs" \
  --require EXPORT-DOC FIRST-SAME-DOC SECOND-SAME-DOC HOST-FN-DOC HOST-GENERIC-DOC \
    OPAQUE-DOC GENERIC-DOC EXISTENTIAL-DOC CR-DOC NEWTYPE-DOC \
  --forbid PRIVATE-DOC MODULE-DOC UNBRIDGED-DOC HOST-TYPE-DOC
pages="$scratch/docs/native_docs"
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/NativeDocs.html" \
  class-description NativeDocsHost 'module fields'
"${KIO_CASE_TOOL:?}" docs section javadoc-method "$pages/NativeDocs.html" \
  'create(native_docs.NativeDocsHost)' 'provider once'
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/NativeDocsHost.html" \
  class-description 'Implement this interface' 'create'
"${KIO_CASE_TOOL:?}" docs section javadoc-method "$pages/NativeDocsHost.html" \
  'testapiIo()' 'testapi/io' 'once'
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/NativeDocsHost.TestapiIo.html" \
  class-description 'testapi/io' 'testapiIo'
"${KIO_CASE_TOOL:?}" docs section javadoc-method "$pages/NativeDocs.Testapi.Main.html" \
  'same()' FIRST-SAME-DOC -- SECOND-SAME-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-method "$pages/NativeDocs.Testapi.Main.html" \
  'multiple(TestapiString,TestapiString,TestapiString)' TRIPLE-DOC 'Shapes.Product.asTuple3(result)' 'protected__'
"${KIO_CASE_TOOL:?}" docs section javadoc-method "$pages/NativeDocs.Testapi.Other.html" \
  'same()' SECOND-SAME-DOC -- FIRST-SAME-DOC
"${KIO_CASE_TOOL:?}" docs text "$pages/Shapes.Testapi.Opaque.html" OPAQUE-DOC -- GENERIC-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Box.Storage.html" \
  class-description HOST-GENERIC-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Box.html" \
  class-description HOST-GENERIC-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Token.html" \
  class-description NEWTYPE-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Wrapper.html" \
  class-description GENERIC-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Packed.html" \
  class-description EXISTENTIAL-DOC
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Retired.Gone.Storage.html" \
  class-description 'Storage operations for this exact host declaration.' '@Deprecated' \
  'Retained only for source compatibility after removal at contract v2.'
# The Javadoc includes literal backticks around the retired type name.
# shellcheck disable=SC2016
"${KIO_CASE_TOOL:?}" docs section javadoc-class "$pages/Shapes.Testapi.Retired.Gone.html" \
  class-description 'Identifies the Kio type constructor `testapi/retired.Gone`, which takes an ordinary type.' '@Deprecated' \
  'Retained only for source compatibility after removal at contract v2.'

cp -R . "$scratch/plain"
"${KIO_CASE_TOOL:?}" docs strip "$scratch/plain"
(
  cd "$scratch/plain"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
"${KIO_CASE_TOOL:?}" docs compare java out/java "$scratch/plain/out/java"
printf 'native java docs verified\n'
