---
name: audit-cli-output
description: Verify all user-facing kio CLI output meets the Rust/Elm-grade bar — diagnostics (source context, secondary labels, help, suggestions), status/REPL/doc/lsp text, and --help conformance vs specs/cli.md; ANSI styling, surface vocabulary, user-error-vs-bug separation
allowed-tools: Read, Grep, Glob, Bash
---

# CLI-output audit

AGENTS.md § About Kio commits Kio to being **developer-friendly**: "great
diagnostics, fast feedback loops, and first-class tooling are part of the
design contract, not afterthoughts." This skill checks that **all**
user-facing `kio` CLI output reaches that bar — the standard Rust and Elm
set — and that new output sites don't regress below it.

"CLI output" = everything the `kio` command writes for a human to read:
**diagnostics** (errors/warnings, § A), **general output** (status,
progress, result, REPL, `kio doc`, `kio lsp` user-facing text, § B), and
**`--help`** (§ C). It is NOT about the *backend code* `kio` emits (that is
the per-backend emitter spec, covered by `audit-spec-drift` § 7 and the
`audit-backend*` skills). This skill is the covering audit for the
developer-friendly contract line.

Read `ai/topics/specs.md`, `specs/cli.md`, and `specs/diagnostics.md` —
together the authoritative diagnostics contract this audit enforces
(`diagnostics.md` pins a diagnostic's structured content and rendered
layout; `cli.md` pins the command surface).

## A. Diagnostics (errors and warnings)

Trace a published keyword from a real failing input or warning through the terminal, the editor where applicable, and `kio explain`. Check the reported condition against its handbook article. For a selective warning, verify that ignoring it leaves independent warnings, validation rules and cached results intact. Run `kio-ci test run repo-lint/handbook-inventory` to check coverage of articles and numeric status links.

Trace suppression to the work that produces the warning. Exercise a shared analysis with one consumer enabled and with all its consumers disabled. Check firing evidence for each path. Re-enable the warnings in the same cache directory and compare diagnostics with a fresh check. A full corpus report must still contain suppressed findings from authored input. For the unchanged emitted-source round trip, check that the receiving compiler validates the artifact and reports operational warnings.

### The diagnostic rubric

A great Kio diagnostic:

1. **Names the problem in surface/language vocabulary** — not
   implementation internals, and not a foreign language's syntax. A
   notorious bug class: rendering a Kio type binder as `<B>` (C++/Rust
   angle-bracket syntax) when Kio writes `[B]` for a binder declaration
   or just `B` for a use. NUANCE: `<X>` *is* Kio syntax for an
   **existential**, so it is correct only when the binder genuinely is
   existential; for a `forall`-bound binder use `[X]`, and where the
   distinction is unknown/irrelevant use bare `X`. Grep for
   `` `<{ ``-style type-var wrapping and check each against this rule.
   Cross-ref `audit-test-strategy` § goldens hygiene and `ai/topics/repo-layout.md`:
   messages/goldens must not name kio-rs functions/modules/types.
2. **Shows the source** — the offending line(s) rendered with a caret /
   underline under the primary span.
3. **Secondary labels** point at the *other* load-bearing spans (the
   binding site, the expected-type source, the conflicting declaration),
   not just the error point.
4. **`help:`** proposes a concrete fix when one is determinable.
5. **`did you mean …?`** suggestions where a near-miss is mechanically
   detectable (typo'd name vs. nearest in scope, wrong macro, missing
   import).
6. **User error vs. bug** — a user-facing diagnostic is a structured,
   span-bearing `Error`; an internal-contract failure is a `panic!` /
   `unreachable!`, never dumped to the user as a diagnostic (AGENTS.md
   § Bugs vs. input errors).

### A1. The Error type is rich enough

Inspect `kio-rs/src/error.rs`. The `Error` type must be able to *carry* a
great message: a primary `span` + `message`, plus secondary labels
(`Vec<(Span, String)>`), `help`, `note`s, and a structured `suggestion`
(a replacement span + text). A `{ span, message }`-only variant cannot
express the rubric — flag any error category still missing the rich
fields as a structural gap (not a per-message finding).

### A2. Construction sites use the available richness

Grep every `Error::… {` / error-constructor call site
(`grep -rn 'Error::' kio-rs/src/`). For each, by phase:

- **Type / Macro errors** (`14_type_error`, `15_macro_error`) — the
  highest-value for secondary labels: does the message point at *both*
  the mismatch site *and* the expected-type / coercion source?
  For imported ordinary and host functions, check direct and straight-alias
  calls against the actual written signature, including when its nominal
  type is defined in a third module. CLI related excerpts and LSP related
  locations must use the source snapshot that supplied the requirement:
  preserve written domain spans and use an honest declaration context for
  synthetic empty domains, never caller offsets in a provider file. Keep
  argument-internal errors attached to their own constraints.
  For [macro rejections](../../../specs/diagnostics.md#macro-rejections),
  try an imported alias, a helper and a nested macro. Give the rejection
  text that looks like a compiler type error, including a second line.
  Check the named provider and quoting in CLI, REPL and LSP output.
  For full diagnostics, check the primary input and, when distinct, the
  enclosing call. Compare a written pair, a computed pair
  and a generated term with no input location. Check that `kio explain`
  distinguishes `macro-rejected` from `macro-error` (both exit `15`) and
  `type-error` (exit `14`). No source edit can rely on the author's prose.
  Compare an expansion that violates a fixed result requirement with a
  valid expansion that conflicts with the caller’s expectation. Check both
  ordinary and `impl(fills)` macros, including a result whose type depends
  on a parameter of the caller.
- **Name-resolution errors** (`13_name_resolution_error`) — the richest
  `did you mean` target: an unresolved name should suggest the nearest
  in-scope name when one is close.
- **Use / import errors** (`12_use_error`, `20_bridge_error`) — should
  name the conflicting declaration's span as a secondary label and
  suggest the fix.
- **Parse errors** (`11_parse_error`) — must not leak synthetic/wrapper
  tokens (e.g. a REPL `SyntheticWrap`'s `;`) the user never wrote.

For a type argument that cannot be inferred, read the first line alone.
Can the user tell which call or written type needs it? Check a nested
call and follow the secondary label to the parameter in the correct
file. Compare the terminal, editor and REPL presentations. A short
summary needs enough context to stand alone. Avoid repeating the same
signature when the source excerpt already shows it. Check that any
suggested syntax actually works at that site.

Report sites that *could* carry a secondary label / help / suggestion per
the rubric but don't.

For actionable diagnostics, follow
[`language-surface-tooling.md` § Actionable diagnostics and native fixes](../../topics/language-surface-tooling.md#actionable-diagnostics-and-native-fixes).
Trace the compiler's structured edit through LSP discovery and application;
classify existing fixes, missing/broken fixes, author-choice cases, and unsafe
automation. Report prose-only repair hints whose safe edit is missing, and
fixes with no application/reanalysis evidence. Do not infer an action from a
help string or require a fix for every error. A focused review states its
diagnostic families and does not claim this skill's full CLI coverage.

For recursive group parameter mismatches, compare the highlighted pair
and the proposed edit with the complete group. Exercise reordered parameters,
unrelated nominal member paths, capture and differing arities. Check the
applied result and refusal on an outdated diagnostic.

For unused-code diagnostics, check both a documented private declaration and an
unrelated declaration in the same module. Verify that a documentation note points
to a link to the warned binding in the CLI and editor, including across imports.
Compare the warnings with the safe edits offered individually and by Fix All.

### A3. Rendering shows source context

Confirm the diagnostic renderer draws the offending source line with a
caret under the primary span (and underlines under secondary labels). A
renderer that prints only `file:line:col: message` with no source
snippet is the single biggest gap from the Rust/Elm bar — flag it.

Check tabbed source with primary and secondary spans, including tabs inside
an underlined span. Verify visible alignment in plain output, separately
from the CLI header's scalar columns and LSP UTF-16 ranges. Pin a renderer's
exact display arithmetic in its implementation fixtures, not as a universal
golden contract (`specs/diagnostics.md` § Two layers).

## B. General output (status, progress, result, REPL, doc/lsp)

The same developer-friendly contract covers *non-error* output too — what
`kio build` / `kio test` / `kio fmt` / `kio doc` / the REPL / `kio lsp`
print on the happy path.

Include every `kio-ci` command family in the
[terminal and automation review](../../../ci/DESIGN.md#make-ci-useful-to-people-and-automation).
Inspect help, results and errors. Check long operations in a narrow terminal
and with each stream redirected separately. Inspect detailed logs for
missing updates, terminal controls and enough information to reproduce
failures. For commands that emit data, run the actual consumer and compare
the bytes. Check the flags used by hosted jobs and agent guidance.
When a command provides detailed logs or structured output, check that the
relevant skills direct agents to those options. Exercise the documented
invocation and verify that it exposes failures and the final status.

Compare user settings with [the implementation rules](../../topics/implementation.md#user-settings-and-storage).
Trace each key and value format to maintainer approval. Exercise `config path`
and `config show` with missing, invalid and configured files in isolation.
Compare the effective values with commands that consume them, the bundled
guide and the specification. Look for paths that bypass the shared resolver,
confuse local data with caches or ignore platform-specific overrides.

For each command with `--linger`, compare independent and shared results
on identical saved inputs, including edits, dependency failures, warnings,
selectors, stale package caches and concurrent clients. Check the proof
index for the scope of equivalence. Compare ordinary output and exit status
separately from transient progress and timing reports. For cold, reused
and failing checks, verify that timings cover only the current request and
that collecting them leaves evaluations and reuse decisions unchanged.
Verify that prompt state
survives an idle timeout and stays private. Use the [session traces](../../topics/local-performance.md)
to distinguish reuse from coincidentally equal output.

### B1. No literal markup leaking into terminal output

User-facing terminal output must be **richly formatted with ANSI styling
where a TTY supports it**, never printed with literal markup tags. Grep
`println!` / `eprintln!` / output-builder sites in `kio-rs/src/` (and the
REPL / `cmd/*` / doc renderers) for literal Markdown/markup in strings
destined for the terminal — `**bold**`, `_italic_`, `#` headers,
`[text](url)`. Markup printed verbatim solely to request formatting from a
terminal that does not interpret it is a finding: it should be ANSI
styling (bold/dim/color/underline) or plain text instead. (Distinguish:
Markdown is correct *inside* `kio doc` HTML/Markdown output and in source
doc-comments — the finding is markdown in **terminal** status/diagnostic
strings.) Respect `NO_COLOR` / non-TTY: styling degrades to plain text,
never to raw escape codes or raw markup. Backticks delimiting inline code in
diagnostic messages, help, notes, and labels are permitted plain-text delimiters
under [`specs/diagnostics.md` § Color and TTY](../../../specs/diagnostics.md#color-and-tty);
they remain when ANSI styling is stripped and are not findings by themselves.

### B2. The message sweep

Walk the user-facing print sites (`kio-rs/src/cmd/*`, `repl/`, `lsp/`
user-facing messages, top-level driver, `doc` / help text). Each should:
read in surface/user vocabulary (not impl internals); be consistent in
tone/format with its siblings; use rich formatting appropriately; and not
contain stale/placeholder wording. Report messages that read as
developer-facing debug output rather than polished user output.

Check Kio-specific vocabulary against `TERMINOLOGY.md`, especially host versus
host language and backend versus build target. Qualify ambiguous technical
nouns when the distinction matters; ordinary verb uses of "target" need no
mechanical replacement. Route meaningful missing distinctions through
[`docs.md` § Terminology](../../topics/docs.md#terminology).

Read a rendered diagnostic as someone who knows the source language.
Where two inputs look alike, check that the message explains the
distinction using the relevant declaration and the code at the error.
For instance, compare two constructors that each take one argument
but accept different kinds of arguments. Check both frontends where
applicable. A search for notation in string literals misses text
produced by a shared formatter.

### B3. REPL / doc / lsp output

The REPL inspector (`:scope`, `:doc`, `:ls`, type/normalize output),
`kio doc` terminal rendering, and `kio lsp` user-facing messages are
first-class output surfaces — hold them to B1/B2 and the
surface-vocabulary rule.

For [REPL command changes](../../topics/language-surface-tooling.md#repl-commands-and-expressions),
try a command name that is also a valid operand of a `:` prefix operator.
Check that the command keeps its meaning before and after the operator
comes into scope. Exercise the same text as an expression with `:norm`
and `:normalize`. An unknown command should give a command diagnostic.

For terminal argument hints, try a wrapped signature, a shadowed function,
a temporary import, a staged call and a tuple with ambiguous grouping.
Check the highlighted parameter, the plain display under `NO_COLOR` and
the text actually submitted after accepting a completion.

### B4. Terminal behavior and redirected streams

For changes to terminal dependencies or platform APIs in Kio’s command
layer, run `kio-ci test run hygiene/kio-repl-wasm`. The browser REPL
compiles that layer without access to a terminal.

Compare `check` with each public timing view on cold, edited, failed and reused inputs. Inspect call counts, actual evaluations, overlapping work, module waits and shared preparation. Include a checked caller with a reused import, a failed phase and an interrupted session request. Verify that an overview with no evaluations still points to both detailed views. Check that reporting leaves diagnostics, status, reuse and session lifetime intact. Exercise a long call in a narrow terminal and verify that its location and elapsed time remain visible. Keep internal debugging traces out of public reports.

Check `build --check` and `doc build --check` on matching, missing, changed
and extra files. Check format and target selection, stable path order and
status 41. Verify the outputs remain untouched, including a missing output
directory. A generation or validation failure must keep its own status.
For `doc build`, compare the default selection with explicit `--format`
requests across packages with different outputs enabled. Check omissions
and explicit `()` independently. A request that no package can satisfy
must fail before any site is written. Confirm that the output identifies
the sites written and that `git-artifacts` skips disabled formats while
named documentation checks require them.

Use the [implementation checklist](../../topics/implementation.md#cli-presentation)
for each changed command family. Record the executable, destination streams,
environment and observed exit status. Exercise the installed CLI as well as
inspecting its renderer.

- Compare a real terminal or pseudo-terminal with pipes. Redirect stdout
  and stderr separately and together. Repeat with empty and nonempty
  `NO_COLOR` and with `TERM=dumb`. Inspect a narrow window. Check readability,
  wrapping and copyable commands. Confirm a diagnostic or test result still
  carries the same information when styling is stripped.
- Check quiet success, a populated result and failure. Include control
  characters in a displayed input where the platform allows it. Check that
  terminal controls from a path or external message cannot alter the display.
- For byte-oriented output compare bytes with the source or a known-good
  consumer, including on a terminal where permitted. Cover formatted source,
  signature history, manual files, skills, archives, completions and language
  server messages where applicable. Preserve intentional terminal refusals.
- Exercise both fast and slow paths. Check that progress clears before
  warnings, normal output, errors and cancellation. A captured stream must
  contain no cursor motion, transient lines or extra success banners. In
  automated tests drive elapsed time explicitly instead of racing a timeout.
- For guided commands use the same choices interactively and in flags.
  Compare the preview and resulting files. Try closed stdin and redirected
  streams. Verify that absent input and cancellation leave the project intact.

Isolate Git discovery even when the temporary directory is inside a
checkout. Verify that the fixture owns its Git directory before
installing hooks. Run the actual pre-commit hook in the disposable
repository. Give a partially staged file opposite formatting verdicts in the
index and working copy, then reverse them. Check generated outputs with
only the staged repository ignore files in effect. Cover tracked ignored
files, a missing output tree and an explicit documentation format combined
with `git-artifacts`. Verify Git's index, working files and caches stay
unchanged. Exercise removal of one check, all checks and a conflict with
an edited hook. Compare guided changes, previews and the final status.

In an isolated package and Git store, compare the cache overview and
`info` with an independent size and age inventory. Replay the suggested
commands. Check `path` in a pipe, a joint size limit, the reported
shortfall for protected data, and identical selections in preview and
actual cleanup. Confirm a bad second selector causes no deletion and
that unrelated files and other projects' materialized sources survive.

Check `init` with and without targets, including a package inside a Git
repository. Compare the README action in the preview, wizard and actual run.
Exercise `--no-readme` and an existing README with another case or extension.
Compare guided and explicit setup with equivalent choices. Use a local Git
fixture for `--starter-deps`. Check the release tag, lock, importable modules,
preview, cancellation, changed destinations and a missing tag. No project
files or shared cache entries should appear after a preview or cancellation.
Verify `setup --defaults` leaves the README alone. Review the generated text
with [audit-readme](../audit-readme/SKILL.md).

Exercise `kio clean` in both binaries. Bare cleanup prints help and changes
nothing. Inspect the warning, previews and results for each supported
operation. Compare selection with the corresponding build, including
disabled formats, cached outputs and a misspelled name. Include an
unowned directory after a valid one and verify neither changes. Check
package and target identity, format identity, links, cache conflicts,
backup files and a second cleanup. Check the [notice](../../../kio-rs/src/output_layout/notice.txt)
with the [website audit](../audit-website/SKILL.md).

## C. `--help` structural conformance (vs `specs/cli.md`)

`kio --help` and `kio <subcommand> --help` are the user's first contact
with the tool and must be consistent with `specs/cli.md` (the contract)
and structurally complete. This is a **mechanical conformance** check
(distinct from the quality rubric in A/B): it verifies presence and
spec-agreement, not prose quality.

### C1. Enumerate subcommands

The authoritative list lives in two places that must agree:

- The binary's `manual` dispatch in `kio-rs/src/main.rs` and the dispatch
  arms of `kio_lang::run` in `kio-rs/src/lib.rs` — every
  user-facing arm (excluding `debug` and `host-shape`, the intentionally
  unadvertised internal namespaces) is a public subcommand.
- The per-subcommand `## kio <name>` headers in `specs/cli.md`.

A subcommand missing from either side is a finding.

### C2. Per-subcommand `--help` shape

For each public command and each nested command, run `--help` in every
applicable binary. Use the executable and full command path in each check.

1. **Synopsis line** — first line begins with `Usage:` and the invoked command with the
   same flag/positional shape the spec's per-subcommand header advertises.
2. **Exit-code block** — present, starts with the offline command
   `kio manual cat specs/exit-codes.md`, retains the pinned
   `KIO_DOCS_BASE_URL` web link, and enumerates
   every category code the subcommand can return (compare the spec's
   "Exit codes" subsection).
3. **Spec footer** — leads with `kio manual cat specs/cli.md` and retains
   the `KIO_DOCS_BASE_URL` web link with the GitHub-style section anchor.
4. **Usable dual routes** — bundled documentation references put the
   offline command first, omit web anchors from its file operand, and retain
   the release-appropriate web link. Both routes derive from one target;
   verify every offline operand with `kio manual cat`. Bare relative paths
   alone are insufficient. Issue trackers and dependency URLs remain web
   references, not manual commands.

For `init` and `setup`, use disposable projects in and outside an existing Git
working tree. Check the post-creation hint against both advertised commands.
Compare explicit choices with the guided defaults, including removing an
installed item and cancelling after review. A preview must describe the
actual operation, including whether only a section of a file changes. Compare
file contents before and after preview, cancellation, repetition and an edit
to a managed file. Check that scripts never wait for a prompt.

Check the live license catalog separately from offline tests. Use a disposable
project, isolated Git settings and a fresh `KIO_CACHE_HOME`. Run
`kio setup --license` and verify the list and interactive shortcut against
the visible licenses in the displayed Choose a License revision. Preview
`--license=MIT --copyright-holder "Example Ltd"`, apply it, and compare
the complete text with the source after substituting the UTC year and sample
holder. Check an existing license, offline reuse and a refresh failure.
Report a blocked network or unavailable upstream separately from a Kio
failure. Never insert a live service call into CI.

### C3. Flag / identifier agreement

For each subcommand: every flag in the spec's per-subcommand section must
appear in `--help`, and every flag in `--help` must appear in the spec.
The check is on **identifiers**, not prose (the spec describes behavior,
`--help` describes mechanics — wording diverges intentionally). The
`--no-cache` global appears in top-level `kio --help` "Options:"; it is
one-sided (per-subcommand blocks may but need not repeat it).

Compare each command's flags and child commands with the generated Bash,
Zsh and Fish completions. Try a bare flag and each accepted value for an
option with an optional argument. Check that a following positional
argument remains available. Run the help golden after adding or changing
a command, including a nested command or a link to the manual.

### C4. Top-level `kio --help` / `kio-prime --help`

Every dispatcher-accepted subcommand (excluding `debug` / `host-shape`)
appears once in a relevant command group. Confirm that optional features
and Prime restrictions match the actual binary. Check that the offline-first
documentation footer is present and the options include `--no-cache`,
`-h` / `--help` and `-V` / `--version`. Internal/debug
subcommands stay undocumented in both `--help` and `cli.md` — confirm they
did not leak.

In a build containing both compilers, try `-h` and `--help` on commands
that only the full compiler offers. Prime must reject them. Check the
suggested next steps in shared commands too. A reference to the full
compiler's manual is appropriate even in Prime.

## D. Goldens pin output quality

The `*_error` / `*_failure` golden buckets'
`expected.stderr` (or `.grep`) files should pin the *quality* of the
message, not just its category; `expected.stdout` for happy-path goldens
should pin the formatted output shape (without over-fitting incidental
wording — balance against `.grep` flexibility); and the help-text goldens
should pin the four §C2 structural elements. A bucket whose goldens only
grep the category gives no regression protection for output quality —
flag under-specified goldens.

## E. New output sites land to the bar

Run `git log --since="3 months ago" --diff-filter=A -G 'Error::|println!|eprintln!'
-- kio-rs/src/`. A newly-added error as bare `{ span, message }`, or a new
print site emitting literal markup / debug-flavored wording, is a
regression of the contract — catch these as they land, before the backlog
regrows.

## How to report

Group findings:

1. **Structural gaps** — error categories whose type can't carry the
   diagnostic rubric (missing secondary/help/note/suggestion fields).
2. **Rendering gaps** — no source-context / caret rendering.
3. **Foreign-syntax / wrong-vocabulary** — diagnostics spelling Kio
   constructs in another language's syntax (the `<B>`-for-`[B]` binder
   bug class, respecting the `<X>`-existential nuance), or naming impl
   internals.
4. **Literal-markup-in-terminal** — output printing formatting markup such
   as `**…**` verbatim instead of ANSI styling or plain text, excluding the
   diagnostic code delimiters specified in §B1.
5. **Per-site backlog** — diagnostic + general-output sites that could
   meet the rubric but don't, prioritized (type/macro/name-res first for
   diagnostics).
6. **`--help` conformance** (§C) — per subcommand: missing synopsis /
   exit-codes block / spec footer; bare `specs/` references; flags in the
   binary not in `cli.md` (or vice versa); subcommands missing a help
   block (or help blocks for undocumented subcommands); internal/debug
   subcommands that leaked into `cli.md` / `--help`.
7. **Golden gaps** — buckets whose goldens don't pin output quality.
8. **New-site regressions** — recently-added bare error / raw-markup
   output sites.

For each finding, cite the code file/line (and golden) and which rubric
point it misses.

**Default: report only.** If invoked with a fix-it directive, follow
[`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
