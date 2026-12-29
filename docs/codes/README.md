# Errors and warnings

Look up the keyword shown in a compiler error, warning or editor diagnostic. The same keyword works offline. For example, run `kio explain literal-type-needed` for help with a literal whose type is unknown.

A shell script receives a number when the command finishes. One number may cover several problems. Run `kio explain 14` for type errors, or browse the [exit codes](exit-codes.md).

## Errors

- [bridge-error](entries/bridge-error.md) — an incomplete or invalid host interface.
- [dependency-error](entries/dependency-error.md) — a dependency cannot be resolved.
- [import-error](entries/import-error.md) — an import cannot be resolved.
- [internal-error](entries/internal-error.md) — unexpected compiler failure.
- [literal-type-needed](entries/literal-type-needed.md) — a literal needs a concrete type.
- [macro-error](entries/macro-error.md) — the compiler could not expand a macro or validate its result.
- [macro-rejected](entries/macro-rejected.md) — a macro declined a call and supplied the explanation.
- [name-resolution-error](entries/name-resolution-error.md) — a name cannot be bound unambiguously.
- [parse-error](entries/parse-error.md) — syntax the parser cannot read.
- [totality-error](entries/totality-error.md) — a termination or recursive-type check failed.
- [type-error](entries/type-error.md) — incompatible types.

## Warnings

Pass `--ignore-warning unused-import` to omit that warning for one invocation. Repeat the flag to omit another kind. With `kio check --deny-warnings`, each remaining warning can still cause the check to exit with status 90.

- [breaking-dependency-update](entries/breaking-dependency-update.md) — updating a dependency adopts a breaking change.
- [cache-write-failed](entries/cache-write-failed.md) — a compiler cache entry could not be saved.
- [nonportable-output-path](entries/nonportable-output-path.md) — an output path may overlap another output or a dependency source on another filesystem.
- [nonportable-target-name](entries/nonportable-target-name.md) — a target name is unsuitable on a supported platform.
- [partial-dependency-selection](entries/partial-dependency-selection.md) — a dependency command selected only part of a group that shares types or host functions.
- [signature-draft-net-zero](entries/signature-draft-net-zero.md) — a draft added and then removed the same entry.
- [skipped-unsupported-target](entries/skipped-unsupported-target.md) — a selected build target was skipped.
- [unimportable-target-name](entries/unimportable-target-name.md) — a native name interferes with loading the generated library.
- [unrecorded-signature-break](entries/unrecorded-signature-break.md) — a public contract changed without a signature record.
- [unused-binding](entries/unused-binding.md) — an unused local binding or parameter.
- [unused-import](entries/unused-import.md) — package code does not use this import.
- [unused-private-declaration](entries/unused-private-declaration.md) — a private declaration is unreachable.
- [unused-scoped-declaration](entries/unused-scoped-declaration.md) — a declaration with restricted visibility is unreachable.
