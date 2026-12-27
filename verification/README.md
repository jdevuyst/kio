# Verification

The [proof index](../PROOFS.md) describes the claims checked by Lean and Verus, their assumptions, and the comparisons with production code.

The full Unix gate includes `verify-proofs`. Run `kio-ci test run verify-proofs`
to select it alone or `sh verification/check.sh` to run the [proof suite](check.sh)
directly in the repository Rust environment. Both frontends use one build of the compiler
library with the distribution features plus `prime`. The suite checks the proofs and their
deliberately incorrect variants, and compares both compilers with the Lean model.
The hosted macOS and Windows jobs run their native portability checks.

On Linux and macOS (x86-64 and ARM64), run `kio-ci toolchain install --core`
to install [Lean](lean/lean-toolchain), its bundled Lake and
[Verus](verus/verus-version) with the development tools. The
[release archives](../.mise/config.toml) and their
[checksums](../.mise/mise.lock) are pinned per platform. The Verus launcher
needs its release Rust toolchain. Core setup verifies that it can run.

The runner selects the verified tools before scheduling the check. For a
standalone run, use the [core environment](../INSTALL.md#install-the-core-development-environment)
or provide matching executables on `PATH`. The core environment sets
`KIO_LEAN` and `VERUS` to absolute executable paths. Only the Lean steps add
Lean's tools to `PATH`. The proof scripts install nothing. `TMPDIR` selects
the working directory for temporary files.

Lake reuses compiled Lean imports from `target/verification/lean-cache/`.
`LAKE_CACHE_DIR` selects another trusted local cache. Each run restores the imports of
its proof drivers into a fresh directory using the pinned toolchain, source
content, compiler options and transitive dependencies. The drivers run again
to produce their axiom lists and examples. The [import cache check](lean/inventory/controls.rs)
exercises warm reuse, a transitive edit with its timestamp preserved, a removed
source and an object supplied by the caller’s `LEAN_PATH`.
The [inventory check](lean/inventory/mod.rs) requires every Lean source to
run as a driver or supply an import in that fresh build. It also checks that
each expected axiom list was compared with the driver’s output.
The [Rust driver](lean/driver.rs) runs the compiler comparisons. A full
run checks their completion against the driver files in
[`frontends/`](lean/frontends/), [`native/`](lean/native/) and
[`hosts/`](lean/hosts/). This catches a missing registration even when
the corresponding proofs still pass. It also accounts for native Rust
harnesses and the tables shared with Lean. Both modes require the
[pattern checks](lean/pattern.rs) and every [mutation group](lean/mutations/).
The [Python probe](lean/KioSurface/python_host.py)
reads Python syntax and exercises the generated Python package.
`--model-only` omits the compiler comparisons.
Matching an updated transcript alone cannot justify a new assumption.
The inventory accepts only Lean's propositional extensionality
(`propext`), quotient soundness (`Quot.sound`) and classical choice
(`Classical.choice`) in those reports. An empty report fails too.
The [assumption check](lean/assumptions.lean.in) asks Lean for the
transitive dependencies of every theorem in the imported modules and
the executable drivers, including private helpers. Each driver is
loaded separately because several define `main`. An extra axiom fails
the check even if no printed result mentions it.

To run one suite, use `sh verification/lean/check.sh` with Lean on `PATH` and
`KIO` and `KIO_PRIME` selecting the two compiler binaries, or
`sh verification/verus/check.sh` with the pinned verifier and its Rust
toolchain available. To select individual Verus subjects, append their
directory names, as in `sh verification/verus/check.sh structural-fuel repl`.
The [Rust driver](verus/driver.rs) checks the directory list against its
registered subjects before running them. Set both `KIO` and `KIO_PRIME`
to include the native package warning comparisons in a standalone Verus run.
