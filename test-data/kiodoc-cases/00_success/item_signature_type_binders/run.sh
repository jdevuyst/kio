#!/bin/sh
set -eu


"$KIO_BIN" doc build --html
sed -n '/<pre class="sig">/p' out/sig.html
