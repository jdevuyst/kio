#!/bin/sh
set -u
fixture_root=$(mktemp -d "${TMPDIR:?}/fixture_root.XXXXXXXX") || exit
cp -R workdir/. "$fixture_root" || exit
cd "$fixture_root" || exit
failed=0
for fixture in fmt_named_entry_order.pkg.kio src/fmt_named_entry_order/main.kio lib.dep.kio lib.lock.kio app.sig.kio; do
  if ! "$KIO_BIN" fmt "$fixture" >/dev/null; then
    failed=1
    continue
  fi
  cp "$fixture" "$fixture.first" || exit
  if ! "$KIO_BIN" fmt "$fixture" >/dev/null; then
    failed=1
    continue
  fi
  if ! cmp "$fixture.first" "$fixture"; then
    failed=1
  fi
  cat "$fixture" || exit
done
exit "$failed"
