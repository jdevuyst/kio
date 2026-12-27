# Repository layout

Pointer: read when navigating the repo or adding new top-level files / directories.

- [`DESIGN.md`](../../DESIGN.md) — language goals and design rationale; specifications remain the behavioral authority. The whole design is protected by AGENTS.md § Universal rules — Project design is approval-gated.
- [CI design](../../ci/DESIGN.md) — principles for selecting, running and reporting checks. The same approval rule applies. See the [CI guide](../../ci/README.md) for usage.
- `AGENTS.md` — the always-loaded entry point. Universal rules, the trigger table, and the pointer set.
- `ai/` — AI-tooling subtree. `ai/topics/` holds the topic files referenced by `AGENTS.md`'s trigger table and pointer set — agents navigate here on demand, and AGENTS.md is the complete index (no orphan topics). `ai/skills/` holds the Markdown-defined agent skills, exposed to Codex through `.agents/skills` and to Claude Code through `.claude/skills`. Both are relative symlinks to `ai/skills/`. Structural integrity of the topic-file system is enforced by [`ai/skills/audit-agents-md/SKILL.md`](../skills/audit-agents-md/SKILL.md).
- `README.md` — public entry point on GitHub. [GitHub Issues](https://github.com/jdevuyst/kio/issues) tracks proposals and open issues. `CONTRIBUTING.md` — contribution workflow, full DCO text. `TESTING.md` — testing strategy and "where does my new test go" decision tree; operational reference lives in `test-data/README.md`.
- `.github/` — CI workflows, issue/PR templates, `CODEOWNERS`. `workflows/ci.yml` runs monthly (first day at 06:00 UTC) and on `workflow_dispatch`: ordinary Linux runs use `kio-ci test run --profile=linux-ci --no-history --scheduler-stats` with a ten-case dynamic-Prime sample, with independent full-implementation and full-case manual opt-ins; macOS and Windows bootstrap `kio-ci`, install the portability set and run the `macos-ci` and `windows-ci` profiles respectively. Other workflows: `devcontainer-publish.yml` (monthly/manual accepted-image publication on GHCR), `pages.yml` (manual Pages deploy via `workflow_dispatch`), `markdown-link-check.yml` (weekly), `pr-auto-close.yml` (weekly sweep + PR events), `pr-policy-check.yml` (PR events), `contrib-run.yml` (maintainer-triggered contrib-case runner, on the `test-contrib` label), and `stale.yml` (weekly). The issue and PR templates and the three contribution workflows mirror `CONTRIBUTING.md`'s contribution policy — see `ai/topics/contributing.md` for the mirror set.
  - Release: `release.yml` is cargo-dist-generated for version-looking tags and pull-request planning. `release-credentials.yml` is a nonpublishing manual pre-tag check on trusted main and automatic release prerequisite, including exact generated workflow freshness.
  - Preparation: manual `prepare-release.yml` runs fresh native development-installer checks; its reusable release path coordinates `package-vscode.yml` (one inspected VSIX), `devcontainer-candidate.yml` (candidate-image build), `accept-container.yml` (shared native acceptance and digest-preserving promotion), the [native archive comparison](../../ci/README.md#verify-an-unpacked-release-binary), crate validation and `build-release-site.yml` (exact-source/digest website build and smoke). All release preparation must succeed before immutable GitHub publication, the point of no return.
  - Publication: `publish-release.yml` invokes `publish-crate.yml` and `publish-vscode.yml` only after binary hosting. `deploy-release-site.yml` deploys the prepared Pages artifact. Publishers retain canonical-repository and release-tag guards. See `publish-release` for readiness, immutable-artifact recovery and cleanup.
- `.devcontainer/` — the dev container source: `Dockerfile`, `devcontainer.json`, lifecycle scripts (`on-create.sh`, `update-content.sh`, `post-attach.sh`) and the helpers they call (`refresh-kio.sh` builds the binary the editor's language server runs; `find-code-cli.sh` resolves the VS Code CLI that installs the extension), `README.md`. See [`ai/topics/local-tools.md`](local-tools.md).
- `.markdownlint.json` and `.ryl.toml` configure checks in `repo-lint`.
- [`ci/`](../../ci/README.md) contains the Rust launcher, test harnesses and supporting tools.
  - `ci/bootstrap.sh` and `ci/bootstrap.ps1` build the launcher. Use `kio-ci toolchain` for installation and verification.
  - `ci/src/checks.rs` registers repository checks. `ci/src/checks/` implements checks, profiles, scheduling and results. `ci/src/checks/profile.rs` defines the jobs used by `.github/workflows/ci.yml`.
  - `ci/src/corpus/` reads case layouts. [The corpus guide](../../test-data/README.md#how-kio-ci-finds-and-runs-cases) explains discovery, execution files, markers and indexes.
  - `ci/src/reports.rs` registers opt-in analyses for mutation testing, fuzzing, generated-case coverage and normalizer reachability. Use `kio-ci report list`.
  - `ci/infra/` contains independent crates for the scheduler, test runners, generator and Kio′ syntax verifier. See the [launcher workspace](../../ci/Cargo.toml).
  - `ci/fixtures/` contains inputs to the checks themselves. Standalone test helpers live under `ci/tests/support/`.

  Use `kio-ci exec cargo` for scheduled Cargo commands and `kio-ci watch-builds`
  to keep a compiler build warm. `kio-ci test snapshots highlight-tokens`
  checks filtered token snapshots. `kio-ci test snapshots builtin-docs -u`
  updates the builtin module reference.

  `kio-ci exec package-kio` prepares the ignored offline manual before `kio-lang`
  source-crate packaging or publication, guarding tracked sources and Cargo's
  exact source inventory before admitting the fresh generated pair.
  The standard checks in `ci/src/checks.rs` and the corpus groups in
  `ci/src/checks/selection.rs` feed the default and Linux selections.
  Register new checks with their platform scope. Inspect `kio-ci test list`
  and the affected profile previews, including the narrower portability jobs.

- `specs/` — authoritative specifications; see [`ai/topics/specs.md`](specs.md) for the file-by-file list.
- [`verification/`](../../verification/README.md) — the executable Lean model and production-related Verus proofs. `verify-proofs` runs with the standard checks on Linux and macOS.
- [`evidence/`](../../evidence/README.md) — durable implementation arguments, measurements and decision rationale, organized by subject. Instructions route here rather than storing completed investigations themselves; see § Evidence records below.
- `KIO-FOR-AGENTS.md` — portable agent workflow for authoring Kio in any project, also available through `kio manual`; repository-only obligations live in [`kio-authoring.md`](kio-authoring.md).
- `docs/` — pedagogical material for Kio (tutorials, topic guides, host integration guides); see [`ai/topics/docs.md`](docs.md).
- `kio-rs/` — Rust implementation of Kio (Cargo project): compiler and CLI. Package name `kio-lang`, binaries `kio` and `kio-prime` (see [`ai/topics/implementation.md`](implementation.md)). The `fuzz/` subdirectory is a separate cargo-fuzz crate (`kio-rs-fuzz`, `publish = false`) holding the libFuzzer targets for `kio-ci report run fuzz` and has its own workspace.
- `kio-repl-wasm/` — Rust/wasm wrapper for the browser REPL inspector. Builds a `wasm-bindgen` `cdylib` over `kio-rs`'s `repl-core` feature and embeds the POC corpus for the website landing-page inspector.
- `website/` — VitePress static site. Build scripts derive docs pages from `docs/README.md` plus `kio doc build --format=html`, derive the host-language list from `specs/backends/*.md`, build the `kio-repl-wasm` bundle into VitePress public assets, and publish through the Pages workflow.
- `tools/highlight-agreement-js/` — checks compiler token snapshots and the editor highlighters against each other.
- `test-data/` — Kio source and fixtures consumed by CI: cross-implementation goldens under `test-data/goldens/`, backend-specific public-host and durable-artifact evidence under `test-data/emissions/`, highlight fixtures at `test-data/highlight-corpus/`, Kiodoc cases at `test-data/kiodoc-cases/`, adopter-grade POCs at `test-data/poc/`, composed-program castles at `test-data/castles/`, and community contributions at `test-data/contrib/`. The harness, per-case checks, orchestrators, and support crates all live under `ci/`. Strategy is in [`TESTING.md`](../../TESTING.md); operational contracts are in [`test-data/README.md`](../../test-data/README.md) and [`test-data/emissions/README.md`](../../test-data/emissions/README.md). **Goldens are language-level fixtures, not implementation tests**: case-owned code never inspects, transforms, imports, or native-compiles generated host-backend files, and comments use spec/language vocabulary rather than implementation names. A golden may hand opaque artifacts to a documented fixed runner protocol; Kio' is the specified backend-neutral phase-artifact exception. Emission cases are one-backend `HOST_INTERFACE` or `ARTIFACT_SHAPE` evidence and never substitute for cross-backend runtime coverage or private unit/mutation tests.
- `LICENSE-MIT`, `LICENSE-APACHE` — dual-licensed under MIT or Apache-2.0 at the user's option, mirroring the Rust project's convention.

## Evidence records

Keep durable implementation-specific arguments, informal proofs, measurements
and decision rationale in `evidence/`. Preserve their claim, assumptions,
examined code or version, method, controls, results and limitations, with
resolving code/test links and reproduction details where available. Mark
missing metadata or unverified conclusions explicitly; moving a record is not
revalidating it. Raw logs, transcripts and transient coordination are not this
directory's purpose. Apply the [no-leak rule](no-leak.md).

Use subject pages and a small index, not a second mechanism inventory. The
[performance inventory](implementation.md#compiler-performance-architecture)
remains the discovery route for implemented mechanisms. Topics and skills own
instructions, audit procedures and concise maintenance invariants; link them
to evidence rather than copying receipts into either layer. When an affected
assumption changes, update or mark the record superseded without presenting
historical measurements as current validation.

Evidence supports a decision; it does not authorize a contract change. Public
contracts remain in `specs/`, language meta-theory in `specs/formal/`, library
arguments with their `docs/poc/` case studies, and executable reporting
harnesses in `ci/src/reports/` and `ci/reports/`. Executable regressions stay in their test layer.

Keep `evidence/README.md` accurate when adding, moving or retiring subject pages
or changing the directory's purpose. Changes to evidence placement or its
relationship to tests must also keep this guidance and the short pointer in
[`TESTING.md` § Philosophy](../../TESTING.md#philosophy) aligned, without duplicating
the evidence inventory. [`audit-test-strategy`](../skills/audit-test-strategy/SKILL.md)
checks the index, links and placement boundary.
