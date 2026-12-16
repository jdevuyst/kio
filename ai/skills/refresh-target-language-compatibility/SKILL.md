---
name: refresh-target-language-compatibility
description: Review upstream target-language releases and refresh pinned compatibility environments and bounded witnesses for supported generation baselines, independently or during release preparation.
allowed-tools: Read, Grep, Glob, Bash, Skill, WebSearch, WebFetch
---

# Refresh target-language compatibility

Keep the generation-baseline contract and its evidence distinct from the
development toolchain. Read [generation baselines](../../../specs/backends/README.md#generation-baselines),
the affected backend spec/host-guide pairs, [testing](../../../TESTING.md), and
the native provisioning configuration before changing an endpoint.

Follow the [host version decision](../../topics/specs.md#host-version-support)
across provisioning, selection and generation. If the maintainer has
already chosen a replacement, check that the old selector is rejected
and the retired environment is gone from installation and test plans.

## Review and choose

- Verify [baseline coverage](../../topics/ci-development.md#baseline-coverage)
  against the compiler and run the CI workspace tests for the catalog.
  Inspect `kio-ci toolchain list` and `kio-ci test list baseline`. Account for one
  latest environment per implementation and the floor and optional ceiling
  of every supported baseline. Check the lower pin against the floor and
  the upper pin against the ceiling, or against the shared latest environment
  for an open-ended baseline. Verify actual executable versions and modes.
  Check the development pin in `.mise/config.toml` and `.mise/mise.lock`
  and the corresponding `.mise/config.<id>.toml` and `.mise/mise.<id>.lock`
  for each separate environment. Update the owning pins and locks together.
  Remove unused overlays when a baseline retires. If the floor and latest
  share the same pin, verify the plan installs and tests it once. Keep
  delegated manifests in sync. After changing the pins, verify the
  [configuration snapshots](../../topics/local-tools.md#toolchains-on-path-selected-execution-environments)
  for all languages in the planned checks, including unchanged endpoints.
- Run `kio-ci toolchain plan HOST --for-tests` and
  `kio-ci toolchain verify HOST --for-tests`. Record the selected executable
  and version. If the compiler uses an SDK supplied separately, identify the
  actual SDK too. On macOS inspect `SDKROOT` in the selected environment or
  `xcrun --sdk macosx --show-sdk-path` when unset. A compiler pin alone
  cannot establish that the SDK works with it. Run a real host witness.
- Check authoritative upstream stable releases, support policies, compatibility
  notes, and security advisories. A newer stable release can justify a separate
  compatibility endpoint even without an ordinary dependency-upgrade reason;
  it does not require changing the development default. Keep ordinary default
  upgrades under [upgrade-deps](../upgrade-deps/SKILL.md).
- Before proposing to add or replace a generation baseline, follow the
  candidate-version comparison, add-versus-raise analysis and whole-backend
  improvement review in
  [Revisiting host-language workarounds](../../topics/emit.md#revisiting-host-language-workarounds) and review the affected
  [host-language constraint records](../../../evidence/backend-decisions.md#host-language-constraints-and-reconsideration)
  under [Revisiting host-language workarounds](../../topics/emit.md#revisiting-host-language-workarounds).
  Check recorded reconsideration conditions against current upstream evidence,
  including capabilities that could simplify the public API or remove obsolete
  machinery. Record the outcome in that same inventory, distinguishing a
  released capability from a proposal and identifying any remaining constraint.
  A newer compiler alone neither removes a constraint nor authorizes a public
  API change; retain concrete baseline contracts until a change is approved.
- Freeze each candidate endpoint before running witnesses. Review installation
  provenance, native platform availability, and any EOL or vulnerable-tool
  exposure. Do not run a historical tool on untrusted contributions, install
  packages through its obsolete package manager, or treat local execution as a
  sandbox. If safe bounded use or the required platform is unavailable, report
  the missing evidence and obtain direction; never substitute a newer tool and
  call it proof of the old floor.
- A baseline changes only for a meaningful language, runtime, or public-API
  compatibility distinction. A new upstream patch or minor release need not
  create one. A concrete baseline retains its contract while supported; the
  current catalog has one per target, and adding or replacing one needs explicit
  authority. `latest` floats as described by the package specification.

## Establish evidence

Use [the installer](../../../ci/README.md#install-host-tools) and the
[fixed host examples](../../../ci/README.md#check-a-generation-baseline).
Compare the pins in `test preview baseline/HOST/GENERATION` with the
installation plan. Use `test run` on the same path to exercise them.
Keep these two claims separate for each affected backend/baseline:

1. Fresh output works on both the lower and upper test environments, with the documented edition, pragmas and modes.
2. The same independently authored host source still works after regeneration
   at the same concrete baseline. Preserve its source bytes and exercise its
   assertions; compilation alone is not runtime evidence.

Choose representative existing public-interface witnesses, not the entire
corpus multiplied by every endpoint. Preserve normal corpus sampling. Record
the exact native environment, artifact and host identities, the commands and
outcomes, and any missing directions. An endpoint patch proves that patch, not
every earlier patch in its release line. Only an explicit compatibility ceiling limits the supported range.

JavaScript and TypeScript ordinary runners use the Cargo-locked QuickJS engine;
changing Node does not vary that runtime evidence. Vary TypeScript only where
the checker actually runs, and use existing independent Node-host witnesses
for Node runtime evidence. Separate a witness driver's language requirements
from the generated package's floor.

## Reconcile

Update the environment mapping, native pin owners, compatibility evidence and
affected documentation together. Surface incompatibilities before publication.
Repair an implementation regression within the authorized contract; stop for
approval when a baseline, supported range, or host API must change. Do not
silently drop a retained baseline, raise its floor, or narrow an unbounded
forward-compatibility promise to the last version tested. If an upstream
release makes that promise untenable, present the concrete incompatibility and
alternatives rather than rewriting it retroactively.

Report the checked endpoints and witness directions, remaining unknowns, and
any required user decision. Release preparation must not describe incomplete
or skipped compatibility evidence as successful acceptance.
