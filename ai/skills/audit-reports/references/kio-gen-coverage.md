# kio-gen Coverage-Delta Audit

Anchor: [`TESTING.md`](../../../../TESTING.md) § Coverage tracking — the optional kio-gen coverage audit described there is this skill; it measures the generative layer's marginal contribution over the goldens-alone baseline.

Run the checked-in reporting harness with a fixed implementation for comparable passes:

```sh
kio-ci report run kio-gen-coverage-delta --impls=js --keep-work
```

The report requires `cargo-llvm-cov`. Check its availability with
`kio-ci test run smoke-reports` before starting a campaign.

With `--keep-work`, use the printed evidence directory under
`scratchpad/reports/kio-gen-coverage-delta/run-*/`. Failed runs keep
their isolated build for diagnosis.

The runner exercises the generated batch first. A nonempty batch
must include a successful program. A batch made up of rejections fails
before the runner starts the authored goldens. It runs those goldens
once and compares two `cargo-llvm-cov` measurements.

1. **Baseline** — the hand-written goldens profile alone.
2. **With kio-gen** — the exact same goldens profile combined with the freshly generated batch's profile.

`delta = (with-kio-gen) - (baseline)` is the additional line coverage kio-gen contributes.

Useful flags:

```sh
kio-ci report run kio-gen-coverage-delta --impls=js --count=100 --seed=42 --keep-work
kio-ci report run kio-gen-coverage-delta --impls=js --count=25
kio-ci report run kio-gen-coverage-delta --impls=js --seed=42 --keep-work
```

The default count is 500 generated cases. Use a smaller count only to
validate the harness. Report the count and seed. Even `--count=0` runs
all the authored goldens. Its two measurements must match. The report
offers JavaScript and Rust and uses both by default. Its `--all-impls`
option covers those two hosts. Check that `--impls` uses the same parser
as `test run`, that each cohort receives the validated selection, and that
duplicates and unsupported versions fail before any build starts.
Review aggregate cost and follow the
[local coverage rules](../../../../AGENTS.md) before a broad run.

`--seed` seeds the generator only. `--sample-impls` independently chooses backend assignments for each cohort. The paired measurements reuse the exact same goldens profile even under sampling. When comparing separate reports, prefer a fixed `--impls=js` or another justified fixed supported subset, state the backend scope, and check the recorded execution selections. Keep `--keep-work` so logs and both cohorts' raw profiles survive for interpretation.

Before accepting a real run, inspect `compiler.hash`, `verified.hash`,
`compiler.meta`, `compiler-build.log` and the recorded coverage settings.
The runner builds one default-feature release compiler in an isolated
target. It executes a snapshot of that binary for both workloads.
Check that both workloads use an uninstrumented `kio-prime` from the
shared CI build for scripts and round trips. Host tools also stay
uninstrumented.

Review both `*-selected.txt` files. Each lists successful checks,
including the host assignments and standalone source checks. Count a
compiler-only case once regardless of backend selection. Check that both
measurements use the same sources and line totals, and inspect the
separate raw profiles. The runner reuses the exact golden profiles in
the combined measurement. A failed run leaves its files for diagnosis.

`kio-ci test run repo-lint/kio-gen-coverage-isolation-selftest` checks
the harness with small synthetic profiles. Only a measurement on the
production compiler supports a coverage claim.

## Interpretation

These thresholds are rough workload heuristics, not acceptance criteria or evidence of semantic completeness. Interpret them only after validating the profiles, identical baseline selection, and denominator:

- **Large positive, around 5pp or more** — kio-gen is reaching code paths the hand-written goldens do not. The generator is earning its keep.
- **Small positive, under about 1pp** — the generator mostly overlaps the goldens. Consider expanding generator surface coverage or absorbing its unique value into focused goldens.
- **Zero or negative** — investigate the harness before drawing distribution conclusions. Likely causes are generated-case failures, stale kio-gen grammar support, no profile data, or the instrumented binary not being used.

If the delta is unexpectedly low, inspect the preserved logs with `--keep-work` and check:

- Did the goldens and generated batch pass?
- Did `cargo llvm-cov` produce nonzero `*.profraw` data?
- Did the generated batch include successful programs and did the intentionally invalid programs produce their expected errors?
- Did the selected implementation set cover the code areas under discussion?

## Report Shape

Report:

1. `seed`, generated `count`, and selected `impls`.
2. `goldens-alone` line coverage.
3. `goldens + kio-gen` line coverage.
4. Delta in percentage points.
5. Interpretation and suggested follow-ups.

**Default: report only.** If invoked with a fix directive, follow [`ai/topics/audit-fix-mode.md`](../../../topics/audit-fix-mode.md): use the delta as evidence for concrete generator or corpus fixes, and do not land speculative coverage padding.
