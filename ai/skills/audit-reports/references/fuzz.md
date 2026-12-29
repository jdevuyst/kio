# Fuzz audit

Drive [`kio-ci report run fuzz`](../../../../ci/src/reports/fuzz.rs) against the parser and lexer entry points (libFuzzer via cargo-fuzz), then triage any inputs that crash. A surviving crash names a parser or lexer bug: well-formed input must produce a `Module` / token vector, ill-formed input must produce a structured `Error` per [`specs/exit-codes.md`](../../../../specs/exit-codes.md), neither should panic, loop, or stack-overflow.

Install the pinned report tools with `kio-ci toolchain install rust --helpers=cargo:cargo-fuzz`. The report uses the stable development Rust toolchain. Cargo-fuzz builds the targets in its default optimized profile with coverage feedback and `--sanitizer none`. The fuzz crate at [`kio-rs/fuzz/`](../../../../kio-rs/fuzz/) is the libFuzzer entry-point package.

## 1. Locate earlier findings

Look under `scratchpad/reports/fuzz/run-*/<target>/` for earlier
inputs. Older checkouts may have retained findings under
`kio-rs/fuzz/artifacts/<target>/`. Preserve both when comparing runs.

## 2. Run the harness

The command below runs each target for 180 seconds by default. Use the
[report feasibility check](../SKILL.md#check-feasibility) to decide
whether that gives each target enough time. Respect any limit the user
set.

```sh
kio-ci report run fuzz
```

A clean report and a completed report with child findings both exit 0. Findings require a matching fresh crash, timeout, or out-of-memory artifact in `scratchpad/reports/fuzz/run-*/<target>/`. A tool or build failure, an unexplained child exit, and a watchdog stop are incomplete reports with a nonzero exit. The input limit is the smaller of three seconds and the fuzzing budget. The watchdog allows the fuzzing budget, one input limit, and two seconds of startup grace. The target build runs before these per-target limits.

The regular report checks the parser and lexer with coverage feedback. AddressSanitizer is a separate memory-error check with a different build configuration.

To run just the parser for ten minutes, use
`kio-ci report run fuzz --target=parse --timeout=600`. This starts a new
run. Record the size of its initial corpus, the number of inputs tried
and how coverage changed over time. Account for compilation separately.

## 3. Identify new findings

Use the artifact paths printed by this invocation. Each run has its own directory, so the same input can have several evidence paths. Compare each reported input with the retained files for the same target in earlier runs and with inputs already classified in this run. Compare file contents (`cmp -s "$prior" "$reported"` or a SHA-256 digest).

The same target, identical bytes and the same outcome (crash, timeout or out of memory) are a repeat. Record the new evidence path alongside the earlier one. Different bytes, a different target, or a changed outcome require triage. If earlier evidence is unavailable, record that the comparison could not be made.

## 4. Classify each new finding

For each new crashing input:

1. **Read the input bytes.** Use `xxd` or an equivalent tool on the reported artifact path. Most libFuzzer findings are short (sub-256-byte) byte sequences that violate some lexer / parser invariant.
2. **Reproduce locally.** Replay the exact bytes through the failing lexer or parser entry point.
   - To check the CLI diagnostic, copy the bytes to `main.kio` in an empty directory outside any package and run `kio check main.kio` there. Use the declared module path if the input parses successfully. A different error in a later phase does not establish what happened in the fuzz target.
   - Note the exit code and stderr category. Map to a `specs/exit-codes.md` bucket if the panic was caught and turned into a structured error; otherwise the panic itself is the bug.
3. **Decide the category:**
   - **Panic / abort / stack-overflow** — parser or lexer bug. Always a finding; propose a regression golden under `test-data/goldens/<NN_category>/` where `<NN_>` matches the exit code the parser *should* have produced for this input.
   - **Hang / OOM** — termination bug, often grammar-level (left-recursion mishandling, ambiguous lookahead). Same treatment.
   - **Wrong exit code** — input was rejected, but the structured error landed in the wrong category (e.g. parse error reported as internal error). File the mismatch.
   - **Already covered** — the input maps to a `*.kio` source equivalent of an existing golden. Note but don't propose a duplicate.

## 5. Propose follow-ups

For each new finding that isn't a duplicate, produce a golden-case proposal:

- **Case name**: short and descriptive of the construct, not the input bytes (e.g., `parse_unclosed_string_at_eof`, not `crash_42`).
- **Bucket**: the exit-code category the corrected parser should produce (e.g. `test-data/goldens/11_parse_error/` for parse failures).
- **Files**:
  - `<case>/workdir/sample.pkg.kio` declaring `pkg sample;` for `run.check-only`.
  - `<case>/workdir/src/main.kio` — the input (or a hand-cleaned equivalent if the raw bytes are non-UTF-8 or non-printable noise that hides the underlying construct).
  - Use an empty `run.check-only` for an ordinary frontend rejection. For other workflows choose the single applicable `run.*` file as described in [the corpus rules](../../../../TESTING.md). Explain the regression in `case.txt`.
  - `<case>/expected.exit` — the target exit code.
  - An empty `<case>/expected.stdout` for a rejected input.
  - Exactly one [stderr policy](../../../../test-data/README.md). Use `expected.stderr.ignore` for an exit-code check, `expected.stderr.grep` for diagnostic details or `expected.stderr` for exact output.
- **Fix landing**: pair the minimal golden with an authorized parser/lexer fix where possible. Preserve a bug-exposing golden if the fix cannot land, following AGENTS.md's failing-case guidance; do not delete or skip it to obtain a green gate. If a cleaned input loses the crash, retain the exact bytes in a test at a layer that can represent them.

## 6. Run the fuzz suite once more if you fixed anything

If an authorized fix directive accompanies this audit and code changes landed, reproduce the exact crash against the unfixed and fixed code, then rerun the affected targets with the budget chosen in [step 2](#2-run-the-harness).

## How to report

Group findings into:

1. **New crashes from this run** — name each, classify by category (panic / hang / wrong exit code / duplicate), and propose the golden-case shape (name, bucket, expected status).
2. **Harness regressions** — if `kio-ci report run fuzz` itself failed (cargo-fuzz install drift, kio-rs/fuzz build error, etc.), name the symptom and likely cause.
3. **Stale artifacts** — identify earlier inputs covered by a confirmed fix and a regression test. Preserve unique evidence and follow [scratchpad cleanup](../../free-disk-space/SKILL.md#private-output).

For each crashing input, cite the artifact path and the proposed golden bucket.

**Default: report only.** With an authorized fix directive, follow [`ai/topics/audit-fix-mode.md`](../../../topics/audit-fix-mode.md) and the shared skill's authority boundaries. Findings outside scope remain in the report; a tracker or follow-up file requires its own existing authorization.
