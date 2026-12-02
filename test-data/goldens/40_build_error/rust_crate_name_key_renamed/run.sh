#!/bin/sh
# The old Rust target key `crate_name` remains a build error.
# The diagnostic includes the current `naming` syntax for the Rust crate.
set -u
cd workdir || exit
"$KIO_BIN" build
