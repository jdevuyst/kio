---
name: audit-poc-docs-sync
description: Verify case studies stay paired with their POCs — backed, docs ⊆ POC, headline coverage, and usable library-adoption instructions
allowed-tools: Read, Grep, Glob, Bash
---

# POC ⇄ case-study sync audit

`docs/poc/<x>.md` case studies and `test-data/poc/<x>/` packages are **pairs**: each case study is a reference-grade read-through bounded by its backing package. The contract — `docs ⊆ POC`, backed, and covered — is documented in [`ai/topics/docs.md`](../../topics/docs.md) § Keeping a case study paired with its POC. This skill verifies the pair stays in sync. The POC is the ground truth, with `kio check`, `kio test`, and per-backend `main` execution covered through the POC harness under its configured case and implementation selection. A sampled run does not execute every case on every backend. The prose is derivative, so every divergence is a docs bug unless the POC itself is wrong.

Read [`ai/topics/docs.md`](../../topics/docs.md) and [`test-data/poc/README.md`](../../../test-data/poc/README.md) before starting.

## 1. Every case study has a backing POC

Each `docs/poc/<x>.md` must have a backing `test-data/poc/<x>/workdir/`. A case study with no POC is an orphan — the prose has no ground truth to be derived from.

```sh
for page in docs/poc/*.md; do
  topic=$(basename "$page" .md)
  test -d "test-data/poc/$topic/workdir" || printf 'ORPHAN case study (no test-data/poc/%s/): %s\n' "$topic" "$page"
done
```

The converse — a POC with no case study — is **not** a finding here: not every POC needs a reference-grade case study (the corpus has `list`, `vec`, `dict`, … that are covered by [`audit-corpus`](../audit-corpus/SKILL.md)'s POC library contract without a `docs/poc/` page). Only the pages that exist must each be backed.

## 2. Backing-POC link present and resolves

A case study must link to its backing package so a reader can reach the ground truth. Check that each `docs/poc/<x>.md` references `test-data/poc/<x>/` (the package root or a file under its `workdir/`), and that every `../../test-data/poc/...` and `../../specs/...` link target it names actually exists on disk.

Run the [POC inventory](../audit-corpus/poc.rs) from the repository root.
It checks backing packages and local links, then lists candidate omissions
for step 4.

```sh
(
  set -eu
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  printf 'Temporary directory: %s\n' "$work" >&2
  ci/target/debug/kio-ci exec --toolchain=rust -- rustc --edition=2024 ai/skills/audit-corpus/poc.rs -o "$work/poc"
  "$work/poc" docs
)
```

A dangling spec or POC link is a finding (the case study points a reader at content that does not exist). A dangling sibling-docs link is a finding too — a moved or deleted guide must not leave a hanging reference.

## 3. `docs ⊆ POC` — nothing documented is absent from the POC

Check each identifier the case study attributes to the POC against the
package that declares it. Look in `workdir/src/` for the library and
`workdir/demo/src/` for its demo when present. A name found only in
`deps/` or another package does not establish that the POC declares it.

The high-signal classes to verify:

- **Validated `kio` fences.** Apply the [Kiodoc example review](../../topics/docs.md#reviewing-kiodoc-markdown).
  Compare the visible program and the assembled snippet with the actual
  POC. A harness can supply a helper absent from the package or give it
  different behavior. Verify the example against the backing code and
  flag either discrepancy.
- **Named declarations in prose and `text` fences.** Locate each quoted
  function, type, macro, operator pattern and `equiv` law in the module
  the page describes. Include names inside compact type declarations.
  Distinguish a declaration from an import or a use. Illustrative names,
  type parameters and lambda bindings need no matching top-level item.
  When the prose attributes a name to the wrong package, correct the prose.
- **`equiv` laws quoted verbatim.** When a case study shows an `equiv` block in a `text` fence claiming it is the package's law, the block must match the package's source. Include fences nested in lists. Remove only the Markdown indentation before comparing. A reworded or simplified law is a `⊄` violation — it misrepresents what `kio test` actually discharges.

## 4. The POC's headline public surface is covered

A case study should walk the package's whole public API and operator DSL, not a convenient subset. A `pub` item the package exports but the case study never names is a coverage gap (a "headline omission"). Pure host-boundary scaffolding (`testapi` modules) and shared private utilities are out of scope; the check is over the package's own copyable library `pub` surface.

Review the omissions from step 2 against the source. The inventory skips
demo modules, materialized dependencies, test API scaffolding and shared
`*_util.kio` helpers. Check how each remaining name is used. A mention
in an unrelated context can hide a missing explanation.

Also inspect public entries of compact type declarations: the script matches named heads and cannot enumerate entries inside braces.

A handful of omissions of **minor helpers** is acceptable (the contract says "headline" surface): a form-builder's internal constructors (`rep_*`, `show_*`), a checked-impl helper (`*_accepts`, `*_or_raw`), or a view-tail type are plumbing, not headline. The salient surface is what a reader comes for — a package's central types and its primary combinators / macro call names. The optics case study omitting a private display helper is fine; omitting `compose_lens`, or the macro case study omitting `fit`, would be a real finding. Judge by salience, not by raw count.

## 5. No reshaped-source tells

A case study must not present POC source that has been reshaped to read more nicely than the package — adding type annotations the POC elides, splitting one polymorphic declaration into monomorphic ones, renaming for narrative flow. Compare a sampled snippet against its source-of-record in the package: a `kio` fence claiming to be "the library's `view`" must match `optics.kio`'s `view` modulo whitespace. Divergence is a finding — fix the prose, or (if the POC genuinely reads worse than it should) fix the POC, never silently let the two disagree.

## 6. Usable library adoption

For each case study presenting a reusable library, follow its adoption example
or its direct link to the library's example in the using-libraries guide. Check
the adoption contract in [`ai/topics/docs.md`](../../topics/docs.md) § Keeping a
case study paired with its POC:

- Resolve the package-manifest path against the repository and verify the
  consumer filename/alias, required host bindings, and imports against the
  actual public surface. Consumer configuration is not a library-source quote.
- Verify that the reader is told where to run `kio dep fetch` and can reach the
  explanation of locks and materialized sources. Missing setup must not be
  left for the reader to reverse-engineer from a test runner.
- Distinguish syntax validation, local package/materialization evidence, and
  an actual fetch at the published ref. Report missing or failing evidence
  accurately; do not turn a local fixture pass into a remote-fetch claim.
- For examples composing libraries, verify that their public types and host
  bindings agree. Explain whether a conditional or fallback argument is eager
  or delayed; the example must demonstrate the evaluation behavior it promises.
  Use [the corpus audit](../audit-corpus/SKILL.md#poc-4-api-surface-comprehensiveness-library-pocs)
  for runtime evidence rather than treating prose or value-only laws as proof.

## How to report

Group findings into:

1. **Orphan case study** — `docs/poc/<x>.md` with no `test-data/poc/<x>/workdir/`.
2. **Dangling link** — a spec, POC, or sibling-docs link target that does not exist.
3. **`docs ⊄ POC`** — a declaration name, signature, or `equiv` law the case study presents as the package's that is absent from or reworded relative to the package. The most severe class; cite the name and both locations.
4. **Headline omission** — a salient `pub` item the package exports that the case study never covers.
5. **Reshaped source** — a snippet that diverges from its package source-of-record.
6. **Unusable adoption instructions** — absent or incorrect dependency examples, package paths, host bindings, imports, fetch steps, or supporting links.

For each finding, cite the case study page, the backing package path, and the declaration / snippet / link involved.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md). The fix for a `docs ⊄ POC` or reshaped-source finding is almost always to correct the prose to match the POC; reshaping the POC to match the prose is forbidden unless the POC is independently wrong (a real bug, surfaced and fixed per the universal "bugs surface, never hide" rule, with the case study updated in the same change).
