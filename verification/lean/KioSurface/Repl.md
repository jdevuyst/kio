# Which program does the REPL inspect?

Suppose an invoice calls a currency provider. The provider changes
from USD to EUR, but another edit prevents the invoice from compiling.
After a failed reload, `:source` should still show USD and
`:normalize invoice()` should still return USD. Retaining only the
old invoice text would let the second query silently use the new provider.

The [CLI contract](../../../specs/cli.md#kio-repl-selector) concerns the last
successful check. The [shared commands](../../../kio-rs/src/repl_core/commands.rs)
run in the terminal and browser. Only the terminal reads the disk before each command.
[Lean](Repl.lean) specifies the operations below. The
[Verus check](../../verus/repl/check.rs) extracts decisions from Rust.
The connections through parsing, collection traversal, elaboration and
the shared evaluator are written arguments.

## One checked tree

A [session](../../../kio-rs/src/repl_core/session.rs) holds a checked
tree, explicit roots in load order, their local dependencies and a current
root. Its input for the *next* refresh can change independently.

1. `Session::refreshed` checks the input into a new session. It retains
   the walked root, source inventory, text and position index together.
   It rebuilds each loaded root against this analysis, in order. The
   last explicit root becomes current again. If any step fails the
   original remains usable.
2. The [terminal](../../../kio-rs/src/repl/mod.rs) calls `refresh` on a change,
   which assigns only a successful result. Explicit `:enter` compares the
   inputs again. It uses the checked session when they match and checks
   a replacement otherwise. A complete in-memory tree has immutable inputs.
   Both paths must find the requested module and stage its local closure
   before changing the session. Lean's `failure` covers any
   observation of the old view when analysis or subsequent planning fails.
3. [Expression queries](../../../kio-rs/src/repl_core/expr_query.rs)
   replace just the checked current file. `query_sources` iterates the
   saved files. The [walker](../../../kio-rs/src/package_collection.rs)
   enumerates a complete overlay from its entries. It therefore cannot
   discover a new file on disk or read new bytes for a saved provider.
   The compiler resolves names against that complete input. For a prompt
   query, it then checks the active module and follows its imports
   transitively. A macro's implementation and private helpers stay in
   scope through the same import graph. The smaller set is temporary.
   Opening a package or refreshing it still checks all saved modules.
   The purity retry replaces the same entry in the same overlay.
   Declaration views use the retained module and source directly.

The [Verus harness](../../verus/repl/session.rs.in) checks the assignment
on refresh, the branch order and publication in `cmd_enter`, the per-path
text selection, the domain of the resulting map and the retention decision
on unload. Path, text and state tokens stand for equality. Diagnostics
become unsuccessful returns. Compiler analysis, lookup and staging supply
the results of the corresponding operations. Successful staging supplies
the complete new state. The check assumes that those operations implement
their contracts, that equal paths name the same source, and that iterating
and collecting a map preserves its keys. The inventory proof requires the
current file to be in that map, as checked by `source_of`.
Package discovery via `:packages` inspects the available tree independently
of the loaded declarations.

Lean's `unchanged` characterizes when a terminal command can reuse a
checked tree. Both inventories must contain the same paths and every read
must return the checked text. An unreadable file differs even from an empty
one. The output directories must still satisfy the package layout rules.
A symbolic link can change their relationship without changing a single
source file. The model takes the read-only layout check as an input and
assumes that the filesystem operations report the current paths accurately.
A complete in-memory session uses only its supplied snapshot.

`detect_source_changes` starts with the checked paths. The compiler's
`package_source_paths` visits each current path once. Removing it from
the set detects additions, comparing its contents detects edits, and the
paths left over are deletions. A missing check, a different root or an
inventory error requests a fresh analysis. The model assumes the tree is
stable during the scan. It does not make concurrent writes atomic.

## Module membership

An edge runs from a module to a local target of a selective or qualified
import. An intrinsic import contributes no edge. `Needs` is reflexive
reachability from a root. `closure` and `least` say that visible modules
are exactly the least import-closed set containing the roots. `add`
takes the union with the new closure. `unload` retains exactly the
modules reachable from another root. `safe_unload` proves removal of
the requested root when the referrer check passes.

`plan_load` starts its frontier at the requested path and adds local
targets of each visited module. Each insertion extends an import path.
Conversely, induction on a path from the root shows every vertex on
the path is processed before the frontier empties. An already seen path
has already contributed its outgoing edges. Finitely many modules and
edges bound the walk. A successful refresh repeats the walk on the
new graph, so switching an import also replaces its implicit dependency.

The low-level `unload` operation assumes the target is explicit and no
remaining root reaches it. Verus checks retention and ownership given a
map from shared dependencies to their remaining owners.

### Returning to a module

At the prompt, `:leave` returns directly to scratch. Only scratch is in
scope there. The [prompt](../../../kio-rs/src/repl_core/scratch/visit.rs)
can retain one checked view for a return to the same module. Consider
what could make a fresh visit give a different answer.

- The saved program could change. After the input check described above,
  `matches_saved_program` accepts the same immutable tree or compares the
  checked roots and every saved path and text. The only extra source
  allowed is the private scratch file. Its path must be absent from the
  saved inventory, so even a new file identical to it cannot stand in for
  a deleted input. With that exclusion, equal counts and inclusion give
  equality of the saved inventories.
- Prompt inputs could change. A successful scratch edit or reload clears
  the view. Edits in the module replace its view only on success.
  Entering another module drops the previous view. A reset drops all
  prompt state. Rejected edits change none of these inputs.
- A fresh visit could report a problem. A module with suspended inputs
  goes through recovery again. An unchanged successful visit has the same
  imports, declarations and checked inputs. Leaving resets the expression
  name counters, so even the next fresh name starts from the same point.

For a new declaration or import, the session stages the loads again and
checks the private child anew. Declaration lookup uses the complete index
of the original files. When the module imports scratch, scratch's own
check may omit uses in unrelated files. The combined view therefore
requires a full check or a complete index for exactly that root and source
map. Loaded modules and prompt aliases are private to the new view.

This is a written argument assuming deterministic checking of fixed
inputs. The [command tests](../../../kio-rs/src/repl_core/commands.rs)
exercise reuse, scratch replacement, saved file changes and reference
lookup outside scratch's import closure.

### Definitions in each module

A module has a list of prompt declarations. Each declaration carries
all the names it binds. For example, `let .(a, b) = pair;` contributes
one group. Lean's `local_revision` proves that replacing one module's
list leaves every other module's list unchanged. After a successful
save, `saved_priority` proves that a group remains exactly when it was
present before and none of its names is taken in that module. A saved
definition of `a` also removes the grouped definition of `b`.

The [session](../../../kio-rs/src/repl_core/scratch/visit.rs) reports
these removals. It checks the remaining definitions separately from
the saved program. The model assumes accurate module identity, grouping
and detection of names taken by a file. Import resolution, alias edits
and diagnostic positions are checked by Rust tests.

## Scratch dependencies

Suppose `invoice` uses `currency`, which calls `billing_currency`. Removing
`currency` also invalidates `invoice`. It leaves `billing_currency` available.
The choice of which way to follow an edge matters.

In the [scratch graph](../../../kio-rs/src/repl_core/scratch.rs), a node
represents one editable declaration, including all members of an explicit
recursive group or all names bound by a single `let` pattern. Edges point
to prerequisites. A binding inside a function
can shadow a declaration. The [lexical walk](../../../kio-rs/src/scope_walk/source_references.rs)
selects that local before the planner looks for later declarations.

An operator use depends on its grammar declaration, which itself depends
on the implementation. The planner reads declaration headers before parsing
bodies, so revising an earlier definition can introduce a use of a later
operator. The analysis copy puts local grammars first and keeps the written
imports. The parser rejects conflicting dispatch keys. Thus each parsed
application can have at most one local owner, even when two operators call
the same function. The [Surface walk](../../../kio-rs/src/repl_core/operator_refs.rs)
visits nested applications before folding. It maps local uses and the
ordinary lexical edges back to the original input indices. Imported operators
remain part of their explicit imports. The checker then parses the actual
source in dependency order, with callable declarations preceding their
operators and operators preceding their uses.

[Terminal tests](../../../kio-rs/tests/repl_smoke.rs) exercise revision,
recursive removal of fixed and variadic operators, and recovery during
a valid save. The [browser test](../../../kio-repl-wasm/src/lib.rs) exercises
a selected operator alias in a declaration and a persistent binding. These
tests check the graph inputs on examples. Lean's graph theorem assumes
accurate edges.

For an order that places every prerequisite before its user, Lean's
`prerequisite` extends the comparison to paths of any length. A closed
path containing an edge rules out every such order (`cycle`). In Rust
the ordering walk finishes a node only after visiting its prerequisites.
Encountering an active node gives the suffix of the current path back
to that node. The tests compare the walk with an independent
transitive closure on all graphs through four nodes.

Removing a declaration and every node that reaches it keeps the largest
set that excludes the removed declaration and still contains every
prerequisite of each remaining node (`removal_closed`, `removal_maximal`).
The reverse walk finds the nodes to remove by starting at the selected
node and following incoming edges. Each discovered node enters the set once.

The `unaffected` theorem compares two checks by induction on dependency
order. If each unchanged declaration produces equal facts given equal
prerequisite facts, a change cannot affect a declaration with no path
to the edit. This assumes the same binding graph for the comparison.
It does not establish which edges the compiler discovers or justify
reusing answers after an import or binding changes.

### Reading a scratch binding

The first use of a scratch `let` in an expression evaluates its initializer.
A second use can select a different component of the same result. Even
when the initializer leaves a symbolic case behind, both projections
should see the same fresh names.

In Lean, `projections` follows the requests for one binding in a successful
evaluation. The initializer can change the evaluator state. For any
nonempty list of projections, `initializer_once` proves that the state
advances exactly as in one evaluation, the initializer runs once and
every projection receives that result. The empty list does no work.

The [scratch builder](../../../kio-rs/src/repl_core/scratch.rs) allocates
one initializer per declaration. The [query](../../../kio-rs/src/repl_core/expr_query.rs)
creates fresh slots for that expression, keyed by both the module and
the initializer. A scratch binding and a binding with the same spelling
in another module must have distinct slots, even in one expression.
The slots live for that query only.

[Slot lookup](../../../kio-rs/src/normalization.rs) requires a named
initializer with no captures and only the Unit input. A projection inside
a structural recursion step therefore reads the same binding as one
outside it. The initializer receives neither the step's fuel nor its
callback. Each [recursive callback](../../../specs/formal/macro-termination.md#the-recursive-helper)
carries its own bounds and checks descent when called, even if a binding
holds the callback. The evaluator disables the separate exact-call cache
while a fresh helper invocation is active. A recorded fault prevents
a lookup or insertion in either store. The model assumes correct slot
selection and successful reduction.
The [terminal tests](../../../kio-rs/tests/repl_smoke.rs) check those
names across projections, module visits and replacement of a dependency.

### Repair after a valid save

Consider a saved edit that removes a function. A scratch definition
`receipt` calls that function. A binding `copy` refers to `receipt`.
Kio accepts the saved program and keeps both inputs for repair. Neither
can answer a query using the old version of the function.

Lean's `recovery` proves that, with sufficient depth, an item is usable
exactly when every node reachable from it passes its own check. The rank
decreases along each edge. It supplies the depth bound, including for
shared prerequisites. The [Rust recovery pass](../../../kio-rs/src/repl_core/scratch/recovery.rs)
visits each declaration in that order after the combined check fails.
A skipped prerequisite rules out its callers. Otherwise the pass checks
the candidate alongside its previously accepted declarations. Local
verdicts are inputs to the theorem. Relating them to Rust assumes correct
dependency discovery and that adding an unrelated accepted declaration
cannot change an earlier verdict.

### Importing scratch during a visit

If scratch imports `billing`, adding an import of scratch to `billing`
would form a cycle. The [query builder](../../../kio-rs/src/repl_core/scratch/visit/projection.rs)
checks the prompt definitions and expression in a fresh child of
`billing`. It imports both modules. The new edges all start at the child. Lean's `visit_isolated`
proves that no pair of existing modules gains or loses a dependency path.
The file inventory and successful analysis must exclude references to
the new module before the visit.

Only the query copy exposes private declarations to the child. The
prompt keeps the original definitions for inspection. The graph proof
does not establish parser fidelity, visibility or binding identity.
The [terminal tests](../../../kio-rs/tests/repl_smoke.rs) exercise a call
to a private function with a scratch value of a type declared in the
inspected module, and a saved edit that takes a prompt alias.

### Inferred scratch types

A selected function can return a type whose name the import omitted.
The [binding check](../../../kio-rs/src/repl_core/scratch/bindings.rs)
takes its identity from the checked initializer. The generated header
uses a written spelling when one exists. Otherwise the scratch copy
imports that exact provider under an alias fresh for the authored
identifiers. Ordinary checking enforces visibility. Rebuilding the draft
also rebuilds these aliases, so a later use of the same spelling cannot
refer to a generated import. Generated imports have no input position.

The checker identifies nominal types by their owner. Before dropping
a qualifier, the binding check finds the bare names the projection
introduces under each type parameter. If one would be captured, it
renames that parameter with capture-avoiding substitution while the
nominal paths are still qualified. An unrelated binder keeps its name.

For such a draft, the query builder also puts subsequent expressions
in a fresh child of scratch. It copies the written imports and selects
the scratch declarations. A private qualifier from a generated header
is absent from the child's imports and from the prompt's name lookup.
The same `visit_isolated` argument applies to the child. It assumes the
checked scratch graph, including the edges to the exact providers.
[Browser tests](../../../kio-repl-wasm/src/lib.rs) probe the actual private
qualifier in expressions, completion and a proposed binding. Terminal
tests check nested providers, alias collisions, source references and
visits that import scratch.

On failure, the renderer projects private type qualifiers to the module
names they stand for. Source locations follow the same fragment map as
references. A span can cross a generated call between two adjacent
fragments of one input. It cannot run through an unrelated input that
moved during dependency ordering. Related labels in saved files retain
their original locations. The terminal tests cover each case.

## Queries and inspection

A compound query appends one private function to the current module.
Its first binding is `let _ = expression`. `fresh_wrapper_name` excludes
identifiers of the module and query. `authenticate_parse_shape` checks
the parsed function and the extent of the single expression. The
right-hand side precedes the wildcard binding. No new parameter,
import or expected result type is supplied to it.

The [Verus projection](../../verus/repl/wrapper.rs.in) represents an
occupied `_exprN` by its unsigned suffix. Decimal rendering is injective
and no other spelling equals a candidate. Even if every entry matches
a candidate, the allocated set on a 32- or 64-bit host holds at most
`u64::MAX` such entries. There are `u64::MAX + 1` suffixes. Removing
the last member of a covered initial interval gives the induction in
`previous`, so at least one suffix is free.

Starting anywhere, count forward to a free suffix, wrapping at the
largest counter. Each failed lookup shortens that distance by one.
Verus checks the [actual search](../../../kio-rs/src/repl_core/expr_query.rs)
including `wrapping_add`, the assertion that the scan has not made a
full circuit, absence of the chosen name and occupancy of every earlier
candidate. The proof assumes the standard hash set invariant. The lexer
collects identifiers from both inputs. On a lexical error the fallback
also admits ASCII identifier runs in malformed input. Extra entries
only lengthen the search. This connection requires every spelling that
could bind the wrapper to have been collected. Macro captures are already
resolved and hygienic locals cannot introduce a fresh caller spelling.

The retry uses the same expression, name seed and saved tree. Regard
the two possible contents of the current file as a pair of choices for
the single entry in `query`. The two parsing guards and two analyses
can each fail independently. Given their results, Verus checks the
actual branches and which overlay each analysis receives. A framing
error returns at its own guard. Acceptance in the pure context returns
immediately. After a failed analysis, the ordinary wrapper must pass
its guard before a second analysis. If that analysis fails, its own
diagnostic is returned. Each error token stands for the result of
classifying that failure. The projection does not verify diagnostic
wording, parsing or the compiler judgments themselves.

### Checking an expression while typing

A preview can display an answer without accepting a submission. The
[preview worker](../../../kio-rs/src/repl_core/expr_query/preview.rs)
receives frozen source text. Its input includes the prompt definitions
and imports visible in the selected module. It has no operation for
committing a declaration or changing the loaded program. The browser
worker receives only serialized inputs. Deserialization does not
establish that those inputs have passed a previous check. Its displayed
answer cannot supply facts for evaluation.

Each snapshot parses the selected module and derives its expression
grammar on the first query that needs it. Both steps depend only on
the selected source in that immutable snapshot. Assuming deterministic
parsing, reusing their result, including failure, is equivalent to doing
both steps again. Serialization omits this result. A receiving worker
derives the grammar from its own copy of the source.

The [browser prompt](../../../website/.vitepress/theme/components/ReplIsland.vue)
can reuse a snapshot while editing because only submission or switching
examples can change its sources, imports or bindings. Both operations
invalidate the snapshot before changing the session. The
[preview worker](../../../website/.vitepress/theme/replWorker.ts) receives
the full snapshot on first use and after a change. Checking borrows the
decoded inputs immutably, so a later edit sees the same inputs as a fresh
decode. Interrupting a check discards its worker. A replacement starts
with a full snapshot. The prompt accepts replies only for the current
edit, its active worker and its pending request.

The [terminal](../../../kio-rs/src/repl/preview.rs) advances its revision
when the input changes or a new prompt starts. Only progress and replies
for the current revision can update the display.

Each checked tree in the terminal owns one pending result. Submission
takes that result at most once and compares the selected file and
complete source overlay, including the generated wrapper. A different
wrapper for the purity retry therefore needs a separate check. An
unrelated edit cannot authorize reuse simply because the expression
text stayed the same. A diagnostic from the focused check can terminate
that attempt only for the expression in the matching wrapper.

For success, consider the ordinary check as a sequence of body results
indexed by module and item. The [focused check](../../../kio-rs/src/pass/typecheck_full.rs)
uses the same normalized package, typechecking scope and function
checker. The [module checker](../../../kio-rs/src/pass/typecheck_core/modules.rs)
can take those facts only at that index. The other bodies and the merge
order are unchanged. This substitution preserves the merged result
assuming independent body checks in that scope. Facts changed by an
isolated discharge and facts requiring recursive quotation are excluded
from the substitution. The ordinary completion and Prime validation
steps are still required before reduction.

This is a written argument about the implementation. Tests observe the
body handoff and delayed replies. The formal results below concern
binding and evaluation, and do not verify worker scheduling.

### Binding and evaluation

- `insert_fresh` proves that inserting a declaration with a different
  name anywhere in lookup order leaves that lookup unchanged.
  `same_bindings` and `same_references` lift this to lists of sites and
  their reference selections. `query_type` uses the same elaborator
  on the resulting identities and applies Kio′ inference soundness and
  completeness. Its scope is the [explicit fragment](../KioPrime/Typing.lean).
  The argument assumes faithful sites, unchanged language context and
  the same elaboration for equal resolutions. In Rust the normal
  compiler checks the wrapped module. The query retrieves the typed
  right-hand side and its indexed type from that run.
- A declaration selector uses the loaded module, its imports and the
  compiler's binding metadata. `:which` reports the owner. `:signature`,
  `:source` and `:doc` project the corresponding declaration and retained
  text. The terminal's [viewer](Saved.md#following-a-file) selects the same
  declaration in the original checked text, mapping scratch positions
  through the recorded input fragments. `:t` uses the function type for a named function. `:pure` reads
  the declaration's purity. For expressions the pure wrapper is tried
  first. Success only in an ordinary wrapper gives `impure`. Failure
  of both gives an error. `purity` checks all verdicts given these
  compiler judgments.
- `:refs` limits results to loaded modules. It uses the analysis index
  and source roles, with [operator references](../../../kio-rs/src/repl_core/operator_refs.rs)
  keyed to the operator itself.
  The [editor result](Editor.md#navigation-and-rename) applies to the
  selected identities and sites. The completeness of the site collection,
  selection of aliases and interpretation of grammar slots in Rust are
  premises checked by command tests.

## Symbolic normalization

`:normalize` may simplify `id[.](consume(()))` to `consume(())`.
It cannot obtain an answer from the host. A rule that stopped the entire
computation on reaching `consume` would miss the surrounding identity.

`Form` distinguishes residuals headed by opaque variables from ordinary
values. Applying or specializing a neutral produces a neutral. `Step`
reduces arguments and contracts a known lambda, type abstraction or let.
`compatible` places each contraction in Kio′ compatible reduction.
`progress` treats a typed open variable as opaque. By
[strong normalization](../KioPrime/Fundamental.lean), `terminates`
obtains a finite run. `preserves` and `inspect_query` give a residual
of the original type. `opaque_call` proves that applying a neutral to
a residual argument cannot turn that call into a fabricated answer.

`reduce_lowered` supplies the checked module's elaborations and evaluation
artifact to the shared evaluator. The wrapper's fresh name cannot appear
in the original input. The same resolved call therefore gets the same
arguments, substitutions and opaque host interpretation as in the
[partial evaluator](../../../specs/formal/equiv.md). Lean covers variables,
unit, products, lambdas, lets and type and term application. The Rust
correspondence, rendering of residuals, remaining intrinsics and nominal operations rely on the shared evaluator
and its written semantics. The [symbolic branch argument](../../../specs/formal/equiv.md#58-symbolic-branches-and-payload-identity)
covers distributing a sum elimination over a residual split. No proof here asserts that Rust implements every
reduction or that the pretty-printer is injective.

For a [residual host reference](../../../specs/formal/equiv.md#43-atom-equality),
the [renderer](../../../kio-rs/src/normalization/render.rs) recovers the
declaring module and leaf. A name local to that module or a selective
alias in the displayed scope may name the reference directly. Otherwise
the renderer finds or introduces an import of the owner. As for nominal
members, it excludes aliases captured by surrounding case binders and
names already used as atoms. The [rendering tests](../../../kio-rs/src/normalization/tests/render.rs)
check the same inlined call in each of these scopes.

## Reproduction

Run `kio-ci test run --no-history verify-proofs`. The Lean driver checks
[axioms](repl-axioms.expected) and [residual examples](ReplExamples.lean).
Controls include removing the wrong module, losing scope, reporting an
invalid expression as impure and inventing a host result. Verus rejects
choosing the wrong source, publishing a missing selection, silently losing
a refresh and keeping the wrong owner.

Run the command, [terminal](../../../kio-rs/tests/repl_smoke.rs) and
[browser](../../../kio-repl-wasm/src/lib.rs) tests from the repository root.

```sh
kio-ci exec cargo test --locked --manifest-path kio-rs/Cargo.toml --all-features --lib -- repl_core:: repl::
kio-ci exec cargo test --locked --manifest-path kio-rs/Cargo.toml --all-features --test repl_smoke
kio-ci exec cargo test --locked --manifest-path kio-repl-wasm/Cargo.toml --lib
```
