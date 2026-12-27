#!/bin/sh
# SUBJECT: Live boundary documentation is attached to native declarations and does not change executable artifacts.
# CONTRACT: specs/backends/go.md, Doc comments.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_CASE_TOOL:?}" docs inject src/testapi/main.kio '/// EXPORT-DOC main.' \
  '" big.Int.\rCR-DOC remains commentary.\u0000 NUL-DOC \ufeff BOM-DOC"'
# Backticks in these Markdown spans are literal test data.
# shellcheck disable=SC2016
"${KIO_CASE_TOOL:?}" docs replace src/testapi/main.kio '`literal`' '"`literal\u0000\ufeff`"'
# shellcheck disable=SC2016
"${KIO_CASE_TOOL:?}" docs inject src/testapi/main.kio '[`literal_code`]' '"\u0000\ufeff"'
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

(
  cd out/go
  GO111MODULE=on GOWORK=off go doc -all . >"$scratch/native-docs.txt"
)
"${KIO_CASE_TOOL:?}" docs markers file "$scratch/native-docs.txt" \
  --require EXPORT-DOC FIRST-SAME-DOC SECOND-SAME-DOC HOST-FN-DOC HOST-GENERIC-DOC \
    OPAQUE-DOC CR-DOC NUL-DOC BOM-DOC \
  --forbid PRIVATE-DOC MODULE-DOC UNBRIDGED-DOC HOST-TYPE-DOC NEWTYPE-DOC \
  --forbid-marker GENERIC-DOC EXISTENTIAL-DOC
"${KIO_CASE_TOOL:?}" docs go-members out/go Package Testapi Same \
  Main FIRST-SAME-DOC SECOND-SAME-DOC Other SECOND-SAME-DOC FIRST-SAME-DOC
"${KIO_CASE_TOOL:?}" docs go-symbol out/go Host.Print HOST-FN-DOC
"${KIO_CASE_TOOL:?}" docs go-symbol out/go New 'New connects' 'Host'
"${KIO_CASE_TOOL:?}" docs go-symbol out/go Host 'Pass your implementation' 'New'
"${KIO_CASE_TOOL:?}" docs go-symbol out/go Package 'Package exposes' 'Testapi'

cp -R . "$scratch/plain"
"${KIO_CASE_TOOL:?}" docs strip "$scratch/plain"
(
  cd "$scratch/plain"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
"${KIO_CASE_TOOL:?}" docs compare go out/go "$scratch/plain/out/go"
"${KIO_CASE_TOOL:?}" docs text out/go/pkg.go -- '"math/big"'
printf 'native go docs verified\n'
