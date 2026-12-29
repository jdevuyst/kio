# Kio authoring in this repository

General authoring and navigation live in
[`KIO-FOR-AGENTS.md`](../../KIO-FOR-AGENTS.md), available from the installed
compiler with `kio manual cat KIO-FOR-AGENTS.md`. Start with
[`docs/README.md`](../../docs/README.md) for ordinary language and tooling
questions; specs settle precise contracts. This supplement owns only
compiler-repository obligations.

## Repository authoring boundaries

- Read [`surface-forms.md`](surface-forms.md) before introducing a surface
  form. Surface Kio becomes Lowered and then Kio'; compiler maintenance must
  preserve that phase boundary. For name resolution, imports, dispatch, or
  inference design, read [`open-world.md`](open-world.md) and state the
  open-world argument explicitly.
- Use [markers for case properties and indexes for selected examples](../../test-data/README.md#how-focused-checks-choose-examples).
  Avoid duplicating a fact that the layout or execution file already gives.
- When adding, changing or removing a marker, index or execution file, update
  [the corpus guide](../../test-data/README.md#how-kio-ci-finds-and-runs-cases)
  in the same change. Follow [the discovery checks](ci-development.md#changing-corpus-discovery)
  and the relevant suite guide. When moving a case, check its references
  and verify that it still participates in the intended checks.
- A golden is a cross-implementation language, diagnostic, or runtime case.
  Follow [`TESTING.md`](../../TESTING.md) and
  [`test-data/README.md`](../../test-data/README.md) for its execution contract.
  Choose `run.args` for a program or `run.test-only` for laws. To require
  identical files from direct compilation and compilation through Kio′,
  use `COMPARE_KIO_PRIME` alone or alongside `run.args` in a golden.
  Use `run.check-only` to assert the result of `kio check` in `workdir/`.
  That check needs a package file and looks for the package's
  modules under `src/`. Use `run.sh` to pass loose files by name.
  Use empty `run.doc-check` for just `kio doc check` at a
  documentation case root. Reserve `run.observe` for generated programs.
  Use `run.sh` when the case needs its own steps or assertions. Every emission
  requires a script. Follow the contribution template for contributed cases.
  It uses `README.md` for the explanation.
  For other cases, put the reason for the case in `case.txt` beside the execution file when
  it needs explaining. Keep routing headers, required emission metadata and
  comments about individual commands in the script. When changing modes,
  remove the old file and preserve the explanation and every assertion.
  Case-owned code treats generated host files as opaque.
  Durable generated-artifact assertions and independently authored public-host
  consumers belong under [`test-data/emissions/`](../../test-data/emissions/README.md);
  private compiler invariants belong in unit or mutation tests. Kio' remains
  inspectable when its phase artifact or dynamic-loading boundary is the subject.
- Reusable corpus abstractions follow
  [`test-data/poc/README.md` § General-purpose abstraction ownership](../../test-data/poc/README.md#general-purpose-abstraction-ownership).
  Do not introduce competing public owners or mistake materialized shared
  dependencies for the case's own subject.
  Follow the [POC purity guidance](../../test-data/poc/README.md#purity-in-reusable-libraries)
  for library code and starter dependencies.
- The public [Kio' debugging guide](../../docs/guides/debugging-with-kio-prime.md)
  owns inspection commands. Reading the backend-neutral phase artifact does not
  authorize golden-owned inspection of generated host-language files.

## Improving this guide

When authoring exposes missing knowledge, identify its proper home before
editing. Verify the claim against a spec or working example; report a compiler
defect rather than teach a workaround. Sharpen an existing pointer when the
knowledge was present but hard to find. Put ordinary language or idiom teaching
in the relevant public guide, a portable agent workflow in
`KIO-FOR-AGENTS.md`, and repository-only obligations here. Follow the owning
topic and approval gates for the destination. Surface uncertain guidance for
review, and keep every addition context-free under [`no-leak.md`](no-leak.md).

[`audit-kio-guide`](../skills/audit-kio-guide/SKILL.md) checks both authoring
files, substantive agreement with docs/specs, discoverability, and the absence
of repository-only obligations in the portable workflow.
