# Which program does the REPL inspect?

Suppose an invoice calls a currency provider. The provider changes
from USD to EUR, but another edit prevents the invoice from compiling.
After a failed reload, `:source` should still show USD and
`:normalize invoice()` should still return USD. Retaining only the
old invoice text would let the second query silently use the new provider.

The [CLI contract](../../../specs/cli.md#kio-repl-selector) concerns the last
successful check. The [shared commands](../../../kio-rs/src/repl_core/commands.rs)
run in the terminal and browser. The file watcher belongs to the terminal.
[Lean](Repl.lean) specifies the operations below. The
[Verus check](../../verus/repl/check.py) extracts decisions from Rust.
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
2. The [watcher](../../../kio-rs/src/repl/mod.rs) calls `refresh`,
   which assigns only a successful result. Explicit `:load` must also
   find the requested module and stage its local closure. The assignment
   in `cmd_load` follows all three checks. Lean's `failure` covers any
   observation of the old view when analysis or subsequent planning fails.
3. [Expression queries](../../../kio-rs/src/repl_core/expr_query.rs)
   replace just the checked current file. `query_sources` iterates the
   saved files. The [walker](../../../kio-rs/src/package_collection.rs)
   enumerates a complete overlay from its entries. It therefore cannot
   discover a new file on disk or read new bytes for a saved provider.
   The purity retry replaces the same entry in the same overlay.
   Declaration views use the retained module and source directly.

The [Verus harness](../../verus/repl/session.rs.in) checks the assignment
on refresh, the branch order and publication in `cmd_load`, the per-path
text selection, the domain of the resulting map and the retention decision
on unload. Path, text and state tokens stand for equality. Diagnostics
become unsuccessful returns. Compiler analysis, lookup and staging supply
the results of the corresponding operations. Successful staging supplies
the complete new state. The check assumes that those operations implement
their contracts, that equal paths name the same source, and that iterating
and collecting a map preserves its keys. The inventory proof requires the
current file to be in that map, as checked by `source_of`. This argument
does not require the watcher to see every edit. It concerns the outcome
of a refresh once requested. Package discovery via `:packages` inspects
the available tree independently of the loaded declarations.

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

`cmd_unload` checks that the target is explicit and that no other
explicit root reaches it. Removing it cannot break any remaining path.
Walking the other roots in load order assigns each reachable implicit
module its last remaining owner. Verus checks the Rust retention and
owner update given this map. A shared module survives even when its
most recent owner leaves. These properties concern the command path.
Low-level callers of `commit_load` and `unload` must supply a valid
closure and satisfy the unload preconditions themselves.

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
  text. `:t` uses the function type for a named function. `:pure` reads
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
