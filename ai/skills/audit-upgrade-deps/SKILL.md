---
name: audit-upgrade-deps
description: Verify upgrade-deps handler coverage — every dependency-manifest kind in the repo has a handler (no-orphan), every handler still resolves to a real manifest (no-dangling), and its named sources and tools exist
allowed-tools: Read, Grep, Glob, Bash
---

# upgrade-deps coverage audit

Anchor: [`upgrade-deps` § What counts as a dependency — discover, don't hard-code](../upgrade-deps/SKILL.md#what-counts-as-a-dependency--discover-dont-hard-code). That workflow discovers the repo's dependency surface from **ecosystem handlers** (Cargo → `Cargo.toml`, npm → `package.json`, mise → tracked `.mise/config*.toml [tools]`, Actions → workflow `uses:` pins) and bumps what it finds. Discovery keeps it current for new manifest *instances* automatically; what it cannot self-detect is a new manifest *kind* it has no handler for, or a handler that has gone stale. This audit pins the handler set against reality. The shape mirrors [`audit-agents-md`](../audit-agents-md/SKILL.md) §2–§3 (no-dangling + no-orphan).

## 1. No orphan — every real manifest kind is handled

Enumerate every dependency manifest in the repo and confirm its ecosystem is one `upgrade-deps` handles. An unhandled kind is a manifest whose dependencies no bump path covers — the "someone added Python and nothing watches it" finding.

```sh
git ls-files \
  | grep -iE '(^|/)(Cargo\.toml|package\.json|mise[^/]*\.toml|\.mise/config[^/]*\.toml|dist-workspace\.toml|pyproject\.toml|go\.mod|Gemfile|requirements\.txt|mix\.exs|pom\.xml|build\.gradle[^/]*)$' \
  | grep -vE '(^|/)node_modules/'
```

Also enumerate tracked files under `tools/toolchains/` and inspect handler reads
to discover delegated child/compiler manifests and exact bootstrap/checksum
owners; those requests need not use a conventional dependency-manifest filename.
The native mise overlays remain mise dependencies, while delegated compiler pins,
upstream metadata snapshots, and Rustup/mise bootstrap identities have the
delegated-toolchain handler. A manager's mise entry does not cover its child's
version. Cargo, npm, mise, delegated toolchains/bootstrap, and GitHub Actions
are handled; any other real kind needs a handler or a stated exemption.

Check `cargo-dist-version` in [`dist-workspace.toml`](../../../dist-workspace.toml)
against `aqua:axodotdev/cargo-dist` in the optional mise configuration
and lock. Trace an upgrade through `repo-lint/version-check` and the
[release workflow generator](../../../ci/infra/release-workflow.cjs).
Verify that the upgrade instructions cover regeneration, exact freshness
and the publication prerequisites.

Check the Lean and Verus release pins under `verification/` against
`.mise/config.toml` and `.mise/mise.lock`. Verify official archive digests
for both architectures on Linux and macOS. Check that core setup selects
matching tools and the Rust compiler required by Verus. Verify that the
standalone proof suite and the launcher agree on the versions.

Inspect generated native package descriptors for external build-tool
requirements that tracked-manifest discovery cannot see. Verify the
upgrade route and generated-package checks for Java's Maven compiler and JAR
plugins and Python's setuptools requirement in
`kio-rs/src/cmd/build/native_package.rs`. Distinguish an emitted lower bound
from an exact fixture pin. Report any uncovered emitted dependency.

## 2. No dangling — every handler resolves

The reverse: each ecosystem `upgrade-deps` claims to handle must still have at least one real manifest.

- Cargo → `git ls-files '*Cargo.toml'` non-empty.
- npm → at least one tracked `package.json` outside `node_modules/`.
- mise → at least one tracked `.mise/config*.toml` present with a `[tools]` table.
- Delegated toolchains/bootstrap → tracked pins/manifests under
  `tools/toolchains/` actually consumed by provisioning handlers. Confirm the
  update route covers both manager bootstrap and child/version metadata owners.
- GitHub Actions → at least one `.github/workflows/*.yml` carrying a `uses:` pin.

A handler with no surviving manifest is a **dangling finding** — the ecosystem left the repo and the handler should be retired from the skill.

## 3. References resolve

`upgrade-deps` names canonical sources and tools. Confirm each still resolves:

- The files it points at exist: `ci/src/checks/repo/manifests.rs`, `.mise/config.toml`, `.mise/config.optional.toml`, `.mise/mise.lock`, `.mise/mise.optional.lock`, [`ai/topics/local-tools.md`](../../topics/local-tools.md).
- Exact-environment overlays have their native lock files, and bootstrap/child
  manifest references resolve. The compatibility-maintenance skill owns endpoint
  refresh evidence; it must not become a second editable copy of provisioning pins
  or silently broaden `upgrade-deps`'s reason-driven policy.
- Verify [baseline coverage](../../topics/ci-development.md#baseline-coverage)
  and the bootstrap tables. Compare the per-host test installation plan
  with the selected executables and the active mise manifests and locks.
  Flag orphaned version overlays or a host witness that used a different
  compiler, runtime or SDK from the one recorded.
  Trace a latest-pin upgrade through the Rust
  catalog and exact manifests. Identify which tool each pin changes.
  Check that every open-ended baseline uses the new upper pin, while all
  lower pins and bounded upper pins retain their versions unless separately
  approved. Include environments that previously shared one pin.
- Historical compatibility endpoints remain distinct from ordinary development
  and release pins: verify that security/EOL maintenance neither silently
  replaces the tested old version nor ignores its execution exposure.
- Follow commands from a fresh shell after native mise maintenance. Check
  that Cargo and npm run under the selected toolchains and that workflow
  generation also selects the pinned `dist` helper.
- The tools it invokes are spelled correctly: `mise`, `npm` (with `npm audit`), `cargo` (with `cargo update`), and `cargo-audit audit` — the last invoked directly so a different plugin under `CARGO_HOME/bin` cannot take precedence. It is pinned as `cargo:cargo-audit` in `.mise/config.optional.toml` and installed on demand through `kio-ci toolchain install rust --helpers=cargo:cargo-audit`, not assumed as a standing core binary.
- The out-of-scope carve-out still holds: `upgrade-deps` must not touch the shared mirror inventory — that is `audit-versioning`'s domain.

## 4. Advisory disposition and release coherence

Trace [release preparation](../publish-release/SKILL.md#settle-dependency-and-tool-versions)
from both the release and [commit preparation](../prepare-commits/SKILL.md#check-recent-validation)
skills. Try a security patch to a development tool and a newer host
version that warrants only a compatibility test. Expect both decisions
and focused checks before the audit, performance comparison and agreed
gate. Verify the upgrade does not start a second release gate. Try a
late advisory and identify which earlier evidence it affects. Confirm
that ordinary commit preparation and push do not repeat upstream review.

Check the [unavailable upstream fix policy](../upgrade-deps/SKILL.md#no-compatible-upstream-fix-is-available)
and its release-skill routing together. Confirm that unavailable compatible fixes
are reported with affected versions, upstream availability evidence, distribution
scope and unresolved risk, then allow already-authorized work without a separate
exception approval. Playwright's supported Firefox build lagging a security fix
and announced-but-unreleased Node.js patches are representative cases. They must
not become silent clean results or blanket exemptions for those dependencies.

Verify that availability is rechecked for release readiness and subsequent
dependency reviews. An available fix requiring migration and an inconclusive
detector still follow their normal stop/report rules; unsupported pairings do
not count as compatible fixes. Existing release acceptance gates remain intact.

Check the [upgrade report](../upgrade-deps/SKILL.md#report) against
[installed version consumers](../free-disk-space/SKILL.md#installed-tools).
Include a baseline, a proof-only tool, a sibling checkout pin, an active
user and a superseded version with no consumers. Only the last is a
retirement candidate. Verify reporting leaves installations unchanged.

## How to report

Group findings into:

1. **Orphan ecosystems** — manifest kinds present in the repo with no `upgrade-deps` handler.
2. **Dangling handlers** — handled ecosystems with no surviving manifest.
3. **Broken references** — a source or tool named in `upgrade-deps` that no longer resolves.
4. **Disposition drift** — advisory handling or release guidance contradicts the
   upgrade policy, omits required disclosure/evidence, or misclassifies an
   available fix as unavailable.

For each finding, cite the manifest path or the `upgrade-deps` line.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md) — extend `upgrade-deps`'s handler set, retire the dead handler, or fix the stale reference, then re-run.
