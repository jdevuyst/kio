---
name: audit-host-docs-snippets
description: Verify every docs/hosts page's host-language fences stay covered by the host-docs-snippets gate — no page or fence silently escapes, exemptions are documented by the check, and the per-language compile commands stay truthful
allowed-tools: Read, Grep, Glob, Bash
---

# Host-docs snippet-coverage audit

[`ai/topics/docs.md`](../../topics/docs.md) names
[`kio-ci test run host-docs-snippets`](../../../ci/src/checks/docs/guides.rs)
as the owner of host-language fence validity on `docs/hosts/<lang>.md` pages:
each page's own example package is built and every host fence receives its
documented syntax, type, or worked-host execution check
([`specs/backends/README.md`](../../../specs/backends/README.md) § The package
facade is the surface being validated). This skill is the meta-check over
that mechanical gate — it verifies the gate's *coverage* cannot silently
shrink, which the gate itself cannot notice.

Run `kio-ci test run host-docs-snippets host-docs-selftest`. For a single page,
use `host-docs-snippets/HOST`. Read the guide checks, the `ai/topics/docs.md` paragraph,
[`ai/topics/specs.md`](../../topics/specs.md) § What goes into a backend spec
item 2, and [`ai/topics/emit.md`](../../topics/emit.md) § Stable host release
and capability floor first. The page set is `docs/hosts/*.md`; the backend set
is `specs/backends/*.md` minus the README — read both at run time.

## 1. Every page is covered

Every `docs/hosts/<lang>.md` must be processed by the check (and every
shipping backend must have a page). A page the check skips entirely, or a
backend whose page is missing, is a finding. The check's own no-silent-skip
rule — a page contributing **zero** validated host fences fails the run —
must still be present in the check; its removal is a finding.

Apply the [Kiodoc example review](../../topics/docs.md#reviewing-kiodoc-markdown) to the
programs on each page. Distinguish what the automated gate covers from
what the worked examples demonstrate through the public host interface.

Check the second worked example on every host page. Its displayed Kio source
must match the shared contacts fixture. Run the displayed host code against
that package and assert both the found and missing results. For a typed
example, check that same client against the generated public declarations
with the host compiler or the documented static checker. The greeting example
and a host-language syntax check alone cannot detect an incorrect field access or a swapped sum arm.

## 2. Every fence is validated or exempt-with-reason

For each page, enumerate its host-language fences and confirm each is either
validated at its documented level or covered by an exemption **documented in the guide module** (the standing one: structural-shape illustration fences whose mint
names have no counterpart in the tiny example package compile against a
self-contained harness instead of the real artifact). An undocumented
exemption is a finding. A fence demoted to a `text`/unlabeled block, or
deleted, since the last audit — check `git log -p` for the pages — is the
evasion this audit exists to catch: flag it unless the page's prose genuinely
stopped teaching that snippet.

## 3. Compile commands stay truthful

The guide checks use the same baseline constraints and local discovery as
the host runners. Check the reported tool versions and required helpers.
Exercise static facade consumers, the JS worked host and the Python typed host against the
**current** facade shape. JS's other fences receive syntax checks; Python's
facade-importing fences receive strict Pyright checks in addition to syntax
checks, except the one complete dynamic SimpleNamespace worked host. That
fence receives syntax checking and executes with an exact greeting assertion;
it must be selected explicitly, not inferred from SimpleNamespace alone. The
complete typed-host fence also executes with an exact greeting assertion;
both selections require exactly one executable fence and fail closed if one
disappears or is renamed. Import/load fragments are not standalone
runtime examples and must not be executed indiscriminately. The gate selftest
must reject a stub-only runtime import, wrong output, and a missing typed or dynamic selection.
Python's other fences receive syntax checks only. Declaration
illustrations must receive semantic checking, not `skipLibCheck` suppression.
Summaries must distinguish these validation levels without claiming runtime
execution for compile-only paths.
If a backend's loading protocol changed (new file layout, new marker, new
factory spelling) and the check still compiles the old shape, that is a
finding even while the gate passes.

Check the guide's documented dependency and import path when it changes.
Distinguish a source-layout, classpath, or checker-path fixture from the
normal packaged or installed dependency. Credit each check for the form it
uses, and cite the external-client witness required by
[Package namespace](../../topics/emit.md#package-namespace) for affected
consumption paths.

Distinguish the backend spec's concrete ecosystem-native public language floor
from the exact repository toolchain resolution. Direct tools are declared in
mise configuration and locked where supported; an installer-managed compiler
or runtime has its delegated version pinned explicitly in that configuration
or its visible install hook. Guide checks may also find compatible tools on PATH.
Their manifest, module directive, release/language-mode flag, or checker
target must not contradict the declared floor. Every ordinary stable source
pragma, manifest/edition declaration, or language mode needed by a gating
capability is named by that floor and carried by the emitted artifact or host
build; an unstable or experiment-only opt-in is not a substitute.

For a backend admitted or explicitly re-baselined under the current policy,
verify that a real floor toolchain or a mode that truthfully enforces the floor
separately compiles the emitted artifact and the **complete** host-fence set,
including self-contained illustrations, with exactly the floor's named
non-default stable pragmas, declarations, and modes in force and no preview or
unstable experiment enabled. Passing under a newer compiler without enforcing
the declared floor and those modes is not floor evidence. If the repository
compiler has no mode that enforces both the floor's language and
standard-library surface, the separate floor lane owns that proof and the
snippet gate must not claim it for itself. For a frozen legacy floor, report a
direct contradiction between the check's emitted features or version modes
and the declared floor, but do not require a new historical floor lane absent
authority. Repository-resolution updates governed by
[`upgrade-deps`](../upgrade-deps/SKILL.md) do not silently move the public
floor.

Every actual Rust, Go, Java, Swift, or Haskell compiler invocation in the
guide checks, including package builds and self-contained illustration
harnesses, must use the scheduler’s `Work::compiler_output`. A direct
`rustc`, compiler-producing `go`, `javac`, `swiftc`, or `ghc` invocation is a
finding because it bypasses repository-wide compiler admission. Review helper
functions and newly added language branches manually; do not rely on a
syntax-only grep to prove the call graph.

## 4. Toolchain-absent behavior matches the shard model

The check skips an optional page's validation when its host toolchain is absent
(mirroring CI's implementation-shard model) while still building the Kio package.
Confirm missing always-on tools (js / ts / python / rust), including Pyright,
fail before expensive builds, and optional skips print loudly. Exercise
both the guide and its controls from a minimal setup. Preview must work.
A noninteractive run missing required tools must give the install command
before scheduling any check. Neither syntax
success nor a missing checker may be credited as facade type validation.

## How to report

Group findings into:

1. **Uncovered page / missing page** — a docs/hosts page outside the gate, a
   backend without a page, or a weakened no-silent-skip rule (§ 1).
2. **Escaped fence** — a fence neither validated nor documented as exempt by the check, or a fence demoted/deleted to dodge the gate (§ 2).
3. **Untruthful compile step** — a per-language step drifted from the real
   toolchain, facade shape, or declared public language floor, including an
   unnamed required stable source/manifest language mode or an applicable
   admission/re-baseline floor proof that omits that mode or relies only on a
   newer compiler without enforcing the floor (§ 3).
4. **Skip-model drift** — the toolchain-absent behavior diverged from the
   shard model or went silent (§ 4).

For each finding, cite the page, the fence (line range), or the check line.

**Default: report only.** If invoked with a fix-it directive, follow
[`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
