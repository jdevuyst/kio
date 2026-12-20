#!/bin/sh
case "$1" in
  metadata)
    case "$*" in
      *"--manifest-path dist/Cargo.toml") features='"surface","cli"' ;;
      *"--no-default-features --features surface,cli,prime") features='"surface","cli","prime"' ;;
      *"--no-deps"*) return ;;
      *) echo "bad metadata arguments: $*" >&2; exit 17 ;;
    esac
    printf '{"packages":[{"name":"kio-lang","id":"compiler"}],"resolve":{"nodes":[{"id":"compiler","features":[%s]}]}}' "$features"
    exit 0 ;;
  build)
    case "$*" in *--message-format=json-render-diagnostics*) ;; *) exit 21 ;; esac
    for name in kio_lang kio kio-prime; do
        kind=bin
        exe="\"$3/debug/$name\""
        if test "$name" = kio_lang; then kind=lib; exe=null; fi
        printf '{"reason":"compiler-artifact","package_id":"compiler","target":{"name":"%s","kind":["%s"]},"features":["surface","cli","prime"],"executable":%s}\n' "$name" "$kind" "$exe"
    done ;;
esac
