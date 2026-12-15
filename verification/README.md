# Verification

The [proof index](../PROOFS.md) describes the claims checked by Lean and Verus, their assumptions, and the comparisons with production code.

The full Unix gate includes `verify-proofs`. Run `kio-ci test run verify-proofs`
to select it alone or `sh verification/check.sh` to run the [proof suite](check.sh)
directly in the repository Rust environment. The suite uses the all-features
Kio compiler and the standalone Kio′ compiler, checks the proofs and their
deliberately incorrect variants, and compares both compilers with the Lean model.
The hosted macOS and Windows jobs run their native portability checks.

The script uses the [pinned Lean](lean/lean-toolchain) with its bundled Lake and
[Verus](verus/verus-version) releases when they are already on `PATH`.
`VERUS` can select an explicit executable. On x86-64 Linux it downloads
missing releases, verifies their [checksums](proofs-linux.sha256), and keeps
them under `verification/` in the repository toolchain store. Verus uses the
Rust toolchain named by its release. On other platforms, install matching
native proof tools before running the script. `TMPDIR` selects the working
directory for temporary files.

Lake reuses compiled Lean imports from `target/verification/lean-cache/`.
`LAKE_CACHE_DIR` selects another trusted local cache. Each run restores the imports of
its proof drivers into a fresh directory using the pinned toolchain, source
content, compiler options and transitive dependencies. The drivers run again
to produce their axiom lists and examples. The [import cache check](lean/check_import_cache.py)
exercises warm reuse, a transitive edit with its timestamp preserved, a removed
source and an object supplied by the caller’s `LEAN_PATH`.

To run one suite, use `sh verification/lean/check.sh` with `KIO` and
`KIO_PRIME` selecting the two compiler binaries, or
`sh verification/verus/check.sh` with the pinned verifier and its Rust
toolchain available.
