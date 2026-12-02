# Verification

The [formal semantics](../specs/formal/README.md) states the language rules.
The suites read the proof sources from the checkout. Lean checks the stated
theorems about its models. The compiler checks bounded surface programs and
emits Kio′, which the standalone compiler checks again. Both front ends check
explicit Kio′ examples against the model’s predictions. The
Verus drivers extract or check the corresponding Rust decisions against the
current compiler sources. Each subject describes which code and assumptions
its proof covers.

| Subject | Checked claim |
| --- | --- |
| [Explicit type application](../evidence/prime-type-application.md) | The Lean model computes the entire residual type for its explicit fragment. The compiler comparison exercises the same accepted and rejected examples in both front ends. |
| [Sum dispatch](../evidence/prime-type-application.md#sum-construction-and-elimination) | Lean characterizes the two required handler types and proves that selecting either injection preserves the result type. Compiler checks distinguish the selected handler from the other well-typed choice. |
| [Nested surface calls and lets](lean/KioSurface/Ordinary.md) | Lean relates executable and declarative elaboration and derives Kio′ typing for scalar lets, single-binder calls, type-only lambdas and marked macro calls with a Unit callback. It also checks when supplied equations rule out a returned universal. |
| [Marked macro elaboration](lean/KioSurface/README.md) | Lean derives the quotation and returned fill context for a resolved straight-line macro body and checks strict type observation, satisfiability of linked goal and product equations, and elaboration to well-typed Kio′ terms for the modeled one- and two-callback calls. |
| [Sum dispatch recovery](verus/either-tail-capture/README.md) | Verus checks the extracted Rust scope and capture decisions, nested handler selection from admitted packets, and the ordered sequence of arguments used to construct the recovered match arms. |
| [Macro template batches](verus/macro-batch/README.md) | Verus checks how the typechecker selects a template computation for each caller and which caller can first receive a failed computation. |
| [Editor snapshot reuse](verus/lsp_snapshot/README.md) | Verus checks agreement between retained and fresh overlays under specified premises. Native controls exercise the corresponding production source checks. |
| [Package-check warning reuse](verus/package-warning-cache/README.md) | Verus checks header admission, selection of cached warning vectors, and exit policy. Compiler controls compare cold and warm diagnostics, including source edits and materialized dependencies. |
| [Written annotation holes](lean/KioSurface/Ordinary.md#admitting-a-written-annotation-before-checking-it) | Lean tracks written occurrences through substitution of resolved aliases. The compiler comparison checks which hole and which provider binder a diagnostic identifies. |
| [Surface product lets](lean/surface-let/README.md) | Lean enumerates a bounded family of checking and synthesis positions. The full compiler tests the rendered sources, and the standalone compiler checks the emitted Kio′ for every accepted case. |

On Linux, ordinary local and hosted `ci/all.sh` runs include
[`verification/check.sh`](check.sh). Run `sh verification/check.sh` to run
just that phase in the repository Rust environment. It builds the all-features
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
