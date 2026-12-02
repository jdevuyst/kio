# Fuzz audit

Drive [`reports/fuzz.sh`](../../../../reports/fuzz.sh) against the parser and lexer entry points (libFuzzer via cargo-fuzz), then triage any inputs that crash. A surviving crash names a parser or lexer bug: well-formed input must produce a `Module` / token vector, ill-formed input must produce a structured `Error` per [`specs/exit-codes.md`](../../../../specs/exit-codes.md), neither should panic, loop, or stack-overflow.

Install the pinned report tools with `sh ci/impl-toolchain.sh install-report-tools`. The report uses the stable development Rust and Python toolchains. Cargo-fuzz builds the targets in its default optimized profile with coverage feedback and `--sanitizer none`. The fuzz crate at [`kio-rs/fuzz/`](../../../../kio-rs/fuzz/) is the libFuzzer entry-point package.

## 1. Snapshot prior findings

Keep the paths of previously retained inputs so you can compare an observation from this run with its earlier evidence.

```sh
snap=$(mktemp -d)
if [ -d kio-rs/fuzz/artifacts ]; then
  find kio-rs/fuzz/artifacts -type f > "$snap/prior-paths"
else
  : > "$snap/prior-paths"
fi
```

## 2. Run the harness

Invoke the script with its default fuzzing budget (180s per target) unless the user asked for a different budget:

```sh
sh reports/fuzz.sh
```

A clean report and a completed report with child findings both exit 0. Findings require a matching fresh crash, timeout, or out-of-memory artifact in `kio-rs/fuzz/artifacts/<target>/run-*/`. A tool or build failure, an unexplained child exit, and a watchdog stop are incomplete reports with a nonzero exit. The input limit is the smaller of three seconds and the fuzzing budget. The watchdog allows the fuzzing budget, one input limit, and two seconds of startup grace. The target build runs before these per-target limits.

The regular report checks the parser and lexer with coverage feedback. AddressSanitizer is a separate memory-error check with a different build configuration.

To target a single fuzz target or extend the budget for local triage, use the script's flags: `sh reports/fuzz.sh --target=parse --timeout=600`.

## 3. Identify new findings

Use the artifact paths printed by this invocation. Each run has its own directory, so the same input can have several evidence paths. Compare each reported input with the retained files for the same target in `$snap/prior-paths` and with inputs already classified in this run. Compare file contents (`cmp -s "$prior" "$reported"` or a SHA-256 digest).

The same target, identical bytes and the same outcome (crash, timeout or out of memory) are a repeat. Record the new evidence path alongside the earlier one. Different bytes, a different target, or a changed outcome require triage. If earlier evidence is unavailable, record that the comparison could not be made.

## 4. Classify each new finding

For each new crashing input:

1. **Read the input bytes.** Use `xxd` or an equivalent tool on the reported artifact path. Most libFuzzer findings are short (sub-256-byte) byte sequences that violate some lexer / parser invariant.
2. **Reproduce locally.** Pipe the bytes through `kio` to see what category of failure manifests:
   - Use the reported artifact as input to `kio check` or copy its bytes to a temporary `*.kio` file first.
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
  - `<case>/workdir/main.kio` — the input (or a hand-cleaned equivalent if the raw bytes are non-UTF-8 or non-printable noise that hides the underlying construct).
  - `<case>/run.sh` — typically `cd workdir && exec "$KIO_BIN" check` or `cd workdir && exec "$KIO_BIN" build "$KIO_TARGET"` depending on which phase crashes.
  - `<case>/expected.exit` — the target exit code.
  - `<case>/expected.stderr.ignore` if stderr text isn't part of the contract.
- **Fix landing**: pair the minimal golden with an authorized parser/lexer fix where possible. Preserve a bug-exposing golden if the fix cannot land, following AGENTS.md's failing-case guidance; do not delete or skip it to obtain a green gate. If a cleaned input loses the crash, retain the exact bytes in a test at a layer that can represent them.

## 6. Run the fuzz suite once more if you fixed anything

If an authorized fix directive accompanies this audit and code changes landed, reproduce the exact crash against the unfixed and fixed code, then rerun affected targets at the default budget. Increase the budget only when the user's requested budget or concrete remaining risk justifies it.

## How to report

Group findings into:

1. **New crashes from this run** — name each, classify by category (panic / hang / wrong exit code / duplicate), and propose the golden-case shape (name, bucket, expected status).
2. **Harness regressions** — if `reports/fuzz.sh` itself failed (cargo-fuzz install drift, kio-rs/fuzz build error, etc.), name the symptom and likely cause.
3. **Stale artifacts** — files under `kio-rs/fuzz/artifacts/` that correspond to *already-fixed* bugs. Propose cleaning them up so future runs' diff is accurate.

For each crashing input, cite the artifact path and the proposed golden bucket.

**Default: report only.** With an authorized fix directive, follow [`ai/topics/audit-fix-mode.md`](../../../topics/audit-fix-mode.md) and the shared skill's authority boundaries. Findings outside scope remain in the report; a tracker or follow-up file requires its own existing authorization.
