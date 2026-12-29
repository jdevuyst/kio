---
name: audit-local-running-guidance
description: Verify local running guidance stays split between local-tools.md, local-ci.md, and local-performance.md, and that the cleanup index (ai/topics/cleanup.md) stays a resolving, mechanics-free routing layer over them
allowed-tools: Read, Grep, Glob, Bash
---

# Local-running guidance audit

The local-running guidance is intentionally split across three files:

- `ai/topics/local-tools.md` — third-party/local tool mechanics: devcontainer, tool versions, sccache setup, scheduler-native Cargo serialization, and related environment variables.
- `ai/topics/local-ci.md` — Kio check infrastructure mechanics: what scripts do, selector syntax, logs, exit-code handling, cache-clearing behavior, and local coverage knobs.
- `ai/topics/local-performance.md` — advisory local performance strategy: warm caches, one-worktree and multi-worktree tradeoffs, cold-build coordination, and parallel local-session fan-in.

This skill keeps the split sharp and verifies the old standalone `parallel-agents.md` concept has not crept back as a topic file or source-of-truth.

Read AGENTS.md and the three local-running topic files before starting.

## 1. The topic set is complete and exclusive

`AGENTS.md` must reference all three local-running topics, and `ai/topics/parallel-agents.md` must not exist.

```sh
for f in ai/topics/local-tools.md ai/topics/local-ci.md ai/topics/local-performance.md; do
  [ -f "$f" ] || echo "missing local-running topic: $f"
  grep -qF "$f" AGENTS.md || echo "AGENTS.md does not reference: $f"
done
[ ! -e ai/topics/ci.md ] || echo "retired topic still exists: ai/topics/ci.md"
[ ! -e ai/topics/parallel-agents.md ] || echo "retired topic still exists: ai/topics/parallel-agents.md"
```

Also scan tracked files for stale links:

```sh
git grep -nE 'ai/topics/(dev-env|ci|parallel-agents)\.md|dev-env\.md|parallel-agents\.md' -- \
  AGENTS.md ai/ ci/ .github/ docs/ specs/ README.md CONTRIBUTING.md TESTING.md |
  grep -v 'ai/skills/audit-local-running-guidance/SKILL.md'
```

Findings:

- **Missing topic / pointer** — one of the three files is absent or not linked from AGENTS.md.
- **Retired topic** — `ai/topics/ci.md` or `ai/topics/parallel-agents.md` exists.
- **Stale link** — any tracked file points at `dev-env.md`, `ci.md`, or `parallel-agents.md` after the rename.

## 2. Local-running guidance anchors stay present

Read the [scoping table](../../topics/local-ci.md#when-focused-checks-suffice).
Check its advice for a symlinked root module, prose-only changes,
repository lint configuration, a compiler change and an uncertain
boundary. Verify that focused commands select the intended work, the
default gate discovers tools, and failed checks remain visible during
a long run. Compare [the local and hosted selections](../../../TESTING.md#selecting-native-checks)
with the actual profile expansions and previews. In particular, local
emissions cover all cases for selected backends, hosted Linux samples
one per backend and neither replaces runtime golden coverage.

`local-performance.md` must keep advisory machine/session guidance for warmup, contention, failure handling, and multi-session fan-in.

```sh
grep -qF '## Machine shape and contention' ai/topics/local-performance.md ||
  echo 'local-performance.md missing machine/contention guidance'
grep -qiE 'constrained CPU|constrained .*memory|many-core' ai/topics/local-performance.md ||
  echo 'local-performance.md missing constrained/many-core scenario guidance'
{ grep -qF 'KIO_CI_SERIALIZE_CARGO' ai/topics/local-performance.md &&
    grep -qF 'CARGO_BUILD_JOBS' ai/topics/local-performance.md; } ||
  echo 'local-performance.md missing scheduler-native Cargo serialization / CARGO_BUILD_JOBS guidance'
grep -qiE 'CPU.*(wall|elapsed)|(wall|elapsed).*CPU' ai/topics/local-performance.md ||
  echo 'local-performance.md missing CPU/wall contention-reading guidance'
grep -qF 'kio-ci watch-builds' ai/topics/local-performance.md ||
  echo 'local-performance.md missing watch-builds warmup guidance'
grep -qiE 'broad hygiene.*warmup|warmup.*broad hygiene' ai/topics/local-performance.md ||
  echo 'local-performance.md missing broad-hygiene warmup warning'
grep -qF '## Failure handling' ai/topics/local-performance.md ||
  echo 'local-performance.md missing failure-handling guidance'
grep -qiE 'process tree you launched|specific process you launched' ai/topics/local-performance.md ||
  echo 'local-performance.md missing owned-process termination guidance'
# AGENTS.md carries the short rule and routes to the lifecycle section that
# defines which action is blocked and which work can continue.
agents_lifecycle=$(grep -F -- '- **Delegated and background work remains owned until reconciled.**' AGENTS.md)
agents_authority='(^|[.!?][[:space:]]+)continue independent work during approval waits[.]'
performance_authority_scope='(^|[.!?][[:space:]]+)an authority wait is scoped to the action that needs the unanswered decision[.]'
performance_authority_safe_work='record that blocked action and the decision or event that releases it,[[:space:]]+then[[:space:]]+continue work that does not prejudge the answer:[[:space:]]+read-only investigation'
printf '%s\n' "$agents_lifecycle" | grep -qiE "$agents_authority" ||
  echo 'AGENTS.md missing independent work during approval waits'
printf '%s\n' "$agents_lifecycle" | grep -qF '(ai/topics/local-performance.md)' ||
  echo 'AGENTS.md no longer routes the ownership rule to local-performance.md'
tr '\n' ' ' < ai/topics/local-performance.md | grep -qiE "$performance_authority_scope" ||
  echo 'local-performance.md missing scoped authority-wait rule'
tr '\n' ' ' < ai/topics/local-performance.md | grep -qiE "$performance_authority_safe_work" ||
  echo 'local-performance.md missing safe work during authority waits'
if printf '%s\n' 'Do not continue independent work during approval waits.' |
    grep -qiE "$agents_authority"; then
  echo 'authority-wait anchor accepts inverted AGENTS.md wording'
fi
if printf '%s\n' 'An authority wait is never scoped to the action that needs the unanswered decision.' |
    grep -qiE "$performance_authority_scope"; then
  echo 'authority-wait scope anchor accepts inverted local-performance.md wording'
fi
if printf '%s\n' 'Record that blocked action and the decision or event that releases it, then do not continue work that does not prejudge the answer: read-only investigation.' |
    grep -qiE "$performance_authority_safe_work"; then
  echo 'authority-wait safe-work anchor accepts inverted local-performance.md wording'
fi
grep -qiE 'integration worktree|final local gate|scoped checks' ai/topics/local-performance.md ||
  echo 'local-performance.md missing multi-session scoped-then-integration guidance'
grep -qiE '`git worktree add`.*does not change.*(working directory|cwd)' ai/topics/local-performance.md ||
  echo 'local-performance.md missing worktree-add cwd guidance'
grep -qF '`git -C <worktree>`' ai/topics/local-performance.md ||
  echo 'local-performance.md missing explicit worktree mutation context'
worktree_mutation_prohibition='(never|do not|must not|may not)[[:space:]]+chain[^.]*implicit-context'
matches_worktree_mutation_prohibition() {
  grep -qiE "$worktree_mutation_prohibition"
}
tr '\n' ' ' < ai/topics/local-performance.md | matches_worktree_mutation_prohibition ||
  echo 'local-performance.md missing implicit-context worktree mutation prohibition'
if printf '%s\n' 'You may chain worktree creation with an implicit-context `git cherry-pick`, `git commit`, or `git merge`.' |
    matches_worktree_mutation_prohibition; then
  echo 'worktree mutation prohibition anchor accepts affirmative permission wording'
fi
for command in '`git cherry-pick`' '`git commit`' '`git merge`'; do
  grep -qF "$command" ai/topics/local-performance.md ||
    echo "local-performance.md missing worktree mutation command: $command"
done

# The single native scheduler contract stays portable and visible.
grep -qF 'std::thread::available_parallelism' ai/topics/local-ci.md ||
  echo 'local-ci.md missing native available-parallelism work-capacity guidance'
grep -qF 'work -> cargo -> compiler' ai/topics/local-ci.md ||
  echo 'local-ci.md missing scheduler resource-order guidance'
grep -qF 'KIO_CI_SERIALIZE_CARGO=1' ai/topics/local-ci.md ||
  echo 'local-ci.md missing scheduler-native Cargo serialization guidance'
grep -qF 'kio-ci test run scheduler-self-test' ai/topics/local-ci.md ||
  echo 'local-ci.md missing native scheduler self-test guidance'
grep -qiE 'macOS.+Windows|Windows.+macOS' ai/topics/local-ci.md ||
  echo 'local-ci.md missing macOS/Windows native scheduler evidence'
{ grep -qiF 'Cross-target compilation' ai/topics/local-ci.md &&
    grep -qiF 'cannot prove' ai/topics/local-ci.md; } ||
  echo 'local-ci.md missing cross-target evidence limitation'
grep -qiF 'generic readiness hook' ai/topics/local-ci.md ||
  echo 'local-ci.md missing generic readiness-hook contract'
{ grep -qiF 'sccache' ai/topics/local-ci.md &&
    grep -qiF 'adapter' ai/topics/local-ci.md; } ||
  echo 'local-ci.md missing explicit sccache-adapter ownership'
grep -nE 'KIO_CARGO_LOCK|flock|`nproc`|nproc slots|Windows[^.]+(direct route|bypass)' \
  AGENTS.md ai/topics/local-tools.md ai/topics/local-ci.md \
  ai/topics/local-performance.md TESTING.md test-data/README.md &&
  echo 'stale scheduler/cargo-lock claim remains in local-running guidance'
```

Findings:

- **Missing scoping guidance** — `local-ci.md` lost the decision table or one of its required rows/caveats.
- **Missing performance guidance** — `local-performance.md` lost the warmup, contention, failure-handling, authority-wait, multi-session scenario, or worktree-mutation safety guidance.
- **Scheduler-contract drift** — local guidance loses the one native three-resource model, portable work-capacity query, native macOS/Windows evidence, explicit generic readiness hook, or cross-target evidence limit; or it revives an external Cargo lock, `flock`, `nproc` fallback, shell policy engine, or Windows bypass.

## 3. Ownership stays sharp

Each file owns a distinct kind of information:

- `local-tools.md` explains third-party tooling and local entry-point mechanics. It may show how to configure `sccache`, inspect wrapper state, or enable the scheduler-native Cargo resource; it should not advise when a workflow should use those tools beyond brief cross-links.
- `local-ci.md` explains check infrastructure mechanics. It may say `kio-ci test run --all-impls` is heavier than `--sample-impls` and explain selector semantics; it should not carry broader local performance strategy.
- `local-performance.md` carries the local strategy and coordination advice. It should link back to the tools and CI mechanics rather than restating setup or selector details at length.

Detection — surface likely ownership drift:

```sh
grep -rniE 'fan[ -]out|integration worktree|parallel local|long-lived .*worktree|warm `?target|cold `?kio-rs|redundant broad|serialize cold' \
  ai/topics/local-tools.md ai/topics/local-ci.md
grep -niE 'RUSTC_WRAPPER|KIO_TEST_RUNNER_COMPILER_WRAPPER|SCCACHE_DIR|KIO_CI_SERIALIZE_CARGO|--impls=|--gen-count|FAILED:|PASSED:' \
  ai/topics/local-performance.md
```

For each hit, classify:

- **Mechanism / cross-link** — the file briefly names an adjacent concept to route the reader. Pass.
- **Ownership drift** — a file explains another file's subject in detail. Finding: move the detail to the owning topic and leave a cross-link.

## 4. Performance guidance stays advisory and machine-agnostic

`local-performance.md` must read as guidance, not law. Hedged phrasing ("prefer", "usually", "tends to", "normally", "tradeoff") is correct. Imperative mandates presented as the only valid procedure are the failure. The delegated/background lifecycle and worktree mutation-context safeguard are correctness rules rather than performance heuristics, so their imperative form is expected.

```sh
grep -niE '\b(must|always|never|required|mandatory|forbidden)\b' \
  ai/topics/local-performance.md
```

For each hit, classify:

- **Advice / contract pointer** — hedged, or pointing to a rule owned by AGENTS.md or `local-ci.md`. Pass.
- **Dictation** — the doc itself elevates a performance heuristic to a mandate with no "prefer / usually / judgment call" escape. Finding: soften to advisory framing.

None of the three local topics may pin a developer machine's specs: no core counts, RAM figures, named box specs, disk sizes, or concrete local checkout/worktree paths.

```sh
grep -niE '[0-9]+ *-?(cores?|cpus?|threads?|gb|gib|mb|mib|tb)\b' \
  ai/topics/local-tools.md ai/topics/local-ci.md ai/topics/local-performance.md
grep -niE '[0-9]+(\.[0-9]+)? *(gb|gib|mb|tb)?\s*(free|of ram|memory|disk)' \
  ai/topics/local-tools.md ai/topics/local-ci.md ai/topics/local-performance.md
grep -niE '(^|[[:space:]`"])(/tmp/|/home/|~/|~[[:alnum:]_-]+/)' \
  ai/topics/local-tools.md ai/topics/local-ci.md ai/topics/local-performance.md
```

Classify per hit: a tool's *own documented location* (`~/.ghcup/bin`, `~/.cache/sccache`, an `$XDG_CACHE_HOME` default) is the file's subject matter and portable — pass; a maintainer's checkout path, worktree layout, or hardware quantity is a finding. See [`ai/topics/no-leak.md`](../../topics/no-leak.md) § The portability filter for the litmus.

Findings:

- **Prescriptive drift** — `local-performance.md` dictates a performance procedure as the single correct way instead of advising.
- **Machine leak** — a local-* topic pins a concrete hardware quantity or a maintainer's local path.

## 5. The cleanup index stays a resolving, mechanics-free routing layer

Trace [checkout cleanup](../../../ci/README.md#clean-a-checkout) from a real
producer to its command. In disposable checkouts compare preview and removal
for build products, nested fixture packages and cache-only cleanup. Include
an active CI command, a tracked file, a linked directory, a nested repository,
old output without ownership and the running launcher. Verify a combined
selection uses the compiler before removing it. Preserve unselected outputs,
distribution artifacts and scratchpad. Test the documented commands for
both users and agents. Check each new producer against the
[registration rule](../../topics/cleanup.md#registration).

The [cleanup index](../../topics/cleanup.md) routes every class of output
to its owner, cleanup command or exemption. The owning tool documents
the mechanics. The skill handles decisions about active use and retention.

- **Rows resolve** — every owning-doc citation in the index (file § heading) points at a file and heading that exist; verify with anchor greps like § 2's.
- **Cleanup scopes** — Match the resource tables to actual command previews.
  Verify that `clean cases` covers private caches and owned output,
  `clean build` covers CI compiler targets, published drivers and the default Lean cache,
  and `cache clear downloads` includes the published editor archives.
  Exercise the driver, proof, editor and toolchain paths with unrelated
  files nearby. Check old and current CI builds beside an unrelated
  target. Preserve the running launcher. Exercise fixture cleanup with
  a compatible release build and with no compiler. Only interactive cleanup
  may offer to build one, with a negative default. Verify previews and
  redirected runs never build. Use isolated roots for removal tests.
- **No orphan caches** — compare each local topic, compiler cache layer,
  CLI reference, [checkout cleanup](../../../ci/README.md#clean-a-checkout)
  and [shared downloads](../../../ci/README.md#clearing-shared-downloads)
  with the index in both directions. Flag missing and stale rows.

- **Separate Cargo workspaces** — check the target directories of distribution and test tools as well as the main compiler. Trace `kio-rs/dist/target/` to [distribution builds](../free-disk-space/SKILL.md#distribution-builds). Verify that a disposable build is reclaimable and that the bulk wipe leaves release evidence intact.
- **The index stays an index** — no env-var recipes, no clearing procedures, no keying mechanics beyond naming a knob. A row that starts teaching is a finding; the content belongs in the owning doc (the same routing discipline [`audit-kio-guide`](../audit-kio-guide/SKILL.md) enforces for `kio-authoring.md`).
- **Runner toolchain caches stay pinned and accounted-for** — the doc-to-reality half the index alone can't see. A cache-backed runner adapter that runs a compiler pins that compiler's default toolchain caches under its staging tempdir (Go's `GOCACHE`, Haskell's Cabal configuration and store, and swiftc's `-module-cache-path`); left unpinned it writes to a machine-shared default (`~/.cache/go-build`, `~/.cache/clang/ModuleCache`) — the leak class the swiftc clang module cache was, invisible to a doc-to-doc audit because it lived in no doc. Compare the transient-cache inventory in `cleanup.md` with
  [runner-cache-hermeticity](../../../ci/src/checks/cases/hermeticity.rs).
  Check that the probe uses
  the same inventory as the golden metadata, and compare the inventory to the
  adapters' shared cache registrations. A custom host script owns its own
  build path. For Java cache coverage, use a selected native JDK that meets the
  runner's documented cache trust rules. Compare `--memory=normal`
  and `--memory=low` under HotSpot, confirm separate cache misses and
  hits and verify that existing JVM options take precedence. Confirm
  the runtime JVM and test selection stay unchanged. A direct `javac` invocation alone
  does not establish artifact-cache coverage. The redirected XDG tree can
  detect only defaults that honor that location. Inspect other native state
  paths in the adapters as well.
- **Emission scratch stays temporary** — verify that an emission script
  builds from a private copy. Check the temporary directory and cache
  on both success and failure. Check that the cleanup index distinguishes
  temporary emission state from shared runner artifacts and links to
  guidance for retained failures.
  Check that Haskell emissions, host guides and toolchain smoke tests
  use the selected tools with a fresh private Cabal directory. Verify a
  cold offline build with no shared configuration, store, ambient GHC
  package database or repository initialization.
  Ensure the [emission scripts](../../../test-data/emissions/README.md#layout)
  preserve this setup.

```sh
grep -qF 'GOCACHE' ci/infra/kio-test-runner-rs/src/go/bin_cache/mod.rs ||
  echo 'go runner adapter no longer pins GOCACHE'
grep -qF 'module-cache-path' ci/infra/kio-test-runner-rs/src/swift/bin_cache/mod.rs ||
  echo 'swift runner adapter no longer pins -module-cache-path'
grep -qF 'CABAL_DIR' ci/infra/kio-test-runner-rs/src/haskell/bin_cache/mod.rs ||
  echo 'haskell runner adapter no longer pins the Cabal directory'
grep -qiE 'GOCACHE.*Cabal.*module cache' ai/topics/cleanup.md ||
  echo 'cleanup.md no longer accounts for the pinned runner toolchain caches'
# Check each runner using the shared artifact cache against its registration.
for adapter in ci/infra/kio-test-runner-rs/src/bin/kio-test-runner-*.rs; do
  if grep -qF '../shared/build_cache/mod.rs' "$adapter"; then printf '%s\n' "$adapter"; fi
done
grep -B1 'runner_cache: Some' ci/src/toolchain/catalog.rs
grep -qiE 'emission.*(temporary|TMPDIR)|temporary.*emission' ai/topics/cleanup.md ||
  echo 'cleanup.md no longer accounts for transient emission builds'
grep -qiE 'emission.*never.*shared runner artifact cache' ai/topics/cleanup.md ||
  echo 'cleanup index no longer distinguishes temporary emissions from shared runner artifacts'

```

### Cleanup coverage

On Unix run `kio-ci test run repo-lint/free-disk-space-preflight-selftest`.
Check that the simulated process table includes the current bootstrap
script, launcher, compilers and test runners. Verify that shared cache
examples preview only the selected backend and suite. Exercise these examples with stand-ins for destructive commands.

Check the [toolchain removal tests](../audit-install/SKILL.md) against
the cleanup instructions. An idle checkout may need a reinstall. Treat it
separately from an active reader. Check reports explain retained space and
that ordinary authorized cleanup does not require repeated prompts.

Apply [registration](../../topics/cleanup.md#registration) in two directions.

1. Compare the [inventory](../../topics/cleanup.md#cleanup-inventory),
   [exclusions](../../topics/cleanup.md#exclusions) and
   [free-disk-space](../free-disk-space/SKILL.md) in both directions.
   Resolve each link and anchor. For each owner check the real command's
   help and preview or the documented reason for exemption. In a disposable
   copy remove an owner, break a link, rename a selector and change an
   exclusion. Check that each discrepancy is reported. Trace inspection
   only, targeted removal and a space goal with an explicit exclusion.
   Verify the excluded files survive and inspection makes no changes.

2. Independently trace writes by skills, other agent instructions,
   installers, builds, CI, reports, worktrees, containers, VMs and SSH jobs.
   Include failed and interrupted runs. Check every cache (including delegated and transient caches) and
   substantial output against the inventory, exclusions and actual procedure.
   Look for missing or duplicate owners even when registration matches.
   Exercise a new cache with an adequate existing owner, a new workflow
   requiring its own procedure, and an abandoned directory encountered
   during unrelated debugging. Verify gaps are reported without discarding
   evidence.

Independently inventory installed tools on the host, including optional
helpers, managers left after VM removal, proof tools and delegated versions.
From a fresh shell in another worktree, follow
[tool discovery](../free-disk-space/SKILL.md#locate-retained-tools)
and compare actual paths and versions both ways. Try an unset override,
a retired store and a direct install missing from manager output. Flag any
unreachable retained tool, stale entry reported as live or unsafe inference
that an unknown installation can be deleted.

Change only a skill, then only an example in another guidance file.
Have each invoke an existing tool that now retains extra output. In a
disposable directory compare the files left by normal and interrupted
runs with the [registered procedures](../../topics/cleanup.md#cleanup-inventory).
Check indirect writes, repeated small files and copies on other machines.
Flag missing coverage even when all skills are registered. Confirm that an
existing owner with adequate safeguards suffices and that requested logs
remain protected. For unfamiliar retained output, check that a
[private note](../../topics/scratchpad.md#cleanup-notes) lets a new agent
find the resource, identify pending consumers and recover the cleanup
criteria. Check it is updated after removal. Ordinary well-described
outputs need no duplicate note.

Test [removal decisions](../free-disk-space/SKILL.md#before-removal) with
disposable examples on the execution host. An unrelated live job must allow
previously authorized independent cleanup without a second request. A pending
reader, shared cache needed later, incomplete or failed case, changed path
or protected archive must survive. Check actual space recovery and that
the goal stops further cleanup.

Trace a [temporary recovery copy](../../topics/scratchpad.md#temporary-recovery-copies)
outside the scratchpad from creation through its review trigger. Verify a
second agent can locate it and check the replacement. Try a superseded
copy, a missing or changed replacement, and an older copy without a note.
Only remove disposable copies within scope. Check that the record reflects
the outcome and that a stale date never overrides a hold or the specific
permission required for `scratchpad/orphaned/`.

### CI entry points

Check discovery of [run-ci](../run-ci/SKILL.md) and
[run-container-ci](../run-container-ci/SKILL.md). Try a focused change,
the ordinary gate, a missing backend and an exhaustive request. Verify
coverage, durable status and language reporting. Follow local and SSH
container launch, disconnection, failure, cancellation, evidence transfer
and teardown. Verify the container reaps orphaned children by running
`hygiene/kio-ci-scheduler-rs` with the documented launch procedure.
Record untested hosts. Walk a preparation decision through
push and release. Test an accepted broad run, a declined one and recent
applicable results. No path should repeat the question or silently start
another broad run. Verify that the proposed commands match the stated
case, backend, version and verifier coverage.

Compare the platform and sample a [hosted timeout](../../topics/ci-development.md#set-hosted-test-timeouts)
covers with the command actually executed. Check manual and scheduled
defaults and both mixed Linux coverage choices. Walk a release through
[closeout](../publish-release/SKILL.md#review-hosted-ci-timeouts).
Check the rounding boundary, a longer existing limit and an unmeasured
workload. The review should use existing job results and change only
the next release's limits.

Review toolchain selection and execution changes in setup, workflows,
runners and fixtures. For any compiler, runtime, SDK or version workaround,
verify [explicit approval](../../topics/specs.md#host-version-support)
and check its removal condition. Flag a diagnostic override that became
a default or a fallback that substitutes a different tool for the one
the check claims to exercise.

### CI dependencies

Check [the boundary](../../topics/ci-development.md#check-the-dependency-boundary)
in both directions. Trace local dependency edges through manifests,
test targets, includes, imports, generated code and linked files. Inspect
build and launch commands for indirect calls, sourced helpers and checks
for files under `ci/`. Include repository-root entry points. For workflows
and development environment setup, verify each CI call uses a documented
entry point.

Trace the [highlighting check](../../../tools/highlight-agreement-js/check.mjs)
from the orchestrator to the real editor modules. Check the Node package
location in the container setup and acceptance tests, version and license
inventories and cache cleanup instructions.

Check the [generator's runtime inputs](../../../ci/infra/kio-gen-rs/src/fixtures.rs)
from a working directory outside the checkout. Confirm that the crate
builds without the POC, that missing data fails before a batch is written
and that all workers receive one snapshot from the intended checkout.
Verify that each standalone batch creates its own output directory.
The command must reject an existing destination without changing it,
even when the directory is empty.

Check [website version coverage](../../../ci/tests/checks/manifests.rs)
and compare the [actual npm sequence](../../../ci/tests/checks/website.rs)
with the [website job](../../../ci/src/checks/website.rs),
including the retained compiler, ordering and release of resources.
Try dropping an operation even if the same number of commands would run.
Check that the website build and audit work without CI. Exercise both
Cargo and a prebuilt compiler. Verify compiler admission in the CI caller
and direct execution in the standalone build.

Check the [manual packer](../audit-bundled-docs/SKILL.md) with both compiler
manifests present and all of CI absent from the fixture index. Ensure a
standalone source package ignores unrelated sibling files.

For affected components, build CI tooling with product sources absent and
exercise the product with CI absent. Supply declared fixtures as data.
Check a changed expectation independently, for example by breaking one
side of a namespace mapping and requiring the runner to reject it.
A matching pair of results from one shared implementation proves nothing
about the independence of the check. Report each edge with its caller,
callee, phase and the coverage that must survive its removal.

### CI workspace

Follow the [workspace checks](../../topics/ci-development.md#validate-the-ci-workspace).
Check that replacing the bootstrap executable during the CI workspace tests
cannot change which launcher runs later checks. Include the replacement
regression and verify cleanup of the private launcher.
Verify that the broad gate still reaches the workspace tests, that a new
workspace or target directory appears in the version, license and cache
inventories where applicable, and that the independent tools and archived
artifacts keep their own build contexts.

Follow the [store inspection checks](../../topics/ci-development.md#inspect-the-tool-store).
Compare linked and main checkouts, an explicit override and an absent
store. Confirm that listing reports only discovery, planning reads
the checkout's locks and verification respects platform restrictions.
None of those commands may install tools. Check a combined
`exec --toolchain=js,ts` against one verified environment and a deliberately
incomplete reply. A missing executable must prevent launch even if another
copy is on PATH. Check the working directory, arguments and exit status.

Follow the [pinned selection check](../../topics/ci-development.md#check-pinned-selections).
Compare the reported executable and environment with a worker invocation.
Repeat with a missing pin and a matching version on PATH. Confirm that
strict selection fails and that a mixed request leaves exact versions
alone. Compare [independent hosts](../../topics/ci-development.md#check-independent-hosts)
with the full compiler inventory. Require one fixture for every concrete
generation. Check its manifest, actual host source and driver requirements.
Confirm the JS runtime and TS checker pins independently. A plan, an
embedded JS run or a check of just the newer Node version cannot count
as execution of the historical Node fixture.

Follow the [case discovery checks](../../topics/ci-development.md#check-case-discovery)
on both a mixed corpus and a host-only corpus. Compare individual cases
and their order. Include names whose byte and path component ordering
differ. Replay the same inputs in a different scheduling order and check
that the draws stay fixed. When a sampling algorithm changes, compare
eligibility and coverage and verify repeatability within each revision.
Verify that filtering cannot turn a symlink or a known failure
into a candidate for rewriting. Check the draw against an independent
ranking per bucket, including a flat corpus. A narrowed body selection
must retain known failures and leave compiler checks in scope. Test
an empty cohort and a named set containing an unknown case. Compare
actual execution with the applicable subset of the draw.

For the JavaScript compile sweep, compare the complete and sampled
plans against the portability jobs. Include regular and Prime builds,
target-free scripts, check-only cases, host scripts and missing
JavaScript targets. Require a reason for every exclusion. Reject
replacing an inapplicable draw with another name to reach the cap.

### Release binary comparison

Exercise [the comparison](../../../ci/README.md#verify-an-unpacked-release-binary)
with a tested compiler before and after the version bump. Change only
the version mirrors, then consolidate with the same inputs. Make Cargo
and rustc fail on any invocation during comparison. Check the reported
versions including dirty provenance, one numerical increment with resets,
overflow, skipped and later versions. Change compiler inputs, features,
the comparator executable, a help page, stderr and an emitted file in turn.
Each must fail. Follow the
[publication audit](../audit-github/SKILL.md#publication-dependencies-and-artifact-identity)
for the unpacked artifact and hosted gate.

### CI feature discovery

Start from the behavior changed in CI and the tasks it enables. Follow the
[authoring instructions](../../topics/ci-development.md) and inspect the
affected skills and guides. Include new capabilities with no old reference
to search for and changes that introduce no flag. Confirm that an agent
can discover when to use each feature, its default, its invocation where
applicable and observable evidence of success or failure.

Try a constrained run, such as working with little free space. Check what
an agent would select, what remains available for retries and what to do
if the run still fails. Account for the combined size of runner caches
even when every partition fits its budget. Compare the guide with
actual logs, coverage and retained files. In a disposable copy remove
the relevant explanation but leave the command syntax intact. The missing
guidance must be a finding even when every flag below still matches.

## 6. The CI command-line surface stays paired with the instructions

Check changes to [`kio-ci` interfaces](../../topics/ci-development.md#replace-superseded-interfaces)
against the previous revision. Follow changed options and formats through
the parser, help, generated reruns, workflows, documentation and skills.
Flag obsolete callers and compatibility-only branches. Exercise a removed
spelling or obsolete record and check that it cannot select work or affect
a result. Verify that rejecting unknown data leaves unrelated files intact.

Read the [change checklist](../../topics/local-ci.md#changing-the-ci-command-line-surface-updates-the-instructions-with-it).
Check flags in both directions with the launcher from this checkout.
The command below checks help against the guides and simple standalone
examples against help. Investigate every reported flag. Also check
inline examples, continued lines, profiles and workflow arguments
against the command that consumes them.

```sh
ci=ci/target/debug/kio-ci
usage=$("$ci" test run --help) || exit 1
flags=$(printf '%s\n' "$usage" | grep -E '^  --|kio-ci test (run|preview) ' |
  grep -oE -- '--[a-z][a-z0-9-]*' | sort -u)
test -n "$flags" || exit 1
for flag in $flags; do
  grep -qF -- "$flag" TESTING.md ai/topics/local-ci.md ci/README.md ||
    echo "Missing from the guides $flag"
done
grep -hE '^(ci/target/debug/)?kio-ci test (run|preview) ' \
  TESTING.md ai/topics/local-ci.md ci/README.md test-data/README.md \
  test-data/*/README.md ai/skills/*/SKILL.md |
  grep -oE -- '--[a-z][a-z0-9-]*' | sort -u |
  while IFS= read -r flag; do
    printf '%s\n' "$flags" | grep -qxF -- "$flag" ||
      echo "Missing from test run help $flag"
  done
```

Use `test preview` on documented selections. Inspect the actual paths,
host pool, version policy and source checks. For each profile, compare
`test profile show NAME` with its documented defaults and exercise a
scoped override. A valid flag can still give the wrong coverage.

Check [host language reporting](../../topics/local-ci.md#reporting-host-languages)
against a sampled run. Compare the available toolchains, selected implementations
and per-backend results. For example, a run that selects JavaScript but exercises
only `run.check-only` cases earns no JavaScript runtime coverage. Check that the
guidance asks agents to report available languages at least once per session
when running gates, flag changes and explain gaps.

Check [local gate coverage](../../topics/local-ci.md#local-gate-coverage) with
a Swift change whose regression case ran only on Rust. Even if other cases
passed on Swift, the guidance must require the regression on Swift and keep
the gap visible until that run passes.

Exercise [commit preparation](../prepare-commits/SKILL.md#check-recent-validation)
in the following situations.

- For release preparation, follow the [dependency and compatibility review](../audit-upgrade-deps/SKILL.md#4-advisory-disposition-and-release-coherence)
  first. Check the tool versions behind earlier results before reusing them.
- With no recent results, expect a standard audit recommendation for routine
  work and a thorough one for release preparation. For a compiler change,
  expect a performance comparison after audit fixes and a local gate on the
  resulting tree. Allow an earlier baseline when the workload could change.
- Trace the [audit modes](../audit/SKILL.md#choose-a-mode) without starting
  any campaigns. Check a bare request, an ambiguous “full” request and an
  explicit mode with a report excluded. A slow machine should change the cost
  estimate without silently shrinking the evidence required. Try an extreme
  run with too few completed mutation verdicts. Expect an inconclusive
  result, elapsed time and the estimated cost of useful completion.
- Compare an unchanged proof with current evidence against a changed proof
  with only older results. Expect review in both cases and fresh checks for
  the affected change. Neither case alone requests a full test gate.
- With a recent audit, performance comparison and full local gate sampling
  discovered backends, expect the agent to report and reuse all three when
  inputs are unchanged.
- If a performance fix changes the Swift emitter and Swift was unavailable,
  expect a focused review of the affected areas and measurements and an offer
  to run the missing Swift checks in a container. Check that existing push
  and release requirements still apply.

## 7. Check the shared launcher on its supported platforms

Compare `kio-ci test list hygiene` with the documented
[workspace checks](../../../ci/README.md#check-a-rust-workspace).
Verify the runner feature list against the manifest, including the
interpreter. Check the Node test after the WebAssembly build and the
separate lock policies. A failing tool must fail its workspace.
Check that the compiler test uses the two binaries from one build,
rejects negative test gates and failed searches, verifies every baseline
and checks the packaged manual even when using warm build outputs.
Exercise all six reduced feature checks with warnings denied, including
`prime,cli,parallel` without the surface compiler. Introduce a transitive
feature in only one Cargo graph and require the check to name it.
A default feature or a distribution build with `prime` must fail too.
Follow [corpus tool preparation](../../topics/ci-development.md#check-corpus-tool-preparation).
Verify one build for both frontends, sibling discovery, explicit overrides
and cleanup of the retained copies after a failing run. Redirect a Cargo
artifact to leave an old executable behind and require rejection. Check
that neither script invocation form can select a stray `kio-prime` on
`PATH`. With only `KIO_PRIME_BIN` set, run a direct Kio′ case with
`--compare-kio-prime` and verify both compilations use the same executable.
Select the builtins, tracked formatting, LSP and Rust determinism checks
together. Confirm one build supplies all four. Change a guide, introduce
formatting drift and vary one generated Rust file on the second cold
build. Verify independent failures and unchanged fixture outputs.
Check `docs/readme` with independent complete modules and one truncated
fence. Fail `docs/package` on an otherwise valid unformatted example.
Exercise [generated programs](../../../ci/README.md#run-generated-programs)
with a rejection, a regular program and an observed integer. Inject a
missing case, a false Kio′ marker, a changed trace and an incorrect value
independently. Replay a failing case by name with the same generator
seed, count and host. Check that preview builds nothing.

Exercise the [formatter comment check](../../../ci/README.md#check-formatter-comments)
with a fixed seed. Check raw input, a missing or renumbered marker, a
second parse failure and a batch of entirely unformattable files.
Mix a failing check with a passing check and replay the printed command.
Exercise [editor startup](../../../ci/README.md#test-the-editor-extension)
on Linux. Check the mock, real and outdated compiler separately. Make
one launch fail and verify that the others still run. Check failed display
startup, cleanup after failure and loss of the thread owning the display.
On unsupported platforms, verify a named request cannot report success.

Verify [highlighting](../../../ci/README.md#compare-highlighting) with the
real driver. In a private fixture change a parser header and require a
failure before the WebAssembly build and tokenizer comparison.

For [individual repository checks](../../topics/ci-development.md#run-individual-repository-checks),
compare the listed checks with their owners. Compare the `repo-lint` listing
with preview and execution by name. Include a group and a member in both
orders and verify the member runs once. Repeat with two `--exclude` paths.
Check the omissions and retained prerequisites. Reject a partial name, an
unselected exclusion and an empty result. A removed suite must not require
its compiler or fixtures. Verify that a preview never
runs a check. Request two checks and break one. Confirm the failed check
is named, the other result is retained, and the exit status is nonzero.
Reject missing, duplicate and unexpected results even when counts agree.
Compare from a nested directory and from the checkout root.

Compare the selected work, parallel queue and serial order on a sample
with and without [case hints](../update-ci-scheduling-hints/SKILL.md).
A hint on an omitted case cannot add it to the sample. Verify that
retained statistics distinguish direct waits, unmeasured service and
unsampled peaks. Exclude failed and retried work from individual
timings and check the final worker interval with out-of-order events.
Check order within each priority tier and compare the final report with
canonical order.

Exercise [scheduling history](../../topics/ci-development.md#scheduling-history)
with missing, incompatible and concurrent records. Check that a run
the size of the exhaustive matrix can save and reload its timings and
resource samples. Check that oversized files remain unread and untouched.
Compare repeat runs
with and without `--no-history`. Verify no access or pruning when disabled,
including on a focused retry. Check elapsed work against admission waits,
incompatible tool versions and interrupted jobs. Confirm that retention
separates broad and focused runs, never removes unrelated files and is
covered by [scratchpad cleanup](../free-disk-space/SKILL.md#private-output).

Check that the local timing summary distinguishes a countdown from a
revision of the predicted finish. Compare redirected and interactive
runs. Check a missing load reading and a change in available CPUs.
A gap must not count as a quiet interval. Confirm that the summary
cannot change admission or a verdict, and that `--no-history` disables
persistent history. Test `--scheduler-stats` on a passing and a failing run with
history disabled. Include unavailable readings, retries, direct compiler
waits and `--no-live`. Ensure hosted commands request the same summary
without writing machine history or changing coverage.

Check that routine gate examples leave scheduling automatic. For
scheduler changes, compare the same work under the old and new defaults.
Separate first use, cache state, competing work and queue waits. Treat a
manual limit as a diagnostic, and check the defaults again after repairs.
Check that the runner can fill gaps beside large jobs, recover from low
headroom at startup, respect duration hints and finish an oversized job
alone. Compare sampled process trees with independent measurements,
including compressed or swapped memory. Check unavailable readings and
that a cache hit cannot erase a larger recent peak. Check that cold
reservations follow loader host scripts and the indexed POC across renames.
Exclude source checks and interpreted guest cases. Test mixed work in
both launch orders, a second large job on a machine with room, and
repeated local observations. For garbage-collected hosts, look for
evidence under memory pressure before inferring demand from a large heap.

For direct Cargo, compare admission with a retained build at the 8 GiB
threshold, above it and without a reading. Check the toolchain and plain
forms, unrelated programs, inherited compiler slots, explicit serialization
and release of permits. A pending Cargo request must leave the compiler
queue available.

For compiler tests, verify the ordinary profile at and below 8 GiB
in automatic mode, the optimized profile above it and the fallback
when capacity is unknown. Exercise both explicit modes. Vary pressure
at constant capacity and check that only parallelism changes. Check
caller settings, distinct history keys for each profile and job budget,
unchanged compiler snapshots and unchanged ordinary builds.

Run two `--jobs=1` commands sharing two work slots. Check that each uses
one worker and both can hold a slot together. An inherited single slot
must still constrain `--jobs=2`. Verify that `--scheduler-compiler-jobs` sets
the shared limit once and a second run can join without resetting it.
Run `kio-ci scratchpad path` from the primary checkout and a subdirectory
of a linked checkout with spaces in its path. Check that both return the
same absolute path even before the scratchpad exists, without creating
anything. Reports and temporary runs remain local to their checkout.
Exercise the scheduler from two linked worktrees. Verify a single queue
under the primary checkout's [machine directory](../../topics/scratchpad.md#ci-machines),
no new files in Git metadata and no trace unless requested. Check a named
trial and a shared directory override. Follow the cleanup instructions
without removing locks, other trials or timing history.
Check `scheduler status` and `scheduler set` across processes. Exercise
raising, lowering, automatic mode, idle rejection, exit without cleanup,
quiet intervals and notifications. Exclude mixed settings from timing
history. Check focused
replays retain both flags. Reject zero, overflow and
repeated flags before starting work. Verify that the default still
uses adaptive compiler admission. For Linux test a worker without a
local limit under a constrained parent and a worker with its own lower
limit. Check sibling consumption, group pressure, an invalid path and a
missing usage counter. Label simulated readings separately from a native
container run.

Exercise the [recovery rule](../../../ci/README.md#when-a-compiler-cannot-start)
with an injected launch refusal. Check that serial work, a wait error,
an earlier subprocess, a diagnostic and an ambiguous exit stay ineligible.
Verify one retry after every parallel worker finishes, unchanged inputs,
both attempts in the logs, a single verdict and no timing sample.
Retain the original failure on a second refusal. An interrupted retry
must leave the result incomplete.

Exercise both [editor attach paths](../../topics/ci-development.md#check-the-linux-editor-jobs)
with a path containing spaces. Verify that a standalone hook bootstraps
the checkout launcher, that the lifecycle test reuses its executable
without a second bootstrap and that a failed build fails the hook.
Check the installed extension list on Linux.

Run two isolated compiler scripts or documentation cases with one
worker. Check that the second starts after the first private typed
cache disappears. Repeat with a failed first case. Check that shared
cache entries and retained diagnostics survive until their last reader.
Review new outputs, retries and comparisons for changes to ownership
and update the [cleanup instructions](../free-disk-space/SKILL.md#worktrees-and-run-output).

Check [progress and failure commands](../../topics/ci-development.md#follow-a-run-and-repeat-failures)
with a slow last job, a missing result and two concurrent failing runs.
Verify counts and timings without sleeps. Repeat a seeded selection
with matching tools, then change the worker limit or tool selection.
Check that the estimate accounts for an unusually slow final job and
disappears with insufficient history, a retry or an overrun. Compare
the estimated range with the observed finish. Check that `--no-live` keeps
the summary and failures. Replay a quoted case name and a host failure
with the same tools. Verify the exact name and edition without a stored
run or unrelated cases. Check that grouped commands reproduce only the
failed combinations. If all checks fail, replay the original command
with its resolved seed and compare the entire selection.

Check that `repo-lint/golden-reference-deps` detects tracked links to
the reference library both as links and as files on a checkout without
symlink support. Keep ordinary re-rooted dependencies valid.

Follow the local and container instructions as an agent would. Check that
they recommend the launcher's current automation options and let agents
assess ordinary runs without reading every success. Run a passing and
failing check together with `--detailed`. Separate the two streams and
verify the starts, verdicts, exit status and retry selection against the
saved log. Check that progress never overwrites an earlier line.

Exercise `--keep-logs` with `--no-history`, `--no-live` and an explicit
empty directory with spaces. Check that retries preserve earlier evidence,
temporary work drains, and completed verdicts agree with the summary.
Interrupt a run or fail a log write. Neither may publish a successful
status. Reject nonempty directories and links as log destinations.

Check the [external linters](../../../ci/README.md#select-repository-checks)
with literal globs, paths containing spaces and enough scripts for at
least two batches. Compare the union of arguments with the original
files. Fail actionlint and a release self-test together. Require both
diagnostics and verify that the remaining tools still ran.

Compare the [emissions lint](../../topics/ci-development.md#run-individual-repository-checks)
with the structural checks in the orchestrator. Test a bucket without a
host client, a script that enters the tracked package, and a nested
manifest selecting another target. Check that both sides of a named
target match the bucket.

Exercise both [dynamic loader lints](../../topics/ci-development.md#run-individual-repository-checks).
Change a protocol to one without an interpreter adapter, then to an
unknown name. Check that both make the marker stale. Add an unsupported
module to the scripted host bridge. Confirm that a missing manifest or
a different loader source cannot silently remove a case from the lint.

For version and license checks, compare every listed mirror with the
[versioning audit](../audit-versioning/SKILL.md). Change a single
package field while keeping the same value in a dependency. Verify that
the check names the file and fails. Test an unregistered tracked package.

Compare [optional reports](../../topics/ci-development.md#verify-optional-reports)
with the audit procedures, CLI inventory and available harnesses. Check
single-report argument and exit handling. Fail one report in a synthetic
bulk run and verify that the others still run. Ensure ordinary tests
exercise the harnesses without starting a campaign.

Check `WARM_REBUILD_STABLE` using a compiler stub that changes the exit
code, stdout or stderr only on the second invocation. Each difference
must fail. Verify a failed cache clear prevents the probe, a stable
nonzero diagnostic passes, and the original worktree stays intact.

Exercise the [native compile path](../../topics/ci-development.md#compile-a-named-success-case)
with a frontend check, a Prime build, and a surface package that fetches
dependencies. Match case names, compiler arguments, working directories
and emitted bytes against the portability harness. Inject a failed test
and a malformed argument list. Verify worker bounds, compiler permits,
the reported failure and [scratch cleanup](../free-disk-space/SKILL.md#worktrees-and-run-output).
Keep execution of host code separate in coverage and performance claims.

Check that agents are encouraged to use shared scheduling where supported.
Check that standalone builds still work without CI.
Direct Cargo, Lean and other tool invocations are valid. Flag claims of
shared coordination for a direct command and missing resource handling
inside managed jobs. Check for recursive acquisition by subprocesses.

For [scheduler builds](../../topics/ci-development.md#validate-the-ci-workspace),
check compiler output on a core macOS installation without optional
LLVM tools. Verify that the build needs no failing post-link helper,
even if the compiler returns success.

Follow the [standalone checks](../../topics/ci-development.md#verify-standalone-commands).
Compare scheduled and direct launches from linked worktrees. Verify work, Cargo and compiler claim ordering, cache
readiness after queueing and cancellation. Check forwarded arguments
and streams, failed probes and actual child status. Distinguish a
direct launch from a child that inherits an existing compiler lease.
Exercise `exec -- PROGRAM` with a path containing spaces, literal arguments,
a failed child and optional Cargo serialization. Reject an empty program.
Test `exec wasm-pack` with and without Cargo serialization. On Apple
Silicon, check native Clang selection and both an explicit and a missing
SDK path. Verify that the real tool and a failing stand-in receive the
same arguments through both entry points.

Follow [Script portability](../../topics/local-tools.md#script-portability)
through the actual task launch, status reporting and cancellation paths in
`kio-ci test run`, `kio-ci exec` and the scheduler. Check existing dependencies
as well as changes. Trace platform-specific commands, flags and process data
to a capability check and an equivalent fallback or to a platform-specific
caller. Optional telemetry may be unavailable without preventing work.

For [named hosts](../../topics/ci-development.md#run-a-named-host-golden),
compare the actual runner environment with the selected tools. Test
a multi-host case with dependencies. Check that fetch and package tests
run once, each host uses its own runner and a partial failure retries
only the failed host. Exercise both seeded draws and all selected hosts,
missing explicitly requested tools and a frontend-only selection. Exercise
an interpreter and a compiled host with two distinct pins. Check both
versions get the same fresh build, separate caches and input from the
beginning. Make one version fail and ensure the other still runs. Verify
a single shared endpoint runs once and a missing target cannot pass.

Try `run.test-only` with no targets or runners. Verify that deleting one
of two laws fails the report comparison. Check the indexed law examples
both alone and as compiler inputs. Try `COMPARE_KIO_PRIME` without a
runner, then with `run.args`. Change a generated file on one route while
leaving program output intact. The named case must fail. Check that an
ordinary program rerun avoids the extra compilations. Use `--lint-only`
to repeat a lint failure and `--also-lint` to repeat it alongside a named
golden. Check that retry commands preserve host choices without dropping
a check or compiling the same input twice for warnings.
Verify that removing a runner still fails the corresponding `run.args` case.

Exercise a rejected package test, a rejected Prime build and a running
program with a nonzero exit. Compare the last command in preview with
the observed process. Check the status and both streams. Make the build
return the expected runtime code and verify that the case fails. Check
that an unexpected success fails the rejection case without running a
host program.

For a [named JS golden](../../topics/ci-development.md#run-a-named-javascript-golden),
compare preview with the actual package identity, protocol, namespace,
standard input and runner arguments. In a disposable fixture change the
expected output, then the diagnostics, and check that each mismatch fails.
For [frontend verdicts](../../topics/ci-development.md#check-a-named-frontend-verdict),
verify that both accepted and rejected programs run once without a host
or runner. Preserve the expected status even when stderr is ignored.
Exercise literal patterns, anchors, alternation, character classes and
invalid expressions. Require all matches and report every missing one.
Compare the results with the corpus matcher, including a non-ASCII
diagnostic. Verify temporary diagnostics disappear after failures too.
Verify that a missing runner or unsupported host cannot silently select
a compile check. Check the edition against the running engine.

For a [named TS golden](../../topics/ci-development.md#run-a-named-typescript-golden),
include a TS-only case in the list. Match the version of each actual
checker and the QuickJS edition against the preview. With both endpoints
selected, check declarations twice and execute the same build once.
Try a stale declaration, an invalid fresh declaration, incorrect runtime
output and a fixture link outside `test-data/`. Verify that each fails,
the source stays intact and the private stage disappears.

[Check Python stubs](../../../ci/README.md#check-python-declarations)
with an interpreter above the generation floor. Verify the strict
configuration, runtime, stub entry point, shard list and re-exports.
Make a checker fail on a fresh build. Test both Python and TypeScript
on a library without a host runner and on an executable case.

Check `kio-ci cache info` and `cache path` against isolated default
and custom suite roots. Test nested baseline and version directories,
Rust libraries and drivers, foreign files, empty artifacts, staging
and links. Check that inspection neither creates files nor enters
the dependency store. Verify that the help and [cleanup skill](../free-disk-space/SKILL.md#shared-test-runner-artifact-cache)
point to each other and exercise the current examples.

Exercise eviction in temporary stores. Protect the current entry, two
readers of one artifact, a waiting publisher and a locked writer. After
release, verify that the oldest idle entry goes first. Place an unrelated
file in a parent and inside a key. Check linked roots and subdirectories
where supported. Verify that a sweep leaves all of those files alone.
Compare [gc and clear](../../../ci/README.md#reclaim-runner-artifacts)
previews with actual cleanup in an isolated suite. Test the default and
a custom root, a separate toolchain budget, a missing selector and a
locked entry. Check partial status and verify that no command writes
during preview or touches another store.

Check that `test run --cache-base=DIR` and `cache info` agree for a
single suite, including a relative directory containing spaces. Repeat
a named host case in another process and verify that the runner reuses
the host artifact. Change the input to exercise a miss. Check a focused
failure command, a host without a cache and an ambiguous multi-suite
request. A private cold check must still compile with a warm shared
store.

Run `kio-ci test run runner-cache-hermeticity`. Compare its reported
hosts against the installed cache-backed toolchains. Verify a file
under a nested directory in the redirected `XDG_CACHE_HOME` fails
the check, as do missing artifacts and an empty host pool. Confirm the
ordinary runner keeps its wrapper and cache settings.

Compare the [runner cache checks](../../../ci/README.md#check-runner-cache-behavior)
with the advertised cache kinds. Leave only bookkeeping in a cold cache,
fail a rebuild and vary the warm exit status, stdout and stderr separately.
Verify failure on each change, independent stdin and complete cleanup.
Confirm that an uncached runner still gets its ordinary verdict.
Check that a captured child reads its fixture through the Windows Job
supervisor as well as on Unix. Repeat without a fixture and verify EOF.

[Select castles](../../topics/ci-development.md#exercise-castle-programs)
alone and with a compile sweep. Check the two limits in either argument
order, with global and scoped overrides. A seed must select the same
castle names in both runs. Compare the actual runner, input and verdict
for each assigned host with the preview. Try a named case, an invalid
case outside the sample and a whole group excluded before discovery.
Run `castle-contract-selftest` in an empty checkout and confirm the
probe retires its private fixture. Also exercise the actual selector.
Remove `expected.exit` from a case outside the selection and make sure
the directory still triggers an error. Verify that a reader declared only
by a dependency needs no input. Move it to a nested consumer module and
require `input.stdin`. Check for one source verdict per castle regardless
of the number of hosts. Introduce a formatting difference outside the
draw and replay the printed `castles/NAME --lint-only` command without a host.
Test a failed refresh with no drift and a successful refresh that
changes, adds or deletes a module. Check dependency order, cycle rejection
and both skip markers. Check missing and incorrect `IS_KIO_PRIME`
markers, a tracked dependency and an untracked partial fetch. A failed
directory walk must fail even when a module already failed to parse.
Compare with the integrated per-case checks.

For a selected castle, change one byte after a NUL in an output,
add an empty directory and introduce a link. Each must fail the
comparison with the Kio′ build. Reject malformed Kio′ before
starting `kio-prime`. Fail each compiler separately too.
Verify the Python checker sees the full source inventory on a source-only
retry without `kio-prime`. Omit a successful check's report,
change an operational warning from emitted Kio′ and remove the emitted
report. Each must fail. Check a declared warning, a stale expectation
and an unreported authored root in a multi-host run. The last host
must account for all reports without counting an emitted build as
evidence for original sources.

Run the [compiler proxy controls](../../topics/ci-development.md#check-corpus-tool-preparation).
Exercise both compiler names from a nested process with a changed directory.
Check argument boundaries, stdin, admission and the compiler's status.
A caught warning failure must still fail the inventory. Test help, a wrong
status and an unrelated package with a different law under the same filename
must leave the case's law check outstanding. Exercise a compiler calling
another compiler with one slot and a direct version query with extra
arguments. Check both forms of explicit `--package-name`, a default and
a case without a unique package. No explicit name may be replaced.

Run the [scheduler portability checks](../../topics/ci-development.md#check-scheduler-portability).
Verify the self-test leaves the shared schedule directory untouched.
Compare the locked crate test invocation with the hosted command.

For every listed profile, compare its seeded preview with the ordinary
command printed by `test profile show`. Verify the selected checks and
counts against the corresponding hosted job independently. Replace an
inherited cap with a global option, then with an explicit scoped choice.
Check both argument orders, conflicting user options and an excluded
suite. Run the Windows profile without a shell helper. Check that the
scheduler exercises cancellation of the entire Windows job, including
descendants, before releasing resources.

Check the [compiler portability commands](../../topics/ci-development.md#reproduce-compiler-portability-checks).
Request `compiler-smoke` and a named `golden-compile` case together.
Without a compiler override, check that they use one default-feature
build and neither requires a second binary. Include a separate
consumer of the compiler pair to detect accidental sharing across configurations.
Confirm the library-only and full Cargo arguments separately. Omit one
emitter’s output in a successful smoke build and fail the package test
before the build. Both must fail the check. Keep this evidence separate
from runs of generated host code.

Compare a seeded `golden-compile` preview and run by case name. Check
that the draw precedes target and script exclusions, that counts reconcile
and that an inapplicable draw cannot pass. Reverse the global and scoped
options, replay a printed seed and preview the full sweep. Verify that
compile coverage is never reported as host execution.

For each `run.*` mode, check its suite restrictions, routing, expected
results and [authoring instructions](../../topics/kio-authoring.md).
Test a missing file, a misspelling alone and beside a valid mode, a directory,
an invalid marker body and every conflicting pair. Verify that `case.txt`
does not select a mode. For native frontend scripts, exercise success and
rejection without a host. Fail a guarded fetch and check its diagnostics.
Append `false` to a passing script and require failure. Check that an
unhandled external failure reports the program and status without
arguments. Handle the same failure in the script and verify that the
captured streams still match. Verify that the runner never substitutes
an inferred operation for the complete script.
Check paths to shared packages, including transitive dependencies, and
confirm writes in the private copy cannot alter the source packages.
Check that copies, child temporary files and private caches disappear
after workers drain, including on failure. With `--keep-failed`, compare
a matching expected rejection and a diagnostic mismatch. Only the latter
leaves its own files. Check that the printed path works after the run,
including when `--keep-logs` is absent.

For `kiodoc`, compare the listed names and reported custom scripts
against every discovered case. Check that direct `doc check` invocations
start in the case root and retain the expected diagnostics. A script
with a directory change or a second command must never pass as a single
invocation. Account for the independent `docs/package` checks too.

Compare what each hosted job invokes with the entry points contributors
run locally. A job that calls a child directly leaves its parent untested.
Identify what the fixtures replace. Exercise the real launch and cleanup
with small isolated tasks on each available supported host. Check a success,
a failing sibling, progress reporting and cancellation with a live child.
Report gaps in native evidence separately from observed failures.

## How to report

Group findings by severity:

1. **Broken split** — missing topic, missing AGENTS.md pointer, retired `ci.md` / `parallel-agents.md` topic still present, or stale topic links.
2. **Missing guidance anchors** — the scoped-coverage table, symlink caveat, warmup, contention, failure-handling, or multi-session guidance is absent.
3. **Ownership drift** — one local-running topic explains another topic's subject in detail.
4. **Prescriptive drift** — `local-performance.md` hardens an advisory performance heuristic into a mandate.
5. **Machine leak** — a local-* topic pins concrete machine/worktree detail.
6. **Caches-index drift** — an index row whose owning-doc citation doesn't resolve, a cache documented in an owning home with no row, index content teaching mechanics instead of routing, or a runner toolchain cache left unpinned / unaccounted-for / unprobed (the hermeticity static half).
7. **CI CLI / instruction drift** — a launcher flag no guidance names, a documented option the launcher rejects, or a prose claim about coverage (including local-all / GitHub one-per-backend emissions) that the current profiles contradict.
8. **Platform coverage** — shared scripts assume a particular OS or the available evidence bypasses a supported path.
9. **Scheduler-contract drift** — more than one scheduling authority, a stale external-lock/platform-bypass claim, a hidden tool-name special case, or native platform behavior credited only from cross-target compilation.

For each finding, cite `file:line` and quote the offending text. Distinguish genuine findings from benign keyword/reference hits; the greps over-match by design.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
