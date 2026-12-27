# Kio exit codes

This document specifies the Unix **exit status** (the integer returned by `exit(3)` / read by the shell from `$?`) that a Kio implementation should return on completion — `0` on success, and a distinct non-zero code per error category on failure.

## The codes

The [exit-status reference](../docs/codes/exit-codes.md) lists the assigned numbers and command outcomes. Implementations are encouraged to follow these assignments so a test can distinguish categories across implementations. The language does not prescribe diagnostic prose.

The following rules specify which category applies when a condition could plausibly fit more than one.

- Syntax errors include unexpected tokens, unterminated strings, malformed literal syntax, invalid identifier spellings, repeated value names in a single parameter list or binding pattern and malformed recursive groups. The [grammar](grammar.md) defines the admitted forms, including the singleton recursive-data marker.
- Import errors include missing modules, unavailable exports, import cycles and discovery of multiple package files during a package walk. An unbound name, a duplicate declaration, conflicting bindings, and a reference to an ordinary declaration before its scope begins are name-resolution errors.
- Type errors include incompatible types, wrong application arity, invalid host type parameter lists, missing or inadmissible literal carriers, range and category mismatches, and branching intrinsics without a concrete Boolean-role specialization.
- A macro reporting `__type_error__` in its generated term produces a type error. An imported macro reporting `__macro_error__` produces a macro error. Non-exhaustive or unreachable clauses diagnosed by the library’s `match` belong to this latter category. See [Macro failures](#macro-failures).
- Totality errors include strict-positivity violations, alias-only cycles within recursive groups, and structural recursion that fails to decrease.
- Bridge errors concern the current package’s host contract. Examples include a glob matching no module, an omitted host-bearing module, or an exposed signature reaching an unexposed type. A dependency error concerns resolution of a cross-package dependency, including an invalid path to its package file, a local module-root collision, or failure to collect or parse that dependency. See [Dependency files](package.md#dependency-files).
- Build errors include invalid target settings, missing package or build declarations, duplicate targets, unavailable explicitly selected targets, and failures during backend emission.
- A successful generation with missing, changed or extra files under `kio build --check` or `kio doc build --check` returns `41`. A build or validation failure keeps its own status even when another package has stale output.
- A failed equivalence check has the test-failure status. A malformed Kiodoc harness, directive, fence or output binding, or an example that returns a different status than declared, has the documentation-check status. See the [Kiodoc contract](kiodoc.md).

<!-- markdownlint-disable-next-line MD033 -->
<a id="macro-failures"></a>

### Macro failures

The [reference macro libraries](../docs/poc/macros.md) report code `15`
for these failures; their spelling does not make them compiler primitives:

- **Algebraic macros** (`iso`, `into`, `onto`, `align`, `ease`,
  `atom`): no valid coercion under the form's rule subset; an `ease` target
  requiring factor duplication; or failure to pick a single value with `atom`
  (atomic source, multi-arm sum target, or no admissible single arm in the
  source's disjunctive normal form).
- **Spine macros** (`reorder_sum`, `reorder_prod`, `narrow_sum`,
  `narrow_prod`, `widen_sum`, `widen_prod`, `flatten_sum`, `flatten_prod`,
  `one_sum`, `one_prod`, `fit`): a failed precondition (axis or spine-multiset
  mismatch, polymorphic source/target during `fit`'s function-arrow walk,
  missing `flatten_*` target, shallower source than target, or right-axis
  mismatch); or failed rule search (`fit` reaches a shape it cannot bridge,
  including cross-axis adaptation without a narrow/widen path and a rewrite
  requiring distributivity). [Spine-first coercions](../docs/poc/optics.md)
  explains their shape terminology.
- **`derive`**: no candidate rule derives the goal (`derive_no_rule_applies`),
  several derivations exist (`derive_ambiguous`), or a candidate binder's kind
  disagrees with the goal binding (`derive_kind_mismatch`). Invalid rule shapes
  also fail: a precondition is not structurally smaller than the result
  (`derive_rule_not_decreasing`), or mentions a binder absent from the result
  (`derive_rule_fresh_binder`).
- **Any user-defined macro**: returning `__macro_error__` from its generated
  checked term. Returning `__type_error__` reports code `14` instead.

### Tiers

Codes are grouped by concern, not by pipeline position:

- `1x` — compile errors (single-package: parse, import, name-res, type, macro, totality).
- `2x` — bridge errors (issues with the current package's `<name>.pkg.kio`).
- `3x` — dependency / resolution errors (resolving a `<local>.dep.kio` cross-package dependency into the consumer package). Code `30` is the reserved code for this tier; `31`–`39` are reserved for later finer-grained distinctions.
- `4x` — build errors (`40`) and generated output differences (`41`).
- `5x` — test errors (`kio test` runtime failures: an `equiv` block didn't verify, etc.).
- `6x` — fmt-check tier (`kio fmt --check` found differences). Code `60` is defined; `61`–`69` are reserved.
- `7x` — doc-check tier (`kio doc` found a markdown / snippet-validation failure). Code `70` is defined; `71`–`79` are reserved.
- `8x` — sig-status tier (`kio sig status` reports the package's contract-surface compatibility state). Codes `80` / `81` / `82` are defined; `83`–`89` are reserved. The three are assigned by the precedence order in [`versioning.md` § The `kio sig` command](versioning.md#the-kio-sig-command), not by independent predicates.
- `9x` — warning policy. Code `90` is used by `kio check --deny-warnings`.

**Multiple errors.** The exit code identifies the diagnostic that caused the
command to fail. When one invocation contains several independent errors, Kio
requires deterministic selection for the same inputs and environment but does
not specify which diagnostic, source location, category, or exit code is
selected. An
implementation may stop at the first error it encounters or select another
useful diagnostic. Category numbers identify errors; they are not priorities
and do not impose a global phase order.

A test that asserts an exit code therefore isolates the error whose category it
intends to test. Command-specific contracts may define precedence among their
own overlapping states; `kio sig status` does so for `80` / `81` / `82`.

**Reserved ranges.** Codes 0–2 follow POSIX conventions. Kio-specific categories start at 10 and may grow as new language features introduce new categories; unused numbers within and between tiers are reserved for future insertions — don't reuse them for something unrelated. Avoid codes ≥ 126, which collide with shell and signal conventions.

## Runtime exit codes

The [exit-status reference](../docs/codes/exit-codes.md) categorizes a Kio **tool** run — `kio build`, `kio check`,
`kio test`, and the rest of the CLI. A built Kio package runs inside a host;
the host process controls termination and its exit status. That status is
not a compiler category, and Kio imposes no panic-status convention. A host
driver can exit successfully with `0` or choose a nonzero status, including
one requested through a host capability.

The goldens collect these built-and-run cases under the `90_runtime_exit` tier (see [`test-data/README.md`](../test-data/README.md) § Golden test case layout). Each such case asserts the program's own runtime code through its own `expected.exit`, so the `90` prefix is a tier label rather than a single asserted category: a case there may build cleanly and then exit `1`, `90`, or any other program-chosen status.
