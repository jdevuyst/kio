#!/bin/sh
# ROUTING: case-binary
# Separate slash words test word-slot alternation rather than a line comment.
set -u
cd workdir || exit
"$KIO_BIN" check
