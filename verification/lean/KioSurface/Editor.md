# What the language server can guarantee

Consider a use of `short` in `import pkg/lib {fn helper as short}`.
Go to Definition should lead to `helper`. Renaming `short` should leave
`helper` alone. A search for the text `short` could also rename an
unrelated local variable.

[Editor.lean](Editor.lean) separates the questions of binding identity,
type evidence, source positions and evaluation. The arguments below
connect those results to the [server](../../../kio-rs/src/lsp/mod.rs).
They assume a correct compiler analysis of the indicated source and a
client that applies the response to that version. Lean checks the model.
The correspondence with the Rust handlers is a written argument with
executable comparisons. Verus checks the snapshot and scheduling properties
identified below.

## Navigation and rename

Assign one identity per binding, keeping the namespace, defining module,
nominal owner and local declaration distinct. For each eligible occurrence
list the visible declarations in lookup order. A qualified leaf searches
the selected owner. A block label belongs to its macro. A local shadows
outer bindings. An admitted import contributes a binding even when the
module has no uses of it.

`definition_agrees` assumes that the index entry at the cursor reports
the first matching identity. Looking it up in the declaration table then
gives the declaration chosen by resolution. `exact_references` includes
a site exactly when the same lookup gives the requested identity. Supply
uses only, or include the declaration site when requested. These claims
need a complete, accurate set of sites for the requested role.

- [Definition](../../../kio-rs/src/lsp/definition.rs) follows the resolved
  binder. For an [import alias](../../../kio-rs/src/lsp/import_aliases.rs),
  the declaration table for navigation follows the alias to the provider.
- [References](../../../kio-rs/src/lsp/references.rs) uses `binder_key`
  and `binder_matches_key`. A local has a declaration span within a module.
  An imported function carries its provider identity. The alias index
  distinguishes the selector from the local alias and its uses. Renaming
  the alias uses this local identity. A separate binder with the same
  spelling does not qualify.

Change the declaration and only its resolved uses. At every previously
bound site the intended declaration now has the spelling being looked up.
It still wins exactly when no earlier declaration has that spelling
(`preserves_iff`). Applying the condition to **all** sites gives
`all_bindings`. This includes an untouched use of the proposed name
that could become captured by the renamed binder.

Members of a mutually recursive group must agree on the names and order
of their type parameters. For a rename, take the declaration at the same
type-parameter position in each member. Each retains its own binding
identity. `group_bindings` proves the same preservation property when
the edit changes all the selected identities together. The choice of
identities from the checked headers is a premise. The handler tests
exercise that choice from both declarations and their uses, with an
unrelated parameter of the same name.

[Rename](../../../kio-rs/src/lsp/rename.rs) checks conflicts at the
declaration and use sites. If a nearer `y` hides an outer `x` after
renaming `x` to `y`, the check at the use refuses it. In the other
direction an existing outer `y` is visible at the declaration of `x`.
A nearer `y` that already shadows that declaration keeps precedence.
The [scope walk](../../../kio-rs/src/scope_walk.rs) includes the
surrounding let patterns, parameter bindings and type binders. The
conflict check also visits the parameters of equivalence claims and
local bindings inside terms and literal proofs. Rename
also checks numbered lambda families before removing hidden candidates.
A new reference can change the arity even if every previously used slot
is shadowed there. The [protocol tests](../../../kio-rs/tests/lsp_smoke/binding_edits.rs)
exercise these refusals and apply safe edits to the same source.
Qualified leaves use the owner instead of surrounding value locals.
Block labels check their siblings. The argument requires these scopes to
include all competitors, edits to preserve the syntax and roles of the
sites, and the compiler to keep the same lookup order. It gives no
guarantee for unresolved sites or an incomplete index. The server may
decline even a safe edit.

## Completion

Take the visible candidates for this namespace, prefix and source version
after shadowing. Use the public types at the cursor. In
[eligibility](../../../kio-rs/src/lsp/completion/eligibility.rs),
`TypeEvidence::may_match` compares heads and their children. Encode a
product by tag 0, a function by 1 and other constructors by distinct tags.
Include nominal identity and arity. Unknowns and individual occurrences
of scheme variables are holes.

`Completion.common` proves that the comparison succeeds exactly when
both shapes admit a common complete shape. For fully known shapes that
means equality (`exact_when_known`). With holes a mismatched known head
or child still excludes the candidate. A hole alone cannot exclude it.

A destructuring let introduces each component at its own declaration.
The [lowering pass](../../../kio-rs/src/pass/desugar/mod.rs) assigns the
generated let the span of the pattern. Only the component occupies the
name span. The checker publishes its bound type there. Completion can
refine a missing pattern annotation from that exact declaration in a
current snapshot. With no such evidence the hole stays open. The
[editor tests](../../../kio-rs/tests/lsp_smoke.rs) compare hover, hints
and the eligible candidates in both orders of a pair.

A numbered binding has one source stem. Its slots need not have the
same type, so the editor does not give the stem a slot’s type. For each
completion, the highest surviving index takes the remaining product
tail. Replacing the only use of that index can change which slot owns
the tail. The [completion walk](../../../kio-rs/src/lsp/completion/expected.rs)
uses the parser’s classification of references, excluding the replaced
occurrence. When the family or input is unknown it leaves the choice
open. These checks connect source positions to the shape comparison
above. They are covered by protocol tests.

- `ordinary_eligible` covers the value stages of
  [an ordinary call](../../../kio-rs/src/lsp/completion/expected.rs)
  after specialization. Peeling off each argument packet and checking
  the remaining result is equivalent to matching the entire expected
  function type. With no packets this compares the value directly.
- For a known receiver and no written group, `function_eligible` checks
  the entire domain or its first component for `.>`. For `.>>` the
  receiver can occupy a whole remaining right suffix. This includes
  product-valued receivers. With a written group, the
  [caller](../../../kio-rs/src/lsp/completion.rs) inserts the receiver
  at that endpoint and constructs one packet. `packet_eligible` compares
  that packet with the whole domain. `in_scope` prevents adding names.
  `lexical` retains the input list for an unknown receiver.

These equivalences give both inclusion directions for the indicated
filters. They assume correct candidate collection, type projection and
argument grouping. The initial filter allows different holes to be filled independently.
For example, it can admit `(T, T)` for `(A, B)` even when `A` and `B`
differ. [EditorShared.lean](EditorShared.lean) covers the
[additional generic check](../../../kio-rs/src/lsp/completion/eligibility/inference.rs)
on one first-order public layer after explicit arguments. Each remaining
scheme binder has its own index. Both the argument packet and the expected
result constrain that same index.

A complete observation of a binder fixes its substitution. A partially
known observation can test a substitution but cannot supply it. Given
`(T, T)` and `((A, ?), (B, B))`, the first occurrence is deferred.
The second fixes `T` and the first now rules it out. Swapping the packet
elements gives the same decision. With only partial observations and
no fixed value, the filter keeps the name. This deliberately conservative
answer can include a pair of incompatible partial observations.

The proof proceeds by separating rigid heads from observations of each
variable. `project` proves that together these describe substituting in
the original tree. At a variable leaf, record the whole observed subtree.
At a rigid pair of matching heads, concatenate the child constraints.
An unknown subtree under a rigid head contributes no constraints. The
same descent applies to member lists in a nominal application with known
identity and arity. `across` combines the two sides of the public arrow.

The production matcher projects a supported first-order constraint,
masks partial observations at variable leaves and calls the ordinary
unifier with a shared map and a distinguished target hole. By induction
on the processed leaves, each map entry is the first complete observation
of its variable. A hole never binds it. Another complete observation
must agree with that entry. The deferred pass applies the completed
map and tests compatibility, with unresolved variables left unknown.
On these projections, structural equality compares the observed heads
and children with the same nominal identities. The matcher has no
alias expansion left to perform in the unifier.

`solve_iff` proves equivalence to the rule that every complete observation
is admitted at every occurrence of its binder. `order` proves this decision
independent of the encounter order. `keep` shows that a consistent
substitution survives. `eligible_iff` gives the converse whenever each
variable either has a complete observation or occurs only at holes.
These statements concern the evidence the server can actually project.
Missing candidates, an unavailable public layer, an unsupported binder
or a projection that exceeds its budget supply no negative evidence to
the generic check. Candidate collection, explicit argument counts,
recovery, block snippets and inference of the expected type remain
premises. The result does not promise that accepting a suggestion
completes a well-typed program.

The Rust test
`repeated_binders_share_closed_evidence_across_arguments_and_result`
checks the real projection, masking, unifier and deferred pass against
a finite table of compatible closed witnesses. It varies both arguments
and the return independently, with shared and distinct result binders.
The Lean controls lose a deferred observation, merge distinct variables
or drop the second observation.

## Freshness and diagnostics

An unchanged consumer can have a new answer. For example, an open
provider can change an operator's second operand from `A` to `B` while
the disk still says `A`. The caller must collect the current overlays
before consulting the provider. The
[operator test](../../../kio-rs/tests/lsp_smoke/completion_operators.rs)
compares candidate labels after each change with a fresh server given
the same overlays. It also checks which operand type won.

The [Verus snapshot proof](../../verus/lsp_snapshot/README.md) covers
agreement with a fresh overlay under the stated source checks. For
whole-package rename this includes files that previously contained
no references. Equality of the inputs gives equality for a deterministic
analysis over those inputs. Each other caller must establish its own
freshness premises.

Within a package, [state](../../../kio-rs/src/lsp/state.rs) records the
latest scheduled identity. `newer_request_rejects_older` in the
[guard](../../verus/lsp_snapshot/guard.rs) excludes every smaller
identity. `publish_worker_result` checks obsolescence before publishing
or clearing diagnostics. Focused analysis cannot publish a competing
diagnostic set. This relies on increasing identities within a lifecycle,
the check for files changing package, and serialized publication.
Document versions alone can repeat after a reopen.

## Applying edits

A line prefix has a length in UTF-8 bytes and a length in UTF-16 units.
Both assign a positive width to each scalar. `Ranges.same_span` and
`Ranges.preserves_text` prove that cutting at those two representations
of the same scalar boundaries replaces exactly the selected text.
[LineIndex](../../../kio-rs/src/lsp/positions.rs) first selects the
line, then converts its prefix. For a multiline range apply the prefix
argument on its first and last lines and include the intervening text
intact in the removed interval. With disjoint original ranges, applying
the last edit leaves all earlier endpoints unchanged. Induction gives
the same result for the whole edit list. The premises exclude splitting
a scalar or a line terminator, overlapping ranges and a client that
has already changed the document. [Binding tests](../../../kio-rs/tests/lsp_smoke/binding_edits.rs)
exercise versioned edits, CRLF, an emoji, aliasing and capture.

## Converting nested calls to UFCS

The [refactoring](../../../kio-rs/src/lsp/ufcs_refactor.rs) identifies
the resolved callable at each step and checks that the selected argument
is at the endpoint used by the chosen operator. The
[renderer](../../../kio-rs/src/lsp/ufcs_refactor/source.rs) copies
the callee, type arguments and remaining arguments from source, groups
the result, then reparses it in the module's expression context.
The check follows mapped spans, directions and argument boundaries back
to the original expressions. The range argument above connects that
replacement with the source the client sees.

`Rewrite.chain` proves by induction from the innermost call out that
reinserting the receiver rebuilds the same ordered application tree.
Instantiate the callee with its resolved identity and written type
applications. Assuming correct reparsing, unchanged surrounding scope
and Kio's UFCS lowering, the same expected type reaches the same call
tree. Hence inference, evaluation order and observable host calls agree.
For `f(a(), b())` rewritten with `.>>`, `b()` appears first on screen
but remains the second argument. The [protocol test](../../../kio-rs/tests/lsp_smoke/ufcs_refactor.rs)
applies the actual edit and checks equivalence. Exchanging two host
calls makes its control fail. Diagnostic repairs have their own
postconditions and can intentionally change behavior.

## Reproduction

Run `kio-ci test run --no-history verify-proofs` with the pinned proof
tools. The check compares [axiom lists](editor-axioms.expected), rejects
mutations of binding, position, type and argument order rules, and
[compares](../native/solver.rs) the production Rust receiver filter and
packet construction with [Lean predictions](EditorExamples.lean).
The finite comparison varies the receiver, candidate, direction and
written group. For the actual editor responses run
`kio-ci exec cargo test --locked --manifest-path kio-rs/Cargo.toml --all-features --test lsp_smoke`.
