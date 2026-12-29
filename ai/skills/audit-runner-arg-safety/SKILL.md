---
name: audit-runner-arg-safety
description: Verify no run.args token can feed the per-backend test runner an abusable command-line option, and that contrib run.sh scripts stay within the maintainer-reviewed sandbox — the untrusted-contribution attack surface.
allowed-tools: Read, Grep, Glob, Bash
---

# Runner argument-safety audit

`test-data/contrib/` accepts external pull requests, so a contrib case's
`run.args` and `run.sh` are **untrusted input** until a maintainer reviews and
runs them. This skill verifies that input can't turn the per-backend test runner
into a weapon — the concern the contrib lane's threat model turns on. The other
corpora (`goldens/`, `poc/`, `castles/`) are maintainer-authored, so the same
sweep there is drift-detection rather than defence, but run it too: a dangerous
    pattern shouldn't exist anywhere. Emissions are also maintainer-authored,
    but their contract forbids `run.args` entirely: each case owns one
    success-only `run.sh`. Check that validation rejects `KIO_RUNNER` and
    the case runs without a runner proxy.

## 1. The runner argument surface

Establish what the runner is *supposed* to receive, from the code, not memory:

- The case runner in `ci/src/checks/cases.rs` passes prepared `run.args`
  tokens followed by `out/<target>`. Most tokens are
  passed literally; the harness consumes
  `--artifact-namespace <target-id>=<namespace>` and passes only the selected
  target's namespace to the target-local runner CLI.
- `arguments` in `ci/src/corpus/inputs.rs` checks the token character class
  `[A-Za-z0-9._/@=+:-]`, case option names, and argument presence before
  translation. The native runner validates protocol and profile names and
  the backend-specific namespace grammar. Runner help and positional
  artifact paths belong to direct runner invocations.
- Read the runner's own argument handling — the parsing lives in the per-backend
  bins (`ci/infra/kio-test-runner-rs/src/bin/kio-test-runner-*.rs`), with shared
  helpers under `src/shared/`. Establish which runners accept each option.
  Check `--protocol <name>`, the optional `--profile <name>` where supported,
  the harness-supplied `--package-name <name>` and the target-local
  `--artifact-namespace <effective-namespace>` attached to the preceding
  package descriptor, plus `-h`/`--help`;
  the output dir is positional (exactly one, or exactly two for `--protocol
  coexist`). Re-derive this from the code, since flags can be added.

The safe shape of a `run.args` file is therefore: **empty**, or the runner's
known flags with expected values — `--protocol <registered-name>` and, where
used, `--profile <name>` / the harness-level portable
`--artifact-namespace <target-id>=<namespace>`. Every selected namespace value
must pass the runner backend's public namespace grammar before it is used as an
artifact path, import, or compiler argument; accepting `/`, `..`, an absolute
path, or a backend-invalid namespace or identifier is a high-severity finding. A token that
is neither a known flag nor its expected value is a finding to explain or fix.

Exercise [native case arguments](../../../ci/src/corpus/inputs.rs).
Use separate and inline values, multiple host namespaces, invalid and
empty tokens, and a forbidden package override. A compile-only build still
checks the case argument syntax. It never invokes a host runner, so it
cannot establish that the chosen runner accepts a particular value.

## 2. Sweep run.args across the corpora

Before classifying tokens, report any `test-data/emissions/**/run.args` as a
corpus-layout finding. It must be removed, not allowlisted: emission scripts do
not invoke the runner, and a runner argument would blur the fixed-host/artifact
assertion boundary.

```sh
find test-data/emissions -name run.args -type f -print
```

For the remaining language corpora:

```
git grep -l '' -- 'test-data/**/run.args' | while read -r f; do
  # awk (not `tr < "$f"`) so a file with no trailing newline can't merge
  # its last token with the next file's first token.
  awk '{ for (i = 1; i <= NF; i++) print $i }' "$f"
done | sort -u
```

Use the distinct tokens as an inventory. Check each file with its original
argument order and target. Follow `arguments` in `ci/src/corpus/inputs.rs`
for both `--flag value` and `--flag=value` forms.

- Resolve `--protocol` against the native registry in
  `ci/infra/kio-test-runner-rs/src/shared/protocol.rs`.
- Check every selected runner before accepting `--profile`. The harness
  forwards it to all targets. Rust, Haskell and Swift apply the profile.
  Go accepts it without changing the build. Check the value against
  `OptProfile::parse` in the same directory's `opt_profile.rs`.
- For `--artifact-namespace`, check the target selection and the selected
  value against the backend grammar in `src/shared/artifact_identity.rs`.
  The character allowlist alone cannot establish that a namespace is valid.

Report unknown selectors and values, missing operands, unexpected positional
arguments and attempts to supply harness-owned inputs. Identify which check
rejects each one. Report a path outside the case directory that reaches a
runner as a high-severity finding.

## 3. Contrib run.sh scrutiny

A `run.sh` runs arbitrary shell, accepted only because a maintainer reviews it
before applying the `test-contrib` label (see `ai/topics/contributing.md` and
`.github/workflows/contrib-run.yml`). Verify the guard rails around it hold:

- `pr-policy-check.yml` flags a run.sh case with an advisory comment, and
  `contrib-run.yml` runs only on the maintainer-applied `test-contrib` label
  with the label stripped on every push. Confirm both still do so — a run.sh
  case that could run *without* the maintainer gate is the worst finding here.
- Sweep `test-data/contrib/**/run.sh` for shell that escapes the case sandbox:
  network egress (`curl`, `wget`, `nc`, `/dev/tcp`), writes outside the case
  dir, `eval` of fetched content, or reads of host paths outside the checkout.
  These aren't auto-forbidden (a maintainer may accept one), but each is a
  finding to justify.
- Check the complete submitted tree against the file allowlist in
  `pr-policy-check.yml`. In `ci/src/corpus/contrib.rs`, follow
  `Index::validate_contributions` into `validate`. Local builds can leave
  generated files under `workdir/`. Verify that skipping those files locally
  does not permit submitting them or a second script.

## How to report

Group findings into:

1. **Abusable run.args** — a token that reaches the runner as an unexpected
   flag or path (path-traversal / absolute path first).
2. **Missing gate** — a contrib run.sh path that could run without the
   maintainer label, or an allowlist hole letting a non-`run.sh` script in.
3. **Sandbox-escape run.sh** — network / out-of-case-write / eval patterns to
   justify or remove.
4. **Emission contract drift** — any emission `run.args`, runner invocation, or
   attempt to turn its independently owned host/artifact assertion into a
   runner protocol.

For each, cite the file and the exact token / line.

**Default: report only.** If invoked with a fix-it directive, follow
[`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
