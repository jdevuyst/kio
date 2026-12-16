#!/bin/sh
set -eu


"$KIO_BIN" doc build --format=html
sed -n '/<pre class="sig">/p' out/sig.html
