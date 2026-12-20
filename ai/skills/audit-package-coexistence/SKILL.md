---
name: audit-package-coexistence
description: Verify package coexistence stays tested — distinct maximal-collision packages and one package built under distinct native names cover every backend, and each runner genuinely hosts two live artifacts
allowed-tools: Read, Grep, Glob, Bash
---

# Package-coexistence audit

[`specs/backends/README.md`](../../../specs/backends/README.md) § The package
facade § Coexistence governs loading two packages into one host program
with distinct names in each native scope that needs them. This complements
§ 4 Package isolation's instance-state guarantee. The executable witnesses are
[`test-data/goldens/00_success/ffi_two_packages_coexist/`](../../../test-data/goldens/00_success/ffi_two_packages_coexist/)
and
[`test-data/goldens/00_success/ffi_same_package_namespaces_coexist/`](../../../test-data/goldens/00_success/ffi_same_package_namespaces_coexist/),
both driven through the `coexist` runner protocol
([`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md)
§ The coexist protocol; the corpus contract is
[`TESTING.md`](../../../TESTING.md) § Decision tree — Multi-package
coexistence). This skill verifies neither half of the guarantee can silently
decay.

Read the three anchors above before starting. The shipping-backend set is
`specs/backends/*.md` minus the README — read it at run time; do not hardcode.

## 1. Every backend is declared

Both packages under `ffi_two_packages_coexist/workdir/` and both configured
builds under `ffi_same_package_namespaces_coexist/workdir/` must declare a
target block selecting **every** shipping backend. Headers may be bare or
backend-first pairs; compare their backend slots, not target names. Each witness's two target
sets must be identical. A backend missing from either side of either witness is
a finding (the per-backend opt-out these goldens exist to forbid); a new
backend absent from both is the `add-backend` Step-5 gap.

## 2. Each fixture preserves its distinct claim

- In `ffi_two_packages_coexist`, compare the two `workdir/pkg_*` trees. Keep
  module paths, export names, host function names and structural shapes
  identical. Check the package names and the deliberate Haskell namespace
  override separately. As described in `case.txt`, the first package takes
  the runner's preferred helper name. Verify that the driver still requests
  that namespace and the runner chooses a fresh name for its own helper.
- In `ffi_same_package_namespaces_coexist`, one manifest and one module tree
  define the source package. Two named targets per backend configure distinct
  effective native names in the scopes required by that backend and disjoint
  outputs. Confirm that the script selects both targets together and repeats
  the cached build before invoking the host. A distinct output directory or
  target label alone cannot distinguish native package dependencies.
  A difference in source, source package name, protocol, or facade shape
  turns this into another two-package test and is a finding.

## 3. Each runner's coexist arm is genuine

For each runner bin, read its `coexist` arm and confirm it hosts **two live
artifacts** for both witnesses: both instantiated through their published
factories, each behind its own host, with calls interleaved (first → second →
first) so the pinned stdout proves simultaneous liveness. For the same-package
witness, confirm the two ordered descriptors carry the same source package
name and each target's configured native names. Confirm that the host consumes
both under the documented names, using ordinary import qualification or
aliases as applicable. Report an unused artifact, reused instance, replayed
output, ignored naming input, or single-artifact execution path.
`kio-test-runner-dyn-load-prime` is exempt (documented in the runner README).

For a package-managed backend, check that a separate native client component
consumes both emitted artifacts as ordinary dependencies. Where packaging
enforces privacy, inspect the package manager's public module or entry-point
list and cite a companion test that rejects importing a private module from
a dependent component. Compiler progress can list private modules that a
client cannot import.

Record the exact native dependency declarations and imports the client uses.
A local dependency test proves local coexistence. If the contract also covers
a distributed artifact, cite a client test using that form separately. Follow
[Package namespace](../../topics/emit.md#package-namespace) for naming changes
that need evidence outside the coexistence witnesses.

## 4. Spec ↔ witness agreement

Compare the two goldens with the [coexistence contract](../../../specs/backends/README.md#coexistence).
Check that package-owned names resolve to their respective packages, including
when the same source package is built with distinct native names. Follow
the interleaved calls through both live instances. Where packages deliberately
share static support, check that both resolve the same compatible definitions
and keep their own nominal identities and runtime state. Cite companion
evidence for properties the two goldens do not exercise, and report any
coverage gap.

### Callback ownership

Check the [callback forwarding argument](../../../verification/lean/KioSurface/Backend.md#packages-and-callbacks)
against the current capture and invocation paths. Each backend needs an
independent client passing a saved callback from one instance into another.
Check the trace distinguishes the receiving method's effects from the
callback's effects, in both directions and on reuse. Include missing or
weakened coverage with the witness findings.

## How to report

Group findings into:

1. **Missing backend** — a shipping backend absent from either side of either
   witness's target declarations (§ 1).
2. **Weakened fixtures** — either the distinct packages are no longer
   maximal-collision or the same-package witness no longer builds one source
   package with distinct native names (§ 2).
3. **Fake coexist arm** — a runner arm that doesn't host two live,
   interleaved instances (§ 3).
4. **Spec/witness drift** — the Coexistence text and the golden disagree
   (§ 4).

For each finding, cite the file (build block, runner `file:line`, or spec
section) and the anchor it violates.

**Default: report only.** If invoked with a fix-it directive, follow
[`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
