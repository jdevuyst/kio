# Exit codes

The shell variable `$?` contains the status of the last command. Look up a Kio status here or run `kio explain 14` with the number you received. Read the command’s output for the specific problem. A program running a generated package has its own host-defined exit status.

## 0. Success

The command completed successfully. A normal check can succeed with warnings.

## 1. Internal error

Kio encountered an unexpected failure. Save its output, the compiler version and the command that triggered it. See [internal-error](entries/internal-error.md).

## 2. CLI usage error

The command could not interpret its arguments. Check the command’s `--help`. A missing operand or an unknown warning keyword also produces this status.

## 10. Compilation failed

Compilation failed without a more specific compile-error category. The message describes the failure.

## 11. Parse error

The input does not follow Kio’s syntax. For example, a value name cannot appear twice in the same parameter list or binding pattern. Check the highlighted token and its surroundings. See [parse-error](entries/parse-error.md).

## 12. Import error

The compiler could not build the module import graph. The message identifies the missing or inaccessible item, import cycle or package discovery problem. See [import-error](entries/import-error.md).

## 13. Name resolution error

A name is unbound, or separate declarations or imports introduce conflicting bindings. See [name-resolution-error](entries/name-resolution-error.md).

## 14. Type error

An expression, declaration or annotation failed typechecking. The terminal or editor keyword identifies the condition when more specific help is available.

- [type-error](entries/type-error.md) covers incompatible types and type applications.
- [literal-type-needed](entries/literal-type-needed.md) explains how to supply a concrete type for a literal.

## 15. Macro error

Macro expansion failed. The keyword tells you who identified the problem.

- [macro-rejected](entries/macro-rejected.md) means the macro rejected a call. For example, a `match` can be missing an alternative.
- [macro-error](entries/macro-error.md) means the compiler could not expand the macro or validate its result.

## 16. Totality error

A recursive definition or structural recursion failed its totality check. See [totality-error](entries/totality-error.md).

## 20. Bridge error

The package’s host interface is inconsistent. Inspect its module selections and the types reached by its bridged declarations. See [bridge-error](entries/bridge-error.md).

## 30. Dependency error

Kio could not resolve a dependency of the package. Check the dependency source, its local name, and any signature or pin named in the message. See [dependency-error](entries/dependency-error.md).

## 40. Build error

Kio could not build a selected target. Check the package file, target name, backend options and output paths in the report. See [Package files and bridges](../guides/pkg.md).

## 41. Generated files differ

`kio build --check` or `kio doc build --check` found missing, changed or extra files. Review extra files first. A normal code build replaces the selected output directories. Run the same command without `--check` to regenerate the selected outputs.

## 50. Test failure

`kio test` could not verify an equivalence claim. Compare the residual terms printed for the failing claim. See [Testing with equiv](../guides/equiv.md).

## 60. Formatting differences

`kio fmt --check` found files that the formatter would change. Their paths appear on standard output. Run `kio fmt` to apply the formatting.

## 70. Documentation check failed

`kio doc` found an invalid documentation directive or a snippet whose actual outcome differed from its stated expectation. Use the reported file and fence to find the failing example. See [Writing Kiodoc](../guides/kiodoc.md).

## 80. Unrecorded breaking change

`kio sig status` found an unrecorded break. Before the first seal, Kio compares the package with an empty interface. Adding the first host requirement already counts as a break. Restore the compatible source, or review the change and acknowledge it with `kio sig stage --force` if you intend to publish it.

## 81. Unrecorded compatible change

`kio sig status` found a compatible change that the current draft does not record. Run `kio sig stage` to record it.

## 82. Recorded break awaiting sealing

`kio sig status` found a breaking change already recorded in the draft. Review the draft and run `kio sig commit` when you are ready to seal it.

## 90. Warnings denied

`kio check --deny-warnings` otherwise succeeded, but at least one warning remained after applying any `--ignore-warning` options. Find the keyword in the output and look it up under [Warnings](README.md#warnings).
