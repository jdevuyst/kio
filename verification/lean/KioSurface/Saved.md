# Reusing saved-file analysis

What could an earlier request change about the next answer? The process
can supply a syntax tree, or tell a check that a walk over the same files
succeeded. Neither result grants permission to skip a type error.

## What to compare

Fix the same compiler, sequence of observed saved inputs, cache contents,
options and initial private prompt states. Include file names, bytes,
materialized dependencies and the filesystem facts needed to validate
output paths. A file or directory read can fail. Compare the ordered
output, diagnostics and spans, exit status and resulting prompt states.
Time, process identity, internal traces and the lifetime of reusable data
are outside this comparison. Starting a session also needs a supported
local transport and a valid timeout. Failure to start is reported before
analysis. A plain command needs neither.

## Observing one request

The optional timing report changes what the caller sees. Compare the
ordinary output and status after separating the report and transient
progress. `measured_check` proves that the model returns the ordinary
answer for every sequence of timing events. It also characterizes when
a session can report a direct hit. That branch never consults the walk.
The observation on the other branch describes the current invocation,
including any package or module cache hits during the walk.

The [command](../../../kio-rs/src/cmd/check.rs) creates a new recorder
for each timed check. It reads the hit bit on the existing syntax reply
and counts calls before grouping equal expansions. Only the worker that
runs the evaluator records its elapsed time. Rendering consumes those
observations after checking. No clock reading, report or progress event
enters a session key, expiry decision or cached result. The model assumes
faithful reporting and says nothing about clock accuracy or scheduling
delays.

## Two different hits

1. The [local process](../../../kio-rs/src/cmd/linger/local.rs) indexes
   syntax by the complete source string. Even a change to whitespace
   can move a span. Only a successful lexer and skeleton build can add a
   tree. On reuse the caller runs the same lazy parser on that tree and
   the current source length. It supplies the current file path. A miss,
   a failed exchange or an input outside the wire bounds can always use
   the ordinary parser. No previously selected diagnostic is replayed.
2. A successful [source walk](../../../kio-rs/src/package_collection.rs)
   can supply a receipt for a later check. The receipt witnesses that
   the source bytes and paths passed the parser. For packages, both
   walks use the same [membership rules](../../../kio-rs/src/file_kind/sources.rs).
   The module inputs are the files under `src/` and the remapped trees of
   declared dependencies. Editing `deps/orig/` alone leaves them unchanged.
   The [check](../../../kio-rs/src/cmd/check.rs)
   reads the current files, compares their complete fingerprint, parses
   the manifest and checks the physical output layout again. A layout
   failure returns to the ordinary walk to preserve error ordering.
   Returning early also requires the same enabled package cache,
   pipeline and warning lookup as the ordinary checker. An old receipt
   can survive a failed typecheck. Without the current, validated
   package result it cannot return a successful check. Selectors and
   signature checks that require the typed package still materialize it.

The comparison is with the ordinary check, including its own cache rules.
See the [package cache obligation](../../../PROOFS.md) for the separate
argument that those entries preserve validation and warning behavior.
A failed read goes through the ordinary walk so the earliest error in
source order still wins.

## Inspecting a saved position

A query can ask for the type at one position and display a declaration
from another file. Keeping just the result type would be insufficient.
A changed comment can move the declaration without affecting the type.

`same_inspection` keeps the exact path and text of every read paired with
its syntax tree. Each lookup has its own reachable history. Substituting
the independent lexer gives the same ordered triples even when a worker
evicts an entry between two reads. The answer function can therefore
include the sources of the returned lines, positions, diagnostics and
status. This covers a walk that stops on an error by taking just the
reads through that error.

The [saved document](../../../kio-rs/src/lsp/saved.rs) starts with an empty
editor overlay. It gives the optional session to the same workspace walk
as the [prompt](../../../kio-rs/src/repl_core/session.rs). The analysis
collects fresh call information. A successful result supplies the open
text, the path attesting to that text and the source map used by the
[query](../../../kio-rs/src/cmd/query.rs). Cursor conversion, binding
selection and presentation take place locally. A failed result cannot
select an earlier analysis. There is no retained prompt state. The
[process comparison](../../../kio-rs/tests/linger.rs) checks all five
operations, an edited dependency, a failed check and recovery.

## Following a file

The text under the cursor can stay the same while an imported function
changes type. Compare two runs with the same observed saves, keys,
terminal sizes and output settings. A file change that reaches only
one of the runs is a different input.

`same_view` applies `same_inspection` at every refresh. A refresh supplies
the reads of the new analysis, even if that analysis stops at an error.
A key or resize can instead use the existing page. Induction over these
events gives equal rendered outputs and equal final state for any common
display step. A single refresh followed by printing is the unpaged case.

In the [viewer](../../../kio-rs/src/cmd/view/mod.rs), opening a document
uses the same saved source walk as a query. The local inventory detects
changes independently of session use. On refresh the command replaces
the document and page together. A failed check supplies its own text,
locations and exit status. It supplies no earlier hover result. The
[display step](../../../kio-rs/src/cmd/view/screen.rs) keeps the cursor,
scroll position, search and detail visibility local. The same inputs
therefore select the same source line, diagnostic and hover answer.
The terminal library and the detection of filesystem changes are outside
the Lean model.

The [REPL](Repl.md#queries-and-inspection) supplies a fixed version.
A visit reads the selected declaration and its locations from the prompt's
checked program. Scratch positions refer to the original input. An
unavailable definition has only its retained text. Closing the viewer
returns to the same session. Refresh resumes at the next prompt command.

## Concurrent requests and the prompt

Each lookup can see a different valid history. Even a competing insertion
or an older walk finishing last can only supply a tree for those exact
bytes or a receipt that must match all the inputs. Eviction, expiry and a
new installation may discard every entry. They remove opportunities to
reuse work without changing which answers are admissible.

A [prompt](../../../kio-rs/src/repl_core/session.rs) owns its checked
view, active module, explicit loads and query state. Only saved module
sources reach the process. On refresh the prompt reconstructs its candidate
from the same analysis and private load history. The [REPL argument](Repl.md)
explains why a failed replacement preserves the previous view. Applying
the same private step to equal inputs gives equal output and the same next
state. Induction on interleaved requests therefore covers later queries
that depend on any earlier success or failure.

## Assumptions

The model treats paths and contents as exact values. The implementation
relies on unambiguous native path and content framing and collision
resistance of the source fingerprint. It trusts the running installation,
the user's private local transport and lossless encoding of lexer tokens,
groups, recovery information and trivia. It assumes deterministic analysis
on the same observations. It does not assume a transactional filesystem
or guarantee that two invocations see the same files during a concurrent
edit. The Lean proofs concern the reuse decisions and their composition.
They do not verify the Rust parser, IPC library or filesystem.
