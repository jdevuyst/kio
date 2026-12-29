# Documentation

Read this topic when editing under `docs/` or [reviewing Kiodoc Markdown](#reviewing-kiodoc-markdown).

The `docs/` directory holds **pedagogical material** for Kio — tutorials, topic guides, and host integration guides built on top of `specs/`. These are derivative and reader-facing, not contracts; `specs/` and the implementation remain the source of truth.

The current layout is one cluster per kind under `docs/`: `tutorials/` for learning-oriented walkthroughs, `guides/` for topic- and task-oriented pieces, `poc/` for case studies, `hosts/` for per-host integration guides. The catalog of specific files is [`docs/README.md`](../../docs/README.md).

## Article series

When several pages serve the same recurring reader task, document their shared
conventions here or link to their existing authoring guidance. Give authors
enough direction to write the next installment: what readers come to find,
where they expect to find it, and which details depend on the subject.
Within a series, use consistent terminology, address the reader at a similar
level, and present comparable examples in a familiar way. Keep a short
convention in this topic when it suffices. Link to a dedicated guide when
authors need more examples or recurring editorial decisions explained.
Apply this to series anywhere under `docs/`, including a series within a
mixed directory. Tutorials have a chapter sequence, host guides introduce
the public API through examples, and blog posts share publication conventions
while their authors choose the structure of each story.

The [error and warning reference](../../docs/codes/README.md) serves readers
who arrive with a CLI or editor keyword or a numeric process status. In
`docs/codes/entries/<keyword>.md`, use the exact keyword as the title. Open
with a short description of what triggered it, then tell the reader what to
inspect or do. For a warning, explain the consequence when that helps the
reader decide whether to act. Include an example when it distinguishes
plausible fixes, and link to a related code or guide when it gives a useful
next step. A short entry can do this in two paragraphs.

Give each published keyword one linked article, register the problem at its
reporting site and exercise the real condition. Keep an error’s family and
numeric lookup in agreement. CI checks the catalogue against the handbook.

## Terminology

[`TERMINOLOGY.md`](../../TERMINOLOGY.md) is the priority vocabulary reference
for Kio-specific or idiosyncratic language, package, hosting and tool concepts.
Read it before introducing, renaming, removing or redefining a central
reader-facing concept. Assess whether the change needs a glossary update,
is already covered, or needs no entry; update it with the owning contract and
first learning-path explanation when affected. The glossary owns concise
meaning and routing, specifications own behavior, and `DESIGN.md` owns design
commitments. Surface conflicts rather than resolving them through glossary
edits. Changing an established term's meaning requires explicit user approval;
meaning-preserving corrections and punctuation do not.

Keep the reference useful to programmers, rather than expanding it into a
textbook or API inventory. Group related distinctions and link to their public
owners; audience-specific teaching explanations remain appropriate elsewhere.
Review coverage from the learning path and CLI workflows as well as checking
existing entries against contracts. A missing concept is a finding when it
leaves a concrete Kio-specific confusion unresolved; an accurate linked guide
alone does not make a glossary route unnecessary. Also flag redundant entries,
generic prerequisite material and peripheral implementation detail. Do not
require an entry per heading or maintain a separate term registry.

Explain Kio in terms of code the reader can write. For example, show
what `[*F]` accepts and how `F[A]` uses it. Keep formal kind notation in
the specifications. Elsewhere it can accompany a self-contained
explanation as a side note. A diagnostic should make sense without
learning a second notation. Name the relevant declaration or parameter
when known and explain the difference that matters at the reported site.

Use *macro* for a library-defined `macro` construct and *type-driven macro*
when explaining its distinctive checked-code construction. Keep this distinct
from elaboration (the compiler's surface-to-core translation) and normalization
(core reduction). The shared evaluator runs prepared macro implementations
during elaboration; do not imply that all elaboration must finish before any
normalization occurs. Reflected source arguments describe code, not its computed
runtime value.

## People and programs

Distinguish software behavior from actions a person takes. A host program
supplies capabilities and invokes package entries; its developer reads the
integration guide and configures the build. Apply the same distinction to
compilers and tools. Saying that software reads a file, checks a type or
selects a configuration value describes an actual automated mechanism;
saying that it learns a requirement from this page can hide a step its user
must perform. Name the person or describe the mechanism when that distinction
matters to understanding or completing the task. Ordinary technical shorthand
is fine when the actor and action remain clear; this is not a ban on particular
verbs or a requirement for new terminology.

## Website and offline bundle inputs

The [generated directory notice](../../kio-rs/src/output_layout/notice.txt)
travels with code and documentation. Keep it understandable to someone
who only received the output. When changing the notice, homepage, site
base, cleanup guide or its headings, check the [built-site smoke test](../../website/scripts/smoke-built-site.mjs)
and the [website audit](../skills/audit-website/SKILL.md).

`docs/`, `specs/`, and the explicit root files `KIO-FOR-AGENTS.md` and
`TERMINOLOGY.md` are also inputs
to the installed `kio manual` bundle. It preserves tracked regular files,
including non-Markdown assets and tracked files matching ignore rules, at their
original repository-relative paths and bytes. Untracked/generated ignored
files and unsupported entries are not publication inputs. Additions must be
tracked before assembling the bundle.

When adding, editing, renaming, or removing these files, consider both website
rendering and original-source offline reading: relative links, assets,
prerequisites, Kiodoc presentation, and version correspondence. Essential
authoring knowledge must not depend on an unbundled checkout path; distinguish
further-reading links from instructions needed for the page's advertised task.
Do not expand the bundle inventory or rewrite source during extraction to conceal
an offline gap. The source trees remain canonical, never hand-maintained copies.

Checkout builds regenerate their indexed per-file tar.gz payload from current
tracked sources in private build output, without a preparation step. The
crate-local `manual/index.tsv` and `manual/payload.tar.gz-concat` are generated,
Git-ignored packaging inputs, not maintained source. From the repository root,
use `ci/target/debug/kio-ci exec package-kio package --locked` or the same helper's `publish`
command with the intended Cargo flags. It regenerates those inputs before
Cargo inventories the crate and rejects dirty tracked manual sources. Cargo
classifies the explicitly included ignored outputs as dirty, so the helper
requires tracked crate files to be unchanged and authenticates Cargo's exact
source inventory as tracked regular files without symlink ancestors before
allowing that generated pair; it rejects alternate package/manifest selection.
Cargo records its genuine dirty status in source-package metadata. CI validates the actual source archive against
the canonical inventory and original bytes. Packaged crates build from that
complete snapshot without Git, sibling directories, or preparation. Build
inputs detect add/edit/rename/remove without invalidating unrelated semantic
compiler caches.

[`audit-bundled-docs`](../skills/audit-bundled-docs/SKILL.md) owns bundle,
package, freshness, offline access, and size evidence. Website checks retain
their separate rendering ownership; docs-drift reviews the offline learning
path and the portable guide's navigation into it.

The website renders blog links pinned to full commits in this repository's
`docs/` Markdown articles as static historical pages under
`/kio/history/<commit>/docs/`. Every historical page displays an explicit banner
identifying its exact tagged Kio version or untagged commit and whether its
reader content differs from, matches, or has no counterpart in current docs.
Where a counterpart exists, “View current page” links directly to the ordinary
current documentation URL, preserving the article anchor. Current pages have
no historical banner or navigation state; browser Back returns to the historical
page. A missing counterpart offers “Browse current docs” at `/kio/docs/`.
The site's Docs link also opens current documentation.
Historical navigation contains only generated articles from the same revision;
directory links without a historical README retain their pinned GitHub target.
Specifications retain their GitHub links. Historical pages are excluded from
current-document search.

Historical provenance displays a tagged version only for a `releases/v*`
tag pointing to that exact commit. This label identifies a tag, not proof of
published-release status. Untagged commits display commit provenance.
Tag labels do not replace the full-commit source identity or choose a nearby release.
When a shallow checkout lacks tag metadata, one bounded optional canonical
`ls-remote` lookup supplies exact lightweight or peeled tag identities per build.
Unavailable metadata leaves commit provenance; offline builds use local tags.
Articles have a small “View source on GitHub” footer. Historical footers use
the same label and link to the file at the full pinned commit; ordinary docs
and blog articles link to their actual source file on `main`. A subtle divider
separates the footer from the article; blog posts retain their disclosure divider
without adding a second one. Synthetic index pages with no source file omit
the footer. Historical banners contain only the version, content state, and
current-docs action. Historical sidebars list same-revision articles and reuse
the current sidebar's Reference entries, pinned to the historical commit and
omitting referenced files or directories absent from that revision.

`website/scripts/historical-docs.mjs` reads Git blobs as data and acquires only
missing referenced commits into a private object cache from the canonical
repository. Extraction is bounded to 64 revisions, 4,096 reachable articles and
128 MiB of unique blob data, with an actionable inventory error at a limit.
These are extraction limits, not Git download sizes: exact shallow acquisition
fetches a commit snapshot. Private cache refs retain those commits for reuse;
checkout refs and `FETCH_HEAD` are untouched.
It executes no historical scripts or example validation. Historical
Markdown uses an isolated inert instance of the site's Markdown engine and its
heading-ID renderer. Raw HTML is escaped, hidden comments are omitted, and
code and asset content retain their pinned bytes. Raster images are static
content-addressed assets; SVG images use inert image data URLs. Current docs
and blog-example validation remain under their existing checks.

The banner's content state compares historical reader content with actual current
Kiodoc output before history-route rewriting, ignoring presentation wrappers,
collapsing ordinary HTML prose whitespace while preserving code whitespace,
and including local image bytes. Hidden comments, fence validation attributes,
revision dates and theme changes do not alone count as content changes. Missing
current paths show the no-counterpart state; no rename is inferred. Historical article data
is imported per page rather than added to the shared current-docs bundle.

**`docs/` is a standalone introduction to Kio.** A reader who starts at `docs/README.md` and follows its recommended order should understand most of the language and its ordinary development workflow without needing the specifications, source code, tests, blog history, agent guidance, or an external explanation. “Most” includes the central concepts and tools needed for everyday Kio work; it does not require teaching every specification edge case or repeating every host-specific detail. Concepts must be introduced before later documents rely on them. The specifications remain the authority for precision and edge cases, but a link to a specification must not substitute for the explanation a learner needs.

**Internal links must set accurate expectations.** When one document under `docs/` describes another document it links to, the description, destination, and any reading order around that link must agree about what the destination contains, who it is for, and when it should be read. None of those is automatically authoritative: resolve a mismatch by making the documentation truthful and the standalone learning path coherent. When a destination's scope, audience, or prerequisites change, review every document that describes or sequences it; a changed description or sequence may instead reveal that the destination needs revision. Do not fix a mismatch merely by weakening or deleting a meaningful description: first preserve the useful coverage or routing obligation somewhere appropriate, then re-evaluate the linking document's own explanation, prerequisites, and order. Apply the obligation according to each document's role: catalogs and routing pages direct readers accurately, sequences preserve prerequisite order, and standalone pages fulfill their advertised scope. The resulting structure must not overstate coverage, omit a prerequisite, or send a reader to the wrong kind of material.

**Tutorials are read top-to-bottom by someone new and are sequenced.** State
the learner's goal and prerequisites, then build understanding or a useful task
through consecutive `## Chapter N — Title` sections starting at 1. Explain or
link prerequisites before relying on them.
Keep reference catalogues, migrations, and narrow troubleshooting in guides,
with links from the relevant learning step. Compiler regression scenarios do
not become tutorials merely by adding chapters. When consolidating a page,
preserve its useful learning obligation and update incoming routes.

**Guides are topic-organized and consumed by someone who already knows the language.** Each guide stands alone; readers come for the specific topic and leave without needing to read the others. A guide either introduces the prerequisites needed for its topic or links to the place in the learning path that does.

**Case studies (`docs/poc/<x>.md`) are reference-grade read-throughs of a single proof-of-concept package.** Each `docs/poc/<x>.md` walks [`test-data/poc/<x>/`](../../test-data/poc/) end to end: it covers the package's whole public surface, explains how the pieces fit, and quotes the package's `equiv` laws. The purpose is to be the *complete* picture of a body of Kio — the thing a topic guide isolates a slice of — and the re-home for material that is per-library semantics rather than language contract (the coercion-macro palettes' per-form rules live in [`docs/poc/macros.md`](../../docs/poc/macros.md), not in `specs/`). Two norms set case studies apart from the rest of `docs/`:

- **`docs ⊆ POC`.** A case study is **bounded by its backing package**: every type, function, rule, and law it shows must exist in `test-data/poc/<x>/` verbatim. A case study never documents behavior the POC does not exercise, and never reshapes the POC's source to read more nicely — if the POC is wrong, fix the POC (its checks and execution are covered by the POC harness under the configured case and implementation selection), not the prose. The two move together; see § Keeping a case study paired with its POC.
- **Precision over plain-English-only.** The plain-English-default rule below is **relaxed for case studies**: a case study may be as technically precise as the POC it documents, including PLT vocabulary (DNF, variance, residual normal form, initial-object law) where the POC's behavior genuinely turns on it. Case studies are read by someone who already knows the language and wants the exact contract a package commits to. Still prefer a plain-English gloss when one is as precise, and still link a load-bearing term to where it is defined.

**Audience: developers without a PLT background.** Default to plain English. Programming-language-theory jargon — "residual normal form", "β-reduction", "let-unfolding", "fn-call inlining", "partial evaluation", "discharge", "type scheme", "rank-N", "open-world monotonicity", and the like — is appropriate in `specs/`, where the audience reads the formal contract. In `docs/` it raises the floor on who can read the material without giving them an exit. Prefer the plain-English description ("the REPL simplifies as far as it can"); when a technical term is load-bearing, introduce it inline and link to wherever it's defined. The audience is someone using Kio to write a program, not someone working on the compiler.

**Write for human readers.** A page explains its subject for someone doing its
advertised task, with a clear purpose, connected explanations, and usable
examples or steps. Notes to self, AI-to-AI handoffs, unexplained shorthand, and
maintenance bookkeeping do not replace that explanation. Technical detail
belongs when the intended reader needs it; advanced guides and case studies
retain their precision and introduce terms according to their prerequisites.

**Relevance is part of altitude, not just readability.** Prose can clear the plain-English bar and still be wrong for `docs/` when it answers a question the reader never asked — the test is *why should a user care?* A host guide (`docs/hosts/<lang>.md`) is for someone embedding Kio in one language: it must not editorialize about where its backend sits among Kio's backend families, contrast it against other backends' internal machinery (erasure, brand markers, carrier walks), or narrate compiler-internal structure the reader has no referent for. What a host author needs is *what they see and do at the boundary*; where the backend sits in the taxonomy is a link to [`specs/backends/README.md`](../../specs/backends/README.md) § Language families, never editorial prose.

When a target change affects the host guide, show how a normal client
declares the dependency, imports it, and makes a call. Show where to point
the package manager and which sources to include with `output source`.
If a build tool or IDE would compile a dependency's sources again as
part of the application, show where to place the output or what to
exclude. When paths move, identify the project references to update.
Point to the backend spec for defaults, overrides, and restrictions.
For integration changes, follow [Package namespace](emit.md#package-namespace)
to test the artifact in the form shown.

**Host guides do not version or grade backends.** A shipping backend is presumed to implement the full Kio contract, so `docs/hosts/<lang>.md` carries no backend-specific version, maturity tier, “experimental” label, or “may evolve” banner. It does carry exactly one `Host API stability: evolving|stable` field immediately below the title, formatted like the backend pages and matching the corresponding backend spec, followed by an adjacent link to [`specs/backends/README.md` § Host API stability](../../specs/backends/README.md#host-api-stability). That field is compatibility policy, not a quality or conformance grade. If a concrete known caveat affects that host, state it in a top banner that matches the corresponding `specs/backends/<lang>.md` banner. Name the actual breakage and the host action it requires; a vague warning is not a caveat.

**Give an early, representative view of the host API.** Retain a minimal
integration example and include a concise structured-data example near the
start: a nominal value, a row-typed record and a sum can share one small task.
Show the Kio interface alongside the actual public host types and ordinary
construction, calling and result handling. Use the same task across host guides
while following each host's idioms. Keep the example approachable without
hiding setup or conversions essential to its workflow; validate its snippets
against generated output rather than presenting a more convenient invented API.

Explain specialized host APIs through their use. When a host author encounters
type descriptors, storage wrappers, packing/unpacking or conversion helpers,
show actual values being constructed, passed and retrieved. State which type
describes a value and which type the caller supplies; a descriptor name alone
does not teach someone how to provide a value. Include required imports and
operations, and explain the relevant storage or lifetime obligations. Give a
brief reason for the design, distinguishing a backend implementation choice
from a native language constraint. Keep advanced details beside the workflow
that needs them rather than making them prerequisites for the minimal example.

Snippets in `docs/` use **Kiodoc**: GitHub-flavored Markdown plus a small set of fence-attribute directives for runnable / validatable Kio snippets. The directive contract is specified in [`specs/kiodoc.md`](../../specs/kiodoc.md); the `kio doc` subcommand (see [`specs/cli.md`](../../specs/cli.md) § `kio doc`) validates every non-`{ignore}` `kio` fence in `docs/` on every CI run, gating merges on snippet failures.

**Examples make their relevant dependencies visible.** In tutorials, guides,
case studies, and host guides, helpers and setup essential to understanding an
example or reproducing its advertised task must be visible or directly linked,
with prerequisites introduced before use. Hidden Kiodoc harnesses may supply
incidental validation scaffolding, such as package headers or capabilities
already explained to the reader; they must not hide semantic helper definitions
or replace a missing explanation. Clearly labeled illustrative fragments may
omit unrelated setup. Individual snippets need not be standalone programs.

When an example first uses a library, show how to add it to the reader's
package or link to the exact setup steps before the example. Name the
dependency file, where to run `kio dep fetch` and the import under the chosen
local name. Explain any required host bindings. A module available through
the documentation package's `support` directories may have a different path
in a consumer. Use the consumer's spelling in the walkthrough.

`kio doc` validates only the `kio` fences. The **host-language** fences on a `docs/hosts/<lang>.md` page — the `java` / `go` / `swift` / … code a host author copies — are owned by [`kio-ci test run host-docs-snippets`](../../ci/src/checks/docs/guides.rs). For each page it materializes the page's own example package from its `{file}` / file-backed-harness fences and `kio build`s it. Static host consumers compile or type-check against the fresh facade, using only scaffolding the page shows; documented structural illustrations check against self-contained harnesses. JavaScript fences receive syntax checks, and the complete worked host executes against the fresh artifact with output and public Unit-result assertions. Haskell uses the page's Cabal project and host manifest fences to build against the library's exposed modules; its worked host executes with a greeting-output assertion and its public nominal round trip. Python fences receive syntax checks; facade-importing fences also receive strict Pyright checks against the emitted stubs, except the unique complete dynamic SimpleNamespace host, which executes with an exact greeting assertion instead. The unique complete typed-host fence also executes against the runtime with an exact greeting assertion; both selections fail closed. Stub-only type imports stay behind `TYPE_CHECKING` with postponed annotations; import/load fragments are not executed. These checks retain facade-symbol drift detection without claiming runtime coverage for compile-only snippets. Missing core tools or Pyright fail; absent optional shard toolchains produce explicit skips. Editing a `docs/hosts/` page's host snippets, or the facade an emitter emits, puts that check on the hook; each page's `kio` fences must therefore also assemble into one buildable package (a `{file}` support set plus a file-backed-harness `main`, not `{ignore}`).

Do **not** use `{ignore}` as the default for examples that are inconvenient to set up. A `kio` fence should normally be validated, and `{ignore}` should appear only in rare circumstances. Before ignoring a `kio` fence, prefer a hidden or visible harness, a document-scoped `{file}` fence with a file-backed harness when the snippet needs neighboring files, `variant=KIND`, `check_exit_code=N` for negative examples whose expected failure is stable, and snippet placeholder substitution (`placeholder={"...":"valid_replacement()"}`) when the visible example needs display-only syntax but a nearby valid replacement can still check the surrounding code. If an example is only a grammar shape or pseudocode, use prose, a table, inline code, or a non-Kio fence such as `text` instead of a skipped Kio fence. `{ignore}` is appropriate only for true fragments, clearly labeled negative examples where validating the failure would obscure the point, or snippets that still cannot be made meaningful under Kiodoc; `variant=KIND ignore` is acceptable for skipped file-kind fragments.

**Keep `docs/` consistent with `specs/` and the implementation.** When a change in behavior is described in `docs/`, update the affected docs in the same change. `specs/` and the implementation are the source of truth; if `docs/` and `specs/` diverge, `docs/` is the bug. `docs/` may lag in *coverage* but never in *correctness*.

**Public docs outside the blog link only public material.** Outside `docs/blog/*.md`, `docs/` must not send readers into repository-maintenance instructions (`AGENTS.md`, `ai/topics/`, `ai/skills/`). If a concept is useful to users, link to `specs/`, `docs/`, `README.md`, `TESTING.md`, or `CONTRIBUTING.md`. The public portable `KIO-FOR-AGENTS.md` workflow is also an appropriate destination for agent-assisted authoring; repository-only agent guidance is not.

## Reviewing Kiodoc Markdown

Apply this procedure to the examples in any Kiodoc Markdown document under
review or audit, including pages outside `docs/`. Blog posts follow the same
procedure plus the [publication rules](#blog-posts). Respect the scope and
editing limits of the review.

### Reproduce the examples

For each example, compare three sources of evidence. Include host code,
commands, transcripts and examples Kiodoc skips. Follow examples that
build on each other in order.

1. **Reader.** Identify what the prose and visible code promise. Follow
   linked prerequisites and earlier steps. Try the instructions as written.
   Keep the visible code unchanged. For a fragment, add only the context a
   reader could reasonably infer. Record any setup you supplied.
2. **Kiodoc.** Run `kio doc check` and `kio doc fmt --check` in the owning
   package, selecting the document or using the package results that cover
   it. Independently reconstruct the input described by the
   [directives](../../specs/kiodoc.md). Account for hidden and visible
   harnesses, package and support files, substitutions, accumulation order,
   file variants, skips and declared outcomes. Include annotations and
   output fences hidden from readers.
3. **Observed behavior.** Assemble and exercise the program. Use the
   documented inputs and choose a case that tests what the example teaches.
   Record the actual result, output, diagnostics and exit status as applicable.
   Exercise both reconstructions when a difference could affect the result.
   One run suffices for the same program, inputs and environment.

Compare the visible account with the Kiodoc instructions, then compare
each independently with what happened. Check claims made in only one
place too. Two matching descriptions can both be wrong. Routine hidden
setup is fine. Flag a missing prerequisite that blocks the visible steps,
a substitution that changes the behavior being taught or a harness that
bypasses it.

For a hosted program, build for the stated target or choose a suitable one
if unspecified. Supply the required capabilities and call the exposed entry
through the public host interface. Derive host behavior from the documented
interface, independent of the answer under test. Replay REPL queries in the
REPL. Check deliberate failures for the stated reason. Use a disposable
directory for reconstructions and clean it up on success, failure or
interruption.

Kiodoc can typecheck an `equiv` declaration without comparing its arms.
Run `kio test` to verify the comparison. Look for the expected `pass` or
`fail` line for that law and module. Exit status alone can mislead.
A different law can fail, and `no equiv blocks found` exits successfully.
If the example should fail before comparison, verify the diagnostic.

Reconstruct complete modules, including any `mod` header supplied by a
harness. For a module that starts with `mod pair;`, choose the setup
that matches the example.

- Without a package file, save it as `pair.kio` and run `kio test pair.kio`.
  List all the files the example needs, including modules it imports.
  `kio check` accepts the same file list.
- In a package, save it as `src/pair.kio` and run `kio test` at the package
  root. A module beside the package file is outside the source directory.
  `kio doc check` also skips its doc comments.

### Compare expected output

Capture the program’s stdout and stderr separately. Apply the [Kiodoc output matching
rule](../../specs/kiodoc.md#output-matching) to each stream with an
expectation. Compare the original fence contents and the captured text
line by line. For example, a program that prints `55` without a newline
matches a fence showing `55`.

Use the original Markdown. The snippet parser removes one LF, which can
leave a CR behind or make one blank line look like an empty fence.
Shell command substitution also loses trailing newlines. Capture each
stream in a file. If the prose promises exact bytes or a final newline,
check that claim separately against the capture.

### Verify documented exit codes

Check each stated exit code, including those in prose, transcripts and
fence attributes. Capture the status of the command or process in question.

- For `check_exit_code=N`, verify the underlying compiler or parser result.
  For example, `kio doc check` can exit 0 when the example correctly fails
  type checking with exit 14.
- For `run_exit_code=N`, run the program and verify its host process's exit
  status. Confirm that the example ran and produced that status for the
  intended reason. A build or launch failure can produce the same number.

If a snippet declares `run_exit_code=7` and the host exits with 6, report
the mismatch even if the prose agrees with the annotation or says nothing
about exit status.

### Report the comparison

For each example, report the visible claim, what Kiodoc specifies and what
you observed. Identify extra setup and distinguish observations from
inferences. If a result cannot be verified, explain what you tried, the
obstacle and what the code alone establishes. Keep gaps visible even when
all mechanical checks pass.

### Suggest useful Kiodoc annotations

Consider annotations even when an example passes. Show the exact fence
headers, preserve existing attributes and explain the benefit. Improvements
to valid examples are optional.

- For printed output, suggest pairing `kio {stdout}` with `text {stdout}`.
  With a harness the first header might be `kio {@main stdout}`. Use
  `stderr` for corresponding error output. Follow the
  [pairing rules](../../specs/kiodoc.md#pairing-rules). Kiodoc checks the
  pairing. Verify the displayed result separately.
- If showing output would help, propose the observed output and both
  headers together. Leave unrelated text and REPL transcripts alone.
- For a deliberate type error, suggest `check_exit_code=N` with the
  observed code. For a fragment that could be checked with a harness,
  suggest the missing context.

Try proposed annotations in a disposable copy with `kio doc check` and
`kio doc fmt --check`. Report any limits on testing the proposal.

## Blog posts

Use [`review-blog-post`](../skills/review-blog-post/SKILL.md) before DCO sign-off
of new or edited posts, and [`publish-website`](../skills/publish-website/SKILL.md)
to coordinate publication checks, an authorized push and standalone Pages
deployment. Review success must cover the final post contents, not an earlier
draft; a website update does not require a Kio release.

**Blog post bodies are the authorial exception.** The no-leak rule does not apply to hand-written `docs/blog/*.md` bodies, and a post may link to any tracked repository path, including agent guidance. A GitHub link to a repository file or directory must pin the target with a full commit object ID (`blob/<commit>/…` or `tree/<commit>/…`), never a branch or tag such as `main`. Blog post edits remain approval-gated by `AGENTS.md`.

Before signing off a new or edited post, verify every link. Ordinary repository
file and directory links must pin the exact commit of a published release;
retain the full commit URL, with the release version as readable context.
Links whose subject is a commit, diff, issue or pull request are not file links.
A local release tag alone does not prove publication. This sign-off requirement
does not mandate retroactive edits to unchanged posts. The review records link
destinations, anchors and publication evidence; unavailable checks remain
unresolved, not successful. See `review-blog-post` for the verification procedure.
For a moving-ref content link, the reviewer offers the exact full-commit link
from the latest published tagged release, names that version, and warns when
the linked content has changed since then. Replacement still needs exact-text
approval and renewed affected review.

**Existing posts retain their communicated meaning.** Meaningful changes to a
published post require a dated, italic notice beginning `Edit:` and briefly
describing the change. Place it at the end of the post body, before any standard
footer or disclosure. This includes terminology updates and changes to reflect
newer Kio versions, even small code or API updates that preserve an example's
purpose. Routine spelling, grammar and formatting corrections may remain
unannounced only when they preserve meaning and do not update the post's account
of Kio. Formatting changes are substantive when the post describes those
formatting principles. Judge the nature of the change, not its line count.
Related changes may share one succinct notice. Before a revision is published,
consolidate its notices rather than accumulating a date for every local edit.
After publication, retain accurate timing and any material correction when
combining notices; do not backdate new substance. Publication means making the
revised post public, including website publication independently of a Kio
release or DCO sign-off.
The notice does not erase historical claims or replace an explicit
correction when one is needed. Every post or hidden-harness edit, including
the notice, still needs exact-text approval; this classification grants no
blanket editing authority. Preserve the author's voice and hand-written body,
review the final contents before DCO sign-off, and keep each post's publication
commit separate. `review-blog-post` and `review-commits` check proposed changes;
`audit-blog-history` checks available intra-post history as well as the sequence
of posts.

**Blog source uses straight quotation marks and apostrophes.** Use ASCII `"`
and `'` rather than curly quotation marks or apostrophes (U+2018–U+2019,
U+201C–U+201D). This is a quotation-mark convention, not a ban on Unicode text
or other punctuation. `kio-ci test run repo-lint/blog-lint` checks the post source.
Reviewers report violations and propose corrections without editing the
protected post. If a
quoted source or code example intentionally needs those characters, surface
that conflict for an author decision rather than silently rewriting it.

**Blog examples use current Kio.** The docs package's recursive Kiodoc CI checks
include blog pages. Their examples must meet their declared snippet expectations
with the current compiler, even when the surrounding prose discusses history.
Use [`review-blog-post`](../skills/review-blog-post/SKILL.md) for the
post's mechanical checks and the [shared example review](#reviewing-kiodoc-markdown)
for every example. Report concrete fixes to the author.
Hidden harnesses may supply genuine omitted context, but remain protected post
content; visible code stays hand-written. A CI failure does not authorize editing
either, ignoring the example, or preserving language compatibility by default.
Bring a language/post conflict and its alternatives to the maintainer for a
decision instead of silently changing the post or adding a compatibility shim.

**Blog posts form a chronological communication record.** Read them oldest to newest. A checkable factual claim about Kio remains active unless it is explicitly scoped to a date or release, or a later post clearly retracts, corrects, or supersedes it. A newer conflicting statement does not silently replace the earlier communication; without an explicit acknowledgement it is a contradiction. Dated and release-scoped claims are judged against that historical state, while unqualified and timeless claims must remain true of the current repository. Personal opinion, rhetoric, hopes, plans, and predictions are not factual claims merely because later events differ. [`audit-blog-history`](../skills/audit-blog-history/SKILL.md) maintains this claim-and-retraction ledger across the complete post sequence.

## Backend-independent tutorials and guides

**`docs/tutorials/` and `docs/guides/` are backend-agnostic.** They describe the language and its surface forms — what a Kio program *means*, not how a particular backend lowers it. Backend-specific material (per-backend struct emission, runtime adapter shape, language-version floor, FFI value layout, name mangling) is the wrong fit for these directories. Where it belongs depends on audience: contract-level surface for host authors goes in [`specs/backends/<lang>.md`](../../specs/backends/); pedagogical walkthroughs for someone integrating a host go in `docs/hosts/<lang>.md`. A guide that needs to mention a backend by name in passing (e.g., "the `js` backend erases types at runtime") is fine — that is spec-level behavior; what doesn't belong is anything keyed to a backend's emitted artifacts or runtime internals.

## Keeping a case study paired with its POC

A `docs/poc/<x>.md` case study and its backing `test-data/poc/<x>/` package are a **pair**: each must stay in sync with the other.

- **Every `docs/poc/<x>.md` has a backing `test-data/poc/<x>/`.** A case study with no POC is an orphan — delete it or write the POC.
- **`docs ⊆ POC`.** Nothing in a case study may be absent from its POC: every type, function, rule, operator, and `equiv` law shown must exist in the package verbatim. The POC is the ground truth: its harness covers `kio check`, `kio test`, and per-backend `main` execution under the configured case and implementation selection; the prose is derivative. Sampling does not imply that every case runs on every backend in each CI invocation.
- **The POC's headline public surface is covered.** A case study should walk the package's whole public API and operator DSL, not a convenient subset. A `pub` item the POC exports but the case study never mentions is a coverage gap.
- **Reusable libraries have a usable adoption path.** A guide or case study presenting a POC as a library must provide, or link directly to, a complete `.dep.kio` example or shared template with explicit library-specific values: consumer filename/alias, repository/ref and actual package-manifest path, required host bindings, and representative imports. Show `kio dep fetch` from the consumer package root; link shared lock/materialized-source explanations to the [using-libraries guide](../../docs/guides/using-libraries.md). Consumer setup is usage, not a quotation of library source. Validate the syntax, expected repository/ref, and local package/import/binding relationships. Documentation-only adoption examples need no fetch test; changes to fetch/materialization behavior need a hermetic fixture. Syntax and local-value checks do not prove fetching from the published repository works, and a local fixture must not be reported as a remote-fetch test.
- **They move together.** When the POC changes (a new combinator, a renamed type, a changed law), update the paired case study in the same change; when the case study claims a behavior, the POC must exercise it. This is the same lockstep discipline `specs/` and the implementation hold, applied to the `docs/poc/` ⇄ `test-data/poc/` pair. The [`audit-poc-docs-sync`](../skills/audit-poc-docs-sync/SKILL.md) skill sweeps for violations.
- **Composition and evaluation are part of adoption.** When an example combines
  libraries, show the public types and host bindings needed for them to agree.
  For conditional and fallback operations, explain whether an argument is an
  eager value or a delayed computation. Examples claiming skipped work must
  exercise that behavior, not merely show an already computed alternative.
