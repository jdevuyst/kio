---
name: upgrade-deps
description: Reason-driven dependency bumps (Cargo, npm, mise toolchains, GitHub Actions) — security advisory, EOL/unmaintained line, or deprecation going fatal; absorbs the mechanical fallout keeping CI green; stops and reports when a fix would be more than mechanical
allowed-tools: Read, Grep, Glob, Bash, Edit, Write, Skill
---

# Upgrade dependencies (kio)

Bump the repo's *pinned* dependencies and absorb the fallout, keeping `kio-ci test run` green. A doer, not an `audit-*` — those ask "is the checkout self-consistent?" against in-repo ground truth; this reconciles the checkout against the *outside world* (what's been superseded, gone EOL, or deprecated upstream), so its verdict changes when reality moves, not when the checkout does.

In these commands `kio-ci` stands for the absolute path to this checkout’s
`ci/target/debug/kio-ci` launcher. Keep using that path in nested workspaces.
In Git Bash on Windows use `npm.cmd` for `npm`.

Use `kio-ci exec --toolchain=LANGUAGES -- COMMAND` with the selected languages
and add `--helpers=ID,...` before `--` for tools the command needs. See
[local tools](../../topics/local-tools.md). For example, after installing
the Cargo audit helper, run `kio-ci exec --toolchain=rust --helpers=cargo:cargo-audit -- cargo-audit audit`.
Do not let missing selected tools fall back to account compilers. Mise upstream
discovery and lock regeneration need the tracked configuration and online
maintenance context, rather than verified execution's offline configuration
snapshot. Keep these operations outside `kio-ci exec`.

For native mise discovery/lock commands, start an ordinary fresh shell without
`kio-ci toolchain env` exports or an enclosing `kio-ci exec`, then run from the
checkout root:

```sh
repo_mise=$(kio-ci toolchain bootstrap) &&
  "$repo_mise" trust .mise/config.toml &&
  MISE_AUTO_INSTALL=0 MISE_EXEC_AUTO_INSTALL=0 "$repo_mise" outdated --bump --local &&
  MISE_AUTO_INSTALL=0 MISE_EXEC_AUTO_INSTALL=0 "$repo_mise" -E optional outdated --bump --local
```

Repeat discovery for the other tracked environments. `--bump` compares beyond
exact configured requests; `--local` excludes unrelated account configuration.
Discovery does not authorize a bump or raising a compatibility floor.

Use that same pinned executable for `lock` or `-E ENVIRONMENT lock` after
editing tracked configuration. These operations intentionally use the original
checkout configuration and network, not a verified immutable snapshot. They
do not require an account mise installation. Reinstall affected environments
through the shared owner before returning to verified build/test execution.

## The invariant

Validate each upgrade on its affected consumers with the
[narrowest relevant checks](../../topics/local-ci.md#local-gate-coverage).
For a release, [settle versions](../publish-release/SKILL.md#settle-dependency-and-tool-versions)
before the audit and performance comparison. Use the agreed release gate
for the resulting tree. Do not start a separate broad run for the upgrade.
For a standalone upgrade, retain the [final integration check](../../topics/local-ci.md#local-gate-coverage). Confirm broad coverage with the maintainer first.

For toolchain bumps the invariant has teeth: emitted code must behave per spec
on the actual selected runtime. Run backend goldens under the affected tools
and retain focused native host-interface witnesses where the ordinary runner
embeds another runtime. In particular, selecting Node does not change the
QuickJS runtime embedded by the ordinary JS/TS runner. Compilation or a checker
pass is not runtime verification.

## What counts as a dependency — discover, don't hard-code

Don't trust a baked-in list; *discover* the surface each run, so a newly-added crate or package can't slip through. The only fixed thing is a small set of **ecosystem handlers** — each a (how-to-find, how-to-bump) pair — applied to whatever the repo actually contains:

| Ecosystem | Find | Bump |
| --- | --- | --- |
| Cargo | every tracked `Cargo.toml` | edit the manifest, then run `kio-ci exec --toolchain=rust -- cargo update -p <crate>` from that workspace |
| npm | every tracked `package.json` (outside `node_modules/`) | edit the manifest. In the project that owns the lock, regenerate it with `kio-ci exec --toolchain=js -- npm install --package-lock-only` |
| mise | tracked `.mise/config*.toml [tools]` files | edit the mise config, then `"$repo_mise" lock` or the matching `"$repo_mise" -E <env> lock` |
| Delegated toolchains and bootstrap | tracked manifests and bootstrap pins under `tools/toolchains/` | update the owning native manager/child request and verified upstream artifact or metadata identities; use the shared provisioning handler |
| GitHub Actions | `uses:` pins in `.github/workflows/*.yml` | repin the SHA / tag |

Discover with e.g. `git ls-files '*Cargo.toml' '*package.json' '.mise/config*.toml' 'tools/toolchains/*'`, each mise `[tools]` table, delegated handlers' manifest reads, and the workflows' `uses:` lines — never a hard-coded path list. Include exact native environment overlays and their locks. The handler set above is all that's fixed, and [`audit-upgrade-deps`](../audit-upgrade-deps/SKILL.md) pins it against reality: every real manifest *kind* has a handler, and every handler still resolves to a real manifest.

When upgrading `aqua:axodotdev/cargo-dist`, update `cargo-dist-version` in
[`dist-workspace.toml`](../../../dist-workspace.toml) alongside
`.mise/config.optional.toml` and its lock. Install the updated helper and regenerate
the release workflow from the checkout root.

```sh
kio-ci toolchain install js,rust --helpers=aqua:axodotdev/cargo-dist &&
  kio-ci exec --toolchain=js,rust --helpers=aqua:axodotdev/cargo-dist -- node ci/infra/release-workflow.cjs --generate
```

Review the
[publication prerequisites](../publish-release/SKILL.md#verify-readiness-and-publication-order)
against the new generator. Repeat the `exec` command with `--check` in place
of `--generate`. Check the pins and workflow assertions with the lint tools
active. On Linux and macOS, use a subshell with the minimal tools installed.

```sh
(
  settings=$(kio-ci toolchain env --minimal --format=sh) &&
    eval "$settings" &&
    kio-ci test run repo-lint/version-check repo-lint/github-lint
)
```

Mise's manager pin does not cover delegated child tools: discover those
requests and their metadata/checksum owners separately, including GHCup/GHC/cabal-install and
Rustup bootstrap. Reinstall/verify affected environments through the shared
owner, retaining side-by-side selection and configuration/default nonmutation.
Review external build-tool requirements in generated native package
descriptors. The canonical owner is `kio-rs/src/cmd/build/native_package.rs`.

- Java pins both `maven-compiler-plugin` and `maven-jar-plugin`. Check the
  client POM in `test-data/emissions/java/native_packages/host/client/`
  separately. Run `emissions/java/native_packages` and
  `emissions/java/maven_source_roots` with the selected Maven and JDK.
  Verify the configured Java release and the contents of the resulting JARs.
  Regenerating the Maven lock entries can point them back to Apache’s
  archive server. Use Maven Central for the Maven distribution on every
  platform. Verify the archive against the pinned SHA-512 before changing
  the URLs and test a fresh locked install.
- Python emits a setuptools lower bound in `pyproject.toml` and uses its
  build hooks. Check upstream advisories and supported Python versions before
  changing the requirement. Check exact setuptools selections in Python
  emission fixtures separately from the emitted lower bound. Verify source
  distributions, installed wheels, and their native consumers on the
  supported minimum and development Python via
  `test-data/emissions/python/native_packages` and
  `test-data/emissions/python/portable_wheel_imports`.

The [compatibility refresh](../refresh-target-language-compatibility/SKILL.md)
maintains lower and upper endpoint evidence. A justified upgrade can advance
the implementation's latest pin. Run
`kio-ci toolchain list` and `kio-ci test list baseline` before and after the upgrade.
Preserve every lower pin and every explicit ceiling pin.
If an endpoint shares the old latest environment, give it a separate
environment before advancing the latest pin. Verify both endpoints on affected
baselines. Changing a compatibility bound requires its own approval.

Before changing `github:owenlamont/ryl`, check the release archives and the
[Intel Mac build](../../topics/local-tools.md#toolchain-provisioning-policy).
The same version must be available on crates.io and build with the pinned
Rust compiler and locked dependencies without default features.

Proof tools have native release pins in `verification/lean/lean-toolchain` and
`verification/verus/verus-version`. For a justified update, refresh the matching
Linux and macOS archive URLs and checksums for x86-64 and ARM64 in
`.mise/config.toml` and regenerate `.mise/mise.lock`. Verify core setup. The
Verus release also selects a matching Rust compiler. Run the proofs, axiom
checks, deliberate mutations and compiler correspondence checks with those
exact releases.

Historical compatibility-test endpoints are deliberate test subjects, not
development-tool recommendations. Do not apply security or EOL upgrades to
them automatically: replacing an old endpoint loses evidence for that version.
Still assess exposure and follow the compatibility refresh skill's bounded-use
rules; if safe execution is unavailable, report the evidence gap rather than
silently updating or skipping the endpoint. Ordinary development and release
tools remain subject to the upgrade policy below.

Out of scope: Kio's *own* repo-wide version (the mirror list in `ci/src/checks/repo/manifests.rs`) — not a dependency, and `audit-versioning`'s domain. Leave it alone.

## Upgrade needs a reason

"A newer version exists" is **not** a reason; chasing it is the churn this skill exists to avoid. Upgrade only on:

- **Security** *(patch axis)* — an advisory against the pinned version (`cargo audit` / RUSTSEC, `npm audit` / GHSA, GitHub advisories for actions and toolchains; GitHub's Dependabot *alerts* are the passive backstop between runs). Take it *on sight* — at whatever granularity the fix ships (usually a patch / minor) and across a major if that's where it lives. A security advisory is always a reason, so the no-routine-patch rule below never suppresses it.
- **End-of-life / unmaintained** *(major-line axis)* — the pinned *line* no longer gets fixes. `endoflife.date` tracks major lines (node 20, go 1.22, ghc 9.10), so it catches a dead line, never patch lag within a live one — that's Security's axis. Determine it as a cascade: `endoflife.date` (covers node / go / rust / ghc) → if the toolchain isn't there (only Swift today), its release-policy page → if there's *genuinely* no signal and no LTS, track a current release rather than an unverifiable old pin ("no data" is usually *us not checking*, so verify before falling back). For libraries, crates.io / npm yank + deprecation flags.
- **Deprecation going fatal** — a feature you depend on is being removed. Check upstream runtime and retirement notices as well as actionlint / zizmor and build warnings. Inspect pinned actions' runtime metadata, including nested actions in composites; passing workflow linters does not establish runtime support.

When a reason *does* force a move, prefer the **LTS** line where the toolchain has one — node's even-numbered series, GHC's LTS — for its long support window and fewer future forced bumps; toolchains without LTS (go, rust, swift) take the latest *stable* release.

Explicitly **don't**: routinely bump a patch/minor of an otherwise-fine maintained dep, or chase a new *major* while your current line is still maintained — *unless* a reason (almost always Security) calls for it.

Check the mise commands and advisory sources above. Run
`kio-ci exec --toolchain=js -- npm outdated` in each npm project and
`kio-ci exec --toolchain=rust -- cargo update --dry-run` in each Cargo
workspace. Keep only candidates with a reason to upgrade.

Security and unmaintained advisories come from `kio-ci exec --toolchain=js -- npm audit` and Cargo's `cargo audit`, invoked from the relevant workspace as `kio-ci exec --toolchain=rust --helpers=cargo:cargo-audit -- cargo-audit audit`. `cargo audit` isn't part of cargo and isn't a standing core toolchain tool; it is pinned as `cargo:cargo-audit` in `.mise/config.optional.toml` and installed on demand with the optional Cargo-backed tools ([`local-tools.md`](../../topics/local-tools.md) § Toolchain provisioning policy): `kio-ci toolchain install rust --helpers=cargo:cargo-audit`. It runs *only* here, never as a CI gate — a security advisory is external, time-varying state, so gating `kio-ci test run` on it would redden unrelated PRs the day an advisory drops.

**"No reason" is a checked conclusion, not a default.** It means *no reason detected after running every detector you have* (the audits, `endoflife.date` / the release-policy page, the deprecation linters) — never a proof of safety. "`npm audit` clean" is "no *published* advisory," not "secure"; `endoflife.date` silence is "maintained" *or* "not tracked." A detector that's missing or inconclusive (no EOL data, an unqueryable advisory source, a transitive dep's unknown maintenance) is an **unknown** — it routes to the blind-spot fallback or gets flagged, it does *not* count as clear. So the per-candidate check is mandatory, and the report names which detectors ran — a "stayed put" must mean "checked and clear," not "didn't look."

## Bump and adapt

Trace the [storage impact](../../topics/cleanup.md#registration), including delegated downloads and installed versions. Update the [machine record](../../topics/scratchpad.md#ci-machines) within the authorized scope.

Apply the bump, regenerate the lock (`kio-ci exec --toolchain=rust -- cargo update -p <crate>` from the affected Cargo workspace, the npm lock, `"$repo_mise" lock`), and fix what breaks — **mechanically**. A fix adapts the consumer to the dependency's changed API or behavior (a rename, a changed signature, a moved import, a clippy adaptation). It never reshapes Kio to dodge a failure:

- If a bump surfaces a *real* bug — a clippy promotion exposes a genuine issue, a runtime release makes emitted code violate spec — **fix the bug with a dedicated regression** at the [appropriate test layer](../../../TESTING.md). Keep exposing goldens intact. Do not silence the lint or weaken the test.
- Don't reshape source or goldens to pass — `AGENTS.md` § Universal rules, "Goldens demonstrate behavior, not workarounds."

## When to stop

**Stop and report** if keeping the tree green needs more than a mechanical
fix. Examples include a migration across many call sites, a semantic
redesign or a bug fix you cannot complete and cover with a regression test.
Follow the “No partial implementations” rule in `AGENTS.md`. Explain which
dependency needed the change, why, where it got stuck and what a complete
fix would take.

## Deciding deferrals — the skill decides, it doesn't ask

### No compatible upstream fix is available

When an advisory affects a dependency but no upstream-supported compatible fix
has been released, retain the pin, bring the finding to the user's attention,
and continue the already-authorized work, including release publication. Do not
wait for an unavailable update or require a separate exception approval. Examples
include Firefox fixes not yet available in the browser build supported by
Playwright, and announced Node.js security patches that have not been released.

Verify upstream availability rather than assuming it. Report the affected
version, known severity and remaining uncertainty, why the fix is unavailable,
and where the dependency is used or distributed, including devcontainers.
Record that disposition with the dependency/release evidence; it is not a clean
security result or a claim that the vulnerability cannot be exploited. Recheck
availability when finalizing release readiness and at the next dependency review.

This rule does not cover an available fix that is merely inconvenient or needs
a migration, nor a failed or inconclusive detector. Use the normal upgrade and
stop rules for those cases. Do not force an unsupported browser/runtime pairing
to manufacture a nominal upgrade.

### Available fixes and disproportionate deferrals

An available fix for a real advisory with a plausible exploit path in shipped
or runtime code is *taken*, subject to the migration stop rule above. But many
findings have **no practical impact and only a disproportionate fix** —
re-surfacing those for the user every run is busywork. Decide these yourself;
don't ask.

**Defer** — silently, on your own judgment — only when **all three** hold:

1. The advisory is informational / unmaintained, *or* its exploit vector is structurally absent in how the dep is used (e.g. serializing the project's own data, not attacker input).
2. The code is never compiled into a shipped artifact — target-conditional, or a dev/test-only dependency.
3. The only available fix is disproportionate — a major bump of an *unrelated* dependency, or a breaking change needing full re-validation, for no real security gain.

Otherwise: a cheap fix → **take it**; a genuine judgment call → **escalate to the user**. The unavailable-fix rule above is report-and-proceed, not a silent deferral. Never silently defer a real vulnerability with a plausible vector in runtime code.

Re-apply the disproportionate-deferral criteria each run; do not grandfather an
earlier decision. Only findings meeting all three criteria above stay out of
the report. Unavailable-fix findings remain reported and recorded as specified
above; new advisories or changed circumstances are assessed normally.

## Report

After a toolchain upgrade, compare previous and current pins with installed
versions. Flag potentially unused versions, the manager and store, evidence,
known baseline consumers and any uncertainty. Use the read-only inventory in
[Installed tools](../free-disk-space/SKILL.md#installed-tools). An upgrade
does not authorize uninstalling anything.

Summarize which dependencies changed and why, the code fixes and regression
tests added, what stayed put and why, and any decisions still needed.
