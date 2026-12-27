#!/bin/sh
# SUBJECT: Live boundary documentation is attached to native declarations and does not change executable artifacts.
# CONTRACT: specs/backends/haskell.md, Doc comments.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_CASE_TOOL:?}" docs inject src/testapi/main.kio '/// EXPORT-DOC main.' \
  '" big.Int.\rCR-DOC remains commentary."'
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

printf 'packages: out/haskell\nactive-repositories: :none\n' > cabal.project
# Haddock prints Unicode in warnings even for ASCII source. Its redirected
# stdout uses the locale, which can default to ASCII in a container.
haddock_locale=C.UTF-8
if [ "$(LC_ALL=C.UTF-8 locale charmap 2>/dev/null)" != UTF-8 ]; then
  haddock_locale=en_US.UTF-8
fi
LC_ALL="$haddock_locale" cabal v2-haddock --offline lib:native-docs >"$scratch/haddock.log" 2>&1 || {
  cat "$scratch/haddock.log" >&2
  exit 1
}
mkdir -p "$scratch/docs"
find dist-newstyle -type f -name '*.html' -exec cp {} "$scratch/docs/" \;

"${KIO_CASE_TOOL:?}" docs markers html "$scratch/docs" \
  --require EXPORT-DOC FIRST-SAME-DOC SECOND-SAME-DOC HOST-FN-DOC HOST-GENERIC-DOC \
    OPAQUE-DOC GENERIC-DOC EXISTENTIAL-DOC CR-DOC HOST-TYPE-DOC \
  --forbid PRIVATE-DOC MODULE-DOC UNBRIDGED-DOC NEWTYPE-DOC
"${KIO_CASE_TOOL:?}" docs section haddock "$scratch/docs/NativeDocs-Modules-Testapi-Main.html" \
  v:same FIRST-SAME-DOC -- SECOND-SAME-DOC
"${KIO_CASE_TOOL:?}" docs section haddock "$scratch/docs/NativeDocs.html" \
  v:create NativeDocs.Host.Modules.Testapi NativeDocs.Host.Modules.Testapi.Io NativeDocs.Modules.Testapi.Main
"${KIO_CASE_TOOL:?}" docs section haddock "$scratch/docs/NativeDocs-Modules-Testapi-Main.html" \
  v:multiple TRIPLE-DOC NativeDocs.Interface.Views.Exports.Modules.Testapi.Main.Multiple View.Result
"${KIO_CASE_TOOL:?}" docs section haddock "$scratch/docs/NativeDocs-Modules-Testapi-Other.html" \
  v:same SECOND-SAME-DOC -- FIRST-SAME-DOC
"${KIO_CASE_TOOL:?}" docs section haddock "$scratch/docs/NativeDocs-Host-Types-Modules-Testapi.html" \
  t:String HOST-TYPE-DOC
for section in Host-Types-Modules Host-Modules; do
  page="$scratch/docs/NativeDocs-$section-Testapi.html"
  "${KIO_CASE_TOOL:?}" docs section haddock "$page" t:Types \
    'Define an associated type' 'checks for missing equations'
  "${KIO_CASE_TOOL:?}" docs text "$page" RequiredTypes MissingBox MissingString -- KioRuntimeT_H
done
"${KIO_CASE_TOOL:?}" docs section haddock "$scratch/docs/NativeDocs-Host-Modules-Testapi-Io.html" \
  v:print HOST-FN-DOC

cp -R . "$scratch/plain"
"${KIO_CASE_TOOL:?}" docs strip "$scratch/plain"
(
  cd "$scratch/plain"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
"${KIO_CASE_TOOL:?}" docs compare haskell out/haskell "$scratch/plain/out/haskell"
printf 'native haskell docs verified\n'
