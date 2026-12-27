---
name: audit-website
description: Verify website/ integrity — VitePress docs generation, wasm inspector bundle, Pages deploy wiring, host-language count sync, ignored outputs, and Kiodoc token CSS drift
allowed-tools: Read, Grep, Glob, Bash
---

# Website audit

Verify the static website contract anchored in [`ai/topics/repo-layout.md`](../../topics/repo-layout.md) (`website/` and `kio-repl-wasm/` entries), [`docs/README.md`](../../../docs/README.md) § Host integrations, [`specs/backends/README.md`](../../../specs/backends/README.md) § Backend pages, and [`README.md`](../../../README.md)'s supported-host-language count.

If `website/` is absent, report that there is nothing to audit yet.

## 1. Website presence and version mirrors

- Verify `website/package.json` and `kio-repl-wasm/Cargo.toml` exist.
- Run `kio-ci test run repo-lint/version-check`. Verify that both manifests appear in the report and that the [mirror tests](../../../ci/tests/checks/manifests.rs) reject a version change in either file.

## 2. Generated docs navigation

- Run `cd website && npm run prepare:docs`.
- Confirm `website/.vitepress/generated/nav.mjs` is derived from `docs/README.md`, not hand-maintained static config.
- Confirm every Markdown file under `docs/tutorials/`, `docs/guides/`, `docs/poc/`, and `docs/hosts/` is represented in `docs/README.md`.
- Confirm generated routes exist under `website/docs/` for the docs index; the section index routes (`tutorials/`, `guides/`, `poc/`, `hosts/`); representative guides, case studies, and host integrations.

## 3. Host-language count sync

- Derive the canonical host-language set from `specs/backends/*.md`, excluding `specs/backends/README.md`.
- Confirm `README.md` mentions the derived count and links to `docs/hosts/`.
- Confirm `website/.vitepress/generated/languages.mjs` derives the same count.
- Run the built-site smoke check on the [starter README](../../../kio-rs/src/cmd/init/package-readme.md).
  Verify its local pages and heading targets, including the host guide index.
- Compare the standalone website URL in real code and documentation
  `.kio-generated` files with the [notice](../../../kio-rs/src/output_layout/notice.txt)
  and the built site. Read the destination as a recipient without the project.
  Does it explain what Kio is and how to get started? Check that an author can
  reach the package guide’s cleanup instructions. Exercise a broken destination
  in isolation and verify that the smoke test rejects it.
- Confirm `docs/README.md` § Host integrations has one guide for every backend page, or reports an explicit exclusion.

## 4. Deploy workflow

- Read `.github/workflows/pages.yml`.
- Verify it checks out with `persist-credentials: false`, builds the website package's real `npm run build`, uploads `website/.vitepress/dist`, deploys with Pages permissions (`pages: write`, `id-token: write`), uses Pages concurrency with `cancel-in-progress: false`, and pins actions by SHA.
- State that Pages deploy is not a `kio-ci test run` job and does not need a paired `ci.yml` job.

## 5. Website E2E orchestrator

- Run the [website job test](../../../ci/tests/checks/website.rs). Verify that a failed wasm-pack probe stops the build and a failed smoke test stops browser checks.
- Use `kio-ci test preview website-e2e` to confirm registration. Follow the [job](../../../ci/src/checks/website.rs) through npm installation, examples, the WebAssembly and website build, audit, smoke and browser checks. Confirm the same output reaches the browser and history runs last.
- Check that `npm run build` works without CI. Exercise direct Cargo and a supplied `KIO_BIN` with the [documentation tests](../../../website/scripts/prepare-docs.test.mjs). Also exercise the [scheduled build](../../topics/ci-development.md#verify-standalone-commands) from `website/` and run the smoke check on its output. The CI caller schedules the example and build steps. Check the [compiler admission tests](../../../ci/tests/exec.rs) when changing the scheduled build or the Node REPL tests.
- Confirm the core mise list, Dockerfile, CI runtime libraries and INSTALL/install-dev-env setup pair the same checksum-pinned Firefox revision on supported Linux/macOS/Windows routes with its exact Playwright driver. A missing browser, sandbox failure, or unsupported runtime is a visible setup failure, never a silent skip or sandbox opt-out.
- Run `kio-ci test run website-e2e` when the local toolchain has `node`, `npm`, `cargo`, `wasm-pack`, and the managed browser. Report missing runtime evidence explicitly otherwise.
- For thorough and extreme audits, and when changing the [demo selections](../../../website/.vitepress/theme/replExamples.ts) or [their check](../../../website/scripts/check-repl-wasm.mjs), run `node scripts/check-repl-wasm.mjs --site-examples` from `website/` after a fresh build. Otherwise a standard audit can reuse existing results. The check loads each example in the built Wasm REPL and matches the selected function’s signature against the entered module’s own listing and the displayed source. When changing the check, try one-line and multiline functions in a disposable copy. Verify that both a missing function and one imported from another module fail.
- On first load and after switching examples, check that the demo visibly runs `:enter`, `:ls -v` and `:source` in order, with each command's actual output. Leave `:help` editable. Choose a function that illustrates each example and fits with its command and prompt in the default panel. Check that the module entry and listing remain reachable after scrolling.
- Exercise the browser REPL as a native multiline text box. Check selection, replacement, undo, history, multiline input and completion after non-ASCII text. Confirming or cancelling a character with an input method must leave the draft unsubmitted. Check that Escape then Tab moves focus out of the prompt and that it stays out when the panel finishes collapsing. Resize with a draft in progress. Check that highlighting follows the latest edit and the completion menu stays visible while its caret is in view. Scrolling the caret out of view should dismiss the menu.
- The smoke must exercise actual page/worker/WASM startup and keyboard input, assert a distinct rendered result plus returned prompt, and reuse state-based bounded waits with diagnostics. Readiness or echoed input alone is not the result oracle; check running negative controls when changing that oracle.
- Verify `npm run browser:history` builds its private Git fixture once and applies both static and rendered navigation checks to that output, without Rust/WASM compilation. Keep `npm run check:history-site` available for focused static iteration, not a second fixture build in the broad gate.

## 6. Ignored generated outputs

Verify `.gitignore` covers `website/node_modules/`, `website/docs/`, `website/.vitepress/cache/`, `website/.vitepress/dist/`, `website/.vitepress/generated/`, `website/.vitepress/public/wasm/`, and `kio-repl-wasm/target/`.

## 7. Kiodoc token CSS drift

- Derive expected classes from `kio-rs/src/tokens.rs` (`TokenKind::css_class`).
- Compare them with selectors in `website/.vitepress/theme/custom.css`.
- A token class emitted by Kiodoc but not styled, or a styled `kio-*` token selector that is not emitted, is a finding.

## 8. Rendered docs leak check

When built output exists under `website/.vitepress/dist`, run `cd website && npm run smoke`.

The smoke must fail on visible Kiodoc fence attributes (`{ignore}`, `{variant=...}`), unresolved intra-doc references, unrewritten `../specs` / `../test-data` links, missing local href targets or handbook fragments (including explicit anchors), missing representative docs pages, missing wasm artifacts, or representative Kio blocks without `language-kio` and `kio-*` spans.

## 9. Rendered snippets

Check that a paired snippet displays the code and author-provided output without a per-snippet Run button, as [Kiodoc](../../../specs/kiodoc.md) specifies.

## 10. Landing-page visual review

Compare the landing page and its displayed example sources with the root README
under [`ai/topics/readme.md`](../../topics/readme.md) § README and landing-page
consistency. Reuse `audit-readme`'s paired content check if already completed in
this pass; otherwise perform it here. Report contradictory shared claims, stale
examples and missing essential first-use explanations.

For landing-page changes, verify the rendered candidate was visually reviewed
by an agent or user under [`ai/topics/readme.md`](../../topics/readme.md)
§ Landing-page visual review. Inspect the review evidence for the changed
content and surrounding layout at relevant viewport sizes. Builds, smoke tests
and DOM assertions are not substitutes for this review; report missing visual
evidence explicitly. This does not require a rendered review of ordinary README
edits or authorize changing protected wording.

Use `npm run browser:capture -- --output NEW_DIRECTORY --page /kio/route.html`
for scoped desktop/narrow rendered captures through the smoke's launcher;
`--full-page` includes below-the-fold content. The same rule applies to other
visible website changes. Do not require an agent screenshot review inside CI,
or treat producing screenshots as having inspected them.

## 11. Editor marketplace links

Read `publisher` and `name` from `tools/vscode-kio/package.json`; compare
marketplace links across README/listing pages, the landing page, install
guidance and any generated installer messages. Follow
[`ai/topics/readme.md`](../../topics/readme.md) § Editor marketplace links:
verify the destinations identify the published extension, and report stale
identities or channels. When network access is unavailable, distinguish local
identity consistency from unverified live destinations. Do not silently edit
protected wording to repair a link.

## How to report

Group findings into:

1. **Broken wiring** — missing manifests, missing CI/deploy files, non-executable scripts, missing version mirrors.
2. **Drift** — docs catalogue drift, host-language count mismatch, stale generated nav/language data.
3. **Rendered output** — Kiodoc syntax leaks, dead repo-relative links, missing token spans, missing wasm artifacts.
4. **Style contract** — token CSS classes missing or stale.

For each finding, cite the file and the violated contract.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
