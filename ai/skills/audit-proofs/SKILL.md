---
name: audit-proofs
description: Review Kio's proof obligations and overlapping evidence for coverage of the specification, validity of the arguments and correspondence with production code
allowed-tools: Read, Grep, Glob, Bash
---

# Proof audit

Start with the formal guarantees in [AGENTS.md](../../../AGENTS.md), the relevant
[design goals](../../../DESIGN.md) and the [formal semantics](../../../specs/formal/README.md) and [executable proof suites](../../../verification/README.md).
Follow claims to their owners, including library arguments in the
[macro case study](../../../docs/poc/macros.md) and implementation claims in
[evidence](../../../evidence/README.md).

Review the arguments and their connection to the current implementation
in every [audit mode](../audit/SKILL.md#choose-a-mode). Reuse applicable
proof runs and negative controls. Run the affected checks when a proof,
its assumptions, the code it covers or the verification machinery changes
without matching evidence, or when a finding calls that evidence into
question. A routine review alone does not require rebuilding both proof
suites. Apply this rule throughout the checklist, including instructions
to run comparisons or deliberately break an input. Preserve the
verification required for changes and release gates.

1. Start with the [proof index](../../../PROOFS.md) and follow each entry to its evidence. Check the written arguments and the executable Lean and Verus subjects in the reverse direction as well.
   Check the [surface coverage map](../../../verification/lean/KioSurface/README.md#coverage-of-the-formal-elaboration-rules)
   against the individual judgments, including statements that a rule
   has no proof or compiler comparison.
   Confirm that the standalone suite and CI check the same releases and
   that setup owns provisioning. Exercise missing-tool behavior after changes.
   Check [how the suite selects implementations](../../topics/specs.md#proof-obligations).
   Run the affected comparisons with a built compiler and the proof
   inputs in isolation, without the documentation trees. Omit a reader
   and require failure. Check separately that the documentation audit
   catches a missing or stale page.
   Trace each proof from the suite entry point. Look for Lean modules outside
   the checked imports, theorem dependencies missing from the axiom review,
   and Verus bodies replaced by assumed contracts. Challenge the
   [axiom review](../../../verification/lean/inventory/mod.rs) with
   an extra assumption in a matching report. Also try a private proof
   absent from the report, both in a library and in the executable
   driver. Check that each intended result still appears
   in a driver. Check that a negative
   control fails at the intended obligation. A broken harness can also exit
   with a failure. Check the [Verus registry](../../../verification/verus/driver.rs)
   against all subject directories. Exercise an omitted subject, a missing
   driver and a diagnostic outside the routine a mutation should affect.
   Confirm that the full proof run includes both compilers for native checks.
   Record one entry for each obligation, including ones whose proof is missing.
   Independently read the current contracts and inspect the implementation for
   decisions that rely on an invariant, such as skipping evaluation on a cache
   hit or accepting a recursive call. Cross-check these claims against the
   inventory to find obligations never listed. For each gap, identify which
   argument or check could establish it using the [authoring guidance](../../topics/specs.md#proof-obligations).
   In the other direction, identify the current consumer of each proof and
   what it establishes beyond its assumptions. Flag abandoned or duplicate
   arguments, circular proofs, and checks that merely restate a guard while the
   real question is whether its inputs satisfy it. The [Lean inventory](../../../verification/lean/inventory/mod.rs)
   checks that each Lean file participates and the full run executes
   the Rust comparison drivers. Remove a registration from `comparisons!`
   while retaining the file and require the inventory to name the skipped
   check. For a driver with multiple subjects, omit one subject and check
   that the missing evidence is detected. Inspect what
   each comparison reads and asserts. Also check that the Lean driver prints
   the assumptions of the result the compiler relies on. Recommend removal,
   consolidation or a better statement as appropriate. Check dependent
   guarantees and reused lemmas before retiring an argument.
   For overlapping proofs in any medium, check the shared and remaining cases
   against the [proof maintenance rule](../../topics/specs.md#proof-obligations).
   When one proof supplies a premise of another, check that its conclusion
   establishes that premise for the same inputs and interpretation.
   Before recommending retirement, check the covering proof applies under the
   old assumptions and suffices for the old proof's consumers.
2. Read the relevant specification rule independently of the model and the
   implementation. For an internal invariant, start from the operation that
   depends on it. Compare the required inputs, outcomes and direction of the
   claim with the proof statement. If the proof needs a stronger premise,
   check whether it holds throughout the promised domain. Identify any
   outcomes or cases left open. For example, a guard may prove that a
   recursive call either decreases or faults. A library that
   promises successful evaluation must also show its arguments pass the guard.
3. Examine the argument at its load-bearing steps. Follow cases through the
   actual rules, verify induction hypotheses and measures, and try a small
   counterexample at a boundary. Check consistency with cited lemmas. Separately
   trace the correspondence from the model to the production entry points
   covered by the claim. Follow the relevant branch, its callers and any
   alternate path to the observable result. Identify how production establishes
   each material premise and what remains assumed. Distinguish a proof of
   extracted code, a fingerprint detecting source edits, and a comparison
   on finite examples when assessing that path.
   When a claim covers every case of a production type or decision, identify
   where the proof gets that set of cases. Check what happens if a new case is
   declared and the implementation forgets to handle it. A model and a handler
   that both omit the same case can still agree.
   For [recursive payloads](../../../specs/formal/normalization.md#deriving-the-recursive-equations),
   trace each parameter to its variance row and each recursive occurrence
   to its actual arguments. Check changed arguments, mutual uses, hidden
   witnesses and abstract slots against the interpretation and both compilers.
   For [declaration linking](../../../specs/formal/normalization.md#linking-explicit-declarations),
   check the environment before each body, type instantiation, the exact
   earlier values retained after extension and the interpretation of imports.
   Insert a fresh provider before a chain of consumers and add imports
   in the same change. Compare the linked terms before erasure and the
   actual host references. Redirect the provider, client and independent
   witness separately to another operation of the same type.
   Match the constructor and accessor signatures to the same positive
   payload. Check which slots the module actually imports, public and
   hidden binder order, and the result of applying each linked operation.
   Swap distinct witnesses at construction and elimination independently.
   When [forwarding a constructor](../../../specs/formal/normalization.md#passing-a-constructor-through-recursion),
   use a partially applied type and a nontrivial later argument. Challenge
   both their order and the retention of the earlier argument through a
   recursive step. Distinguish proper arguments from constructor families.
   Start with the explicit caller type. Check agreement at every remaining
   argument list and derive the scope of the substituted row from its fields.
   [Instantiate the payload](../../../specs/formal/normalization.md#substitution-under-hidden-types)
   beneath its hidden binders. Capture the outer variable in the applied
   head and in a forwarded argument separately. Check both compilers.
   For [payloads](../../../specs/formal/normalization.md#deriving-the-signature-and-the-recursive-equation-together),
   derive the signature and variance tree from one declaration. Vary the
   order and kinds of binders and the identity of a recursive member.
   Include a hidden binder under which an outer parameter must be lifted.
   For [multiple recursive components](../../../specs/formal/normalization.md#linking-several-recursive-components),
   follow an earlier type through a later payload. Try overwriting
   a slot, dropping a dependency beneath a binder and passing an
   unwrapped value where a nominal argument is required.
   Check that [installation](../../../verification/lean/KioPrime/Installation.lean)
   derives signatures and operations from the same rows in the same order.
   Follow both projections to the recovered function and its argument.
   Change each of them separately without changing the types.
   For [separately checked modules](../../../specs/formal/normalization.md#assembling-independently-checked-modules),
   permute imports of the same type with different bodies. Check origin,
   lifting under binders and linked expressions. Require a wrong choice
   that still typechecks to fail the behavioral comparison. Derive the
   ordered imports from qualified and selective lookups. Follow a
   [provider row](../../../verification/lean/KioPrime/Providers.lean) into
   both the lookup table and the installed block. Exchange the bodies
   alone, keeping every identity and signature in place. Swap a declaration
   number with its signature number. Redirect every qualified occurrence
   to another host function of that type. A comparison using that same
   lookup on both sides cannot distinguish the change. Redirect the
   host in both layouts as well. They can still agree. Check the
   receiving operation against the source declaration, including
   after type applications and a host call inside the argument.
   For [host freedom](../../../specs/formal/host-free-evaluation.md#what-lean-checks)
   distinguish an unused import from a captured host reference. Test
   both a term binder and a type binder above the reference.
   For [host replies](../../../specs/formal/normalization.md#resuming-a-linked-client)
   distinguish the input, the immediate reply and the enclosing result.
   Swap the replies of two nested calls with different result types.
   Two failed inferences must never count as type agreement.
   For [opening a reply](../../../specs/formal/normalization.md#opening-a-reply-without-changing-its-payload)
   compare with a direct call to an opaque observer. Change the hidden
   type order with a fixed unit argument. Separately substitute a
   distinct payload at the same type.
   Derive the witness count from the checked constructor. Vary the
   source prefix, repeat a variable out of declaration order and read
   back every inferred witness. Rechecking can silently infer it again.
   Check repeated replies and hidden payloads after linking. Compare
   erasing the typed client with linking erased definitions. Reverse two
   definitions so that the client calls a different host at the same type.
   Swap two equally typed calls in an [interaction](../../../verification/lean/KioPrime/RequestOrder.lean).
   Type agreement alone accepts the swap. Check that evaluation rejects
   it even when the second reply is withheld.
   Check [extension through consumers](../../../specs/formal/normalization.md#adding-an-export-before-a-chain-of-clients)
   under both binder kinds. Distinguish changed slot numbers from changed
   origins. Test a stale lookup even when the type stays unchanged.
   Check the premise of the module induction on both erased expressions
   and executable code. Insert an unrelated provider before a captured
   one and compare the host identity at the next request. Separately
   add an accepted import both in an intermediate module and in its
   client. Include a reference across an earlier local definition.
   Keep the bodies unchanged and redirect the call to the new import
   in a failing control.
   For [unfolding](../../../specs/formal/normalization.md#unfolding-one-reference-at-a-time)
   check that every definition lookup takes a real step, including under
   binders. Verify that local and opaque host slots cannot unfold.
   Check [intrinsic values](../../../verification/lean/KioPrime/IntrinsicValues.lean)
   at their full schemes. Save a partially specialized value, use it
   through a reference and check the actual result of the contraction.
   Exchanging operations with the same type must be detectable.
   For [goal unions](../../../verification/lean/KioSurface/Ordinary.md#joining-unsolved-goals),
   check both orders, owner lifetime and whole-scheme restrictions.
   Revisit the distinction between open and solved slots. Require the
   first-write snapshot to survive repeated writes and failed retries.
   For the [occurrence check](../../../verification/lean/KioSurface/Ordinary.md#binding-a-goal-without-introducing-a-cycle),
   verify both directions on the effective binding graph. Include nested
   arguments, pending assignments and rollback after a rejected cycle.
   For [goal expansion](../../../verification/lean/KioSurface/Ordinary.md#following-solved-goals-before-a-macro-runs),
   compare pending and committed bindings, repeated slots, applied heads
   and schemes. Check actual rigid identities separately from the tree
   traversal before using the result to justify early selection.
   For [committed equations](../../../verification/lean/KioSurface/Ordinary.md#which-equations-a-macro-can-observe),
   inspect visibility at each prefix. Force a late contradiction after a
   whole scheme has become available and compare the retry with a run
   that never entered the failed branch.
   For [structural constraints](../../../verification/lean/KioSurface/Ordinary.md#solving-the-same-equations-in-different-orders),
   reverse each equation independently and vary the order. Check a cycle
   exposed by decomposition, a constructor clash, and a successful retry
   that resolves both sides. Distinguish a self-equality from a cycle.
   For [UFCS and blocks](../../../verification/lean/KioSurface/Ordinary.md#placing-a-receiver-and-projecting-blocks)
   check all four placements and the boundary between a prefix and its
   blocks. Distinguish absence from written unit and explicit emptiness.
   Include steps that skip or repeat their continuation.
   For [result context](../../../verification/lean/KioSurface/Ordinary.md#offering-a-result-before-the-first-operand),
   follow the first candidate, retries, remaining macro stages and nested
   goals or placeholders. Compare the Rust guard with Lean and check the
   actual quoted type and specialization point in emitted Kio′.
   For [returned binders](../../../verification/lean/KioSurface/Ordinary.md#several-returned-binders),
   give two slots different arguments. Change a repeated occurrence,
   request a different residual universal and move the brackets to
   another site. Check the actual type read even when final types agree.
   For [compile-time primitives](../../../specs/formal/macro-termination.md#other-primitive-operations),
   compare the termination argument with each dispatch path. Redirect one
   binder to a leaf and give a fold two handlers. Check that the inventory
   detects each mistake. Compare specialized and generic instructions with
   the Rust `comptime_builtin_` tests.
   For [structural recursion](../../../specs/formal/macro-termination.md),
   trace both entry points through the extracted loops to the queued task.
   Check both saved bounds, step identity, operand order and rejection.
   Exercise the Rust `structural_recur` tests for packed operands, handle
   identity and nested calls. Check that each
   observation has the same meaning in the evaluator, Verus and Lean.
   Distinguish alias resolution from direct and nested projected values.
   Follow formal, alias and binder contexts through the reflected walk.
   Check [expansion](../../../verification/lean/KioSurface/AliasExpansion.lean)
   at higher kinds. Verify declaration order, restoration of each
   argument's scope, transfer of extra operands and protected variables.
   Use a repeated formal and a discarded argument in both fuel positions.
   Move declarations in dependency order. Compare a bare name under
   a universal binder with a qualified use of the same leaf and a
   captured argument from another module. Require relocation to update
   the saved environment and leave formal slots unchanged.
   Check the exact reported measures as well as the descent verdict.
   Challenge a single digit against a longer number with that prefix.
   Check the view supplied at each redirect and compare argument order,
   repeated views and split remainders against the actual arena methods.
   Recheck the iterator and filter expansions against the source. Require
   a lost child and an invalid recursive observation to fail the proof.
4. Distinguish a written sketch, a checked theorem, a bounded search and an
   executable test. For a tool result, identify the statement, revision,
   assumptions, bounds and trusted components. Check whether changes to the
   model, compiler or dependencies invalidate the evidence. Report which
   parts of the claim the available evidence establishes.
   For a requirement shared by a class of features, enumerate its members
   from the specification and production entry points independently of the
   proof inventory. Match each member to a proof of the required form,
   checking its production path and the premises of any shared theorem.
   Report each uncovered member, including new cases absent from a passing
   verification target.
   Reconcile the [compiler cache obligations](../../../PROOFS.md#reusing-compiler-results)
   with the families in [CacheFamily](../../../kio-rs/src/cache/gc.rs) and
   with actual readers, including documentation checks. For each reader,
   compare the inputs to the skipped operation with the key. A valid digest
   alone cannot establish that the key is complete.
   Reconcile all commands that accept `--linger` with the [saved-file
   proof](../../../verification/lean/KioSurface/Saved.md). Change a
   dependency without changing its size, invalidate an output alias and
   interleave two prompts. Check both the reply and the next private
   state. Require negative controls for trusting an old receipt.
   For [typed dependencies](../../../verification/verus/typed-dependencies/dependency-keys.md),
   distinguish the edges collected from the paths reached. Change a
   binding while keeping both the reachable paths and signature text
   fixed. Compare fresh and warm inference. Force a caller miss when
   transitive macro helpers hit, then change only the deepest body.
   For [enrichment](../../../verification/lean/KioSurface/Enrichment.md),
   compare both context builders with the key projection. Check the full
   head and provider, imported purity and the path passed between phases.
   Vary each input with the consumer unchanged and compare warm and
   fresh results.
   For [macro reuse](../../../verification/lean/KioSurface/MacroReuse.md),
   trace each evaluator input through bucket equality and the reuse guard.
   Check slot indices, local names, captures, imports, preferred bindings
   and the unguarded markers. Replay the same recipe at distinct callers.
   Compare type application order, argument ownership and error locations
   with fresh computation in both the batch and singleflight paths.
   For a [targeted rejection](../../../specs/formal/macro-termination.md#locating-a-rejected-input),
   distinguish equality of the modeled input path from current source
   mapping. Check projection order through a constructed pair, stopping at
   a computed product, and invocation fallback without a quoted input.
   For [artifact admission](../../../verification/lean/KioSurface/Admission.md),
   trace each disk writer through planning and dispatch. Ensure unplanned
   targets cannot write and that a failed restore rechecks the current
   owner. Compare every backend with cached and fresh destinations.
   For caches, compare the live reuse paths with the cases actually exercised
   by applicable verification targets. A checked helper can have a caller
   that bypasses it. Trace both a cache hit and an invalidation or stale result
   through the consumer. Report a new cache missing its required proof, an
   uncovered assumption, or a required verification target absent from CI
   even when the existing verification targets all pass.
   Reconcile [optimizer obligations](../../../verification/lean/KioSurface/Optimization.md)
   with every pass in the active sweep and its child mode. Verify the
   statement for firing and declining, including intermediate annotations.
   Check the assumptions of the Lean proofs against the Rust guards.
   Distinguish the supplied facts in the small native trees from the
   analyses that must establish those facts on live inputs.
   For [backend emission](../../topics/emit.md#backend-proof-obligations),
   check names and uses, evaluation order, optimization firing and behavior,
   declaration agreement and captured bindings on every applicable host.
   Trace each model premise through the current renderer and runtime.
   Check new backends and modes against the existing obligations. Then
   start from each changed proof and identify all applicable production
   paths independently of the emitter map. Flag omissions, unjustified
   exclusions and reused proofs with unverified premises. In automatic
   comparisons, remove a required observation, replace it with a duplicate
   from another mode and add an unexpected one in separate trials.
   Each must fail for the affected example.
   For [name conversion](../../../verification/lean/KioSurface/BackendSpelling.lean),
   compare the accepted spelling, casing and path split with the actual
   Rust operations. Distinguish exact spelling from equality under native
   lookup. Include affixes, digit runs and internal separators. Check
   complete module keys and challenge collisions between direct and
   escaped names, including across different choices of the escape rule.
   Where names can be shared, compare the overlap predicate with the
   emitted constraints and check a conflict with a later owner of the key.
   For [inherited members](../../../verification/lean/KioSurface/Backend.md#inherited-java-methods),
   derive the native signatures after grouping, erasure and unit elision.
   Check both directions of the binding. Implement a provider and call
   the generated exports. Exercise a conflicting signature and a legal
   overload. Check which method actually runs when an ordinary name
   occupies the fallback, then add that name in a later sealed version.
   For [Swift getters](../../../verification/lean/KioSurface/Backend.md#when-two-swift-getters-can-apply),
   check the path used in the claim, requirements, type and body. Include
   a nominal tail, two siblings and a product in the last field.
   Recheck the number of distinct fallback keys after normalization.
   For [bounded names](../../../verification/lean/KioSurface/BackendBounded.lean),
   subtract all fixed parts of the native filename. Check the transition
   to numbered stems, changes of digit width and any compact alphabet.
   For a bounded alphabet, test the first and last key at each width,
   saturation of the count and the final representable ordinal. Mutate
   the initial and subsequent alphabets independently.
   Exercise truncation collisions in bounded namespaces, exhaustion and
   preservation of surviving names. Compare both allocation passes and
   the order of failures with the production allocator.
   Check lookup from the use back to the declaration, including every
   qualifier. Challenge a local hiding a global and two exchanged uses
   that still name valid declarations. Check surviving bindings again
   after an extension.
   Reconstruct [a generic execution with host requests](../../../verification/lean/KioSurface/Backend.md#resuming-a-generic-body).
   Locate each saved callee, each type stage that can produce an effect,
   the host slot and the use of the response. Check that the protocol
   starts from the public declaration and the actual body independently.
   [Replay a linked call](../../../verification/lean/KioSurface/Backend.md#replaying-calls-from-a-linked-client)
   with a closure as the reply. Reverse the import order and keep two
   equally typed providers distinct. Check every call and argument,
   including the first call after the reply. Withhold replies in turn.
   Require exactly the calls through the unanswered request, without
   a fabricated result. Check that replay rejects extra replies even
   when all correctly matched transcripts still pass. Start with a
   successful [machine run](../../../verification/lean/KioSurface/BackendReplay.lean)
   and recover the source calls without assuming their order or result.
   Return a pair where the caller expects unit. Check that the machine
   accepts it and the host contract rejects it. Move the provider
   inside the returned closure's captures. Adjusting its slot should
   preserve the trace. A stale slot must expose the other provider.
   For a [generic carrier](../../../verification/lean/KioSurface/Backend.md#keeping-the-same-generic-carrier),
   compare the declaration, specialization and actual use. Exercise nested
   binders, repeated captures of a shared node and a partial constructor.
   Check the full identity behind any bounded host spelling.
   For [inside-out construction](../../../verification/lean/KioSurface/Backend.md#closing-a-rust-callback-one-binder-at-a-time),
   test both a captured outer binder and an unused one. Change a leaf
   and reverse a product in the renderer. An expected result computed
   by that same renderer can miss both faults.
   Reconcile [body composition](../../../verification/lean/KioSurface/Backend.md#composing-an-expression-body)
   with every live routed form. Trace both success and a failing prefix
   through temporaries, payload bindings and captured code. Swap two
   serializer tags and require detection even with an unchanged tag set.
   Remove an arm from one route while leaving it on another. Check that
   a nested use of the same form cannot mask the omission.
   For [Rust callback storage](../../../verification/lean/KioSurface/Backend.md#rust-callback-storage),
   check the generated type grammar against the span boundaries and
   matching-angle proof. Include nested arrows, literal text that looks
   like code, qualified user names and shared calls across threads.
   For [package delivery](../../../verification/lean/KioSurface/Backend.md#delivering-the-emitted-package),
   check destination keys, write order, tree framing and the compiler
   API comparison through an actual cache hit. Distinguish input key
   completeness from detecting changed output. In the delivered public
   scope, compare the complete lists of exports in the declaration and
   implementation with the current owners. Add an extra method without
   changing any expected call. Also try a duplicate and a withdrawn key.
   Check [numeric conversion](../../../verification/lean/KioSurface/Backend.md#carrying-a-numeric-value-into-a-host)
   from the selected role to the native reader. Require strict midpoint
   controls as well as sign, overflow and subnormal witnesses.
   Compare [string renderers](../../../verification/lean/native/backend.rs)
   with the emitter inventory. Verify that each escape ends before
   the next character. Challenge a following digit, a control forbidden
   in source and an escape split across two host chunks.
   Check [loop transfers](../../../verification/lean/KioSurface/Backend.md#returning-control-to-the-loop)
   on each side of a cutoff. Challenge an immediate resume, a retained
   frame across turns and a missed host wait. Trace a fresh driver from
   an escaped closure as well as a saved continuation.
   Check [product selection](../../../verification/lean/KioSurface/Backend.md#projecting-a-product)
   at two widths on the same input. Trace the declared slot type and the
   actual retained tail, including a named field and an effectful target.
   Decode the [rendered dispatch](../../../verification/lean/KioSurface/Backend.md#checking-the-rendered-branches)
   for every emitter. Check the bound, binder and body of each arm. Change
   a case label or pass the wrong payload without changing the arm count.
   Require the comparison to fail. Check concrete host execution separately.
   For [delivered dispatch](../../../verification/lean/KioSurface/Backend.md#from-nested-calls-to-delivered-dispatch),
   rotate callbacks with identical types. Check the first and last bindings,
   uses and returned result in every output, including JS and TS separately.
   Try shadowing the result with an arm temporary. Keep the dispatch
   intact and redirect one public callback or change the binding of the
   exported name. Require the reader to catch the change in each host.
   Also try bypassing a correct match, changing the result after it
   returns or replacing the type information on the way to the call.
   Check the generated order across execution groups. Trace a callee
   that returns a closure, an effectful type application before a value
   argument and the preserved prefix when a host operation fails.
   Trace [staged operands](../../../verification/verus/either-tail-capture/argument.md#staging-the-three-operands)
   from the original packet through the let fold to the collector.
   Compare the [argument classifier](../../../verification/lean/native/solver.rs)
   on direct, wrapped and computed products. Try a product in the final
   slot, incomplete type arguments and a qualified lookalike. Check
   that a failing middle operand suppresses later effects.
   For facts inherited through calls, check the direct seeds and edges
   separately from propagation. Compare the production loops with the
   proof on cycles with and without seeds. Trace partial calls and
   closures through the collectors.
   Check that independent constraints stay distinct.
   Follow a typed call through [generation and linking](../../../verification/lean/KioSurface/Formation.lean).
   Challenge owner lookup with a key that is also a different owner’s identity.
   Check for missing and extra owners in the requests and the delivered files.
   Try a bad load, a missing or surplus operand and a reference to the
   wrong implementation. Check the actual target's binding and argument
   conventions as well as the model's.
   Check [nested calls](../../../verification/lean/KioSurface/PackageCalls.lean)
   with noncommuting substitutions and same-typed values. Redirect a call,
   then suppress entry on both sides. Require the lookup proof to fail
   even when the two resulting traces agree.
   For serialized nominal identities, vary path length, repeated names
   and casing. Swap payloads across modules without changing the set of
   keys and check that the comparison notices.
   Check immediacy, purity, freshness and binding use independently.
   For [purity](../../../verification/lean/KioSurface/Optimization.md#when-evaluation-can-skip-an-operand),
   compare both Rust queries with Lean. Try a pure declaration that
   invokes an unsafe argument, a captured host and a shadowed pure
   name. Distinguish inability to reach a request from termination.
   For linked calls, swap two imports of the same type. Check that
   purity follows the resolved definition, including at specialization.
   Exercise returning and invoking the same callback separately.
   For a [tail continuation](../../../verification/lean/KioSurface/Backend.md#recognizing-a-continuation),
   check the signature, unqualified scrutinee and each handler at the
   entry to the capture proof. Query inner and outer nodes in both
   orders. Inspect every saved answer before asking the next question.
   Follow the collector into the production capture query on both a hit
   and a miss. Verify initialization, preservation through recursive
   arm construction and clearing before node identities can be reused.
   Follow [each arm](../../../verification/verus/either-tail-capture/argument.md#from-an-arm-position-to-its-body)
   into its body. Check the binding in scope during recursive recovery,
   including the difference between staging a function and applying it.
   For [Boolean dispatch](../../../verification/lean/KioSurface/Backend.md#boolean-control-flow),
   trace the recovered operands through the backend. Challenge the same
   bound name and identical calls, the identity of a skipped operand,
   failures in either producer and the premises of literal folding. Check
   the extracted staging postconditions and native classifier comparison.
   Identify the [literal and truth operations](../../../specs/backends/README.md#literal-construction-and-truth-tests)
   used at each backend. Check the pure, total conversion premises against
   its host guidance. Flip a literal condition and exchange factories while
   preserving the selected thunk. The trace must distinguish their order.
   Treat adapter call counts in instrumentation for provider routing or
   validation as evidence about that implementation. Do not rely on them
   as observable program effects.
   For sum dispatch, check the full, captured and partially flattened
   chains. Check the production lookup against the actual arm count.
   Verify that the last arm keeps the whole remaining sum and that
   a wrong handler fails a host check even with an unchanged Lean model.
   Repeat across successive stops. Count tag reads separately from
   inspections inside factories and check the traces of unselected
   handlers whose factories still have to run.
   For erased calls, check the declaration, the executable return binding
   and the result conversion independently. Challenge two distinct type
   parameters sharing a carrier. Follow the result after instantiating a
   parameter with a function. Check that a wrong return fails even when
   the published declaration is unchanged. Repeat with just the declaration
   changed. Check that the [projection readers](../../../verification/lean/hosts/projections.rs)
   account for each backend and follow the actual bindings and conversions.
   Compare real builds across withdrawals and reintroductions. Use a
   pair of names with one preferred host spelling and distinct results.
   Verify the effect of removing the signature record on the same source.
   Require the observed count of leading type applications and the
   identity of the returned argument, even when all arguments have one
   type. Insert a reassignment between two correct steps of an adapter.
   Require the comparison to reject it. Check a missing and an extra
   application in the model.
   Skip a type application without changing the signature or return
   binding. Check the caller, the callee it invokes and any captured
   witnesses, including all supported storage modes.
   Hold the signature, stage count and selected argument fixed. Change
   just the stored type or the type used for recovery. For native type
   witnesses, disturb packing, construction and invocation separately.
   Check that the comparison detects each change and run a client with
   distinguishable argument types and values.
   For serialized bodies, redirect a binding between storage and loading
   without changing the stored literal. Check every factory and confirm
   the reader catches the change.
   Keep every method intact and break package construction. Check that
   the reader notices an extra required argument, a missing factory or
   a receiver attached to the wrong package wherever applicable.
   Check [name grouping](../../../verification/lean/KioSurface/Backend.md#partitioning-the-allocation-history)
   through the last candidate tried. Compare grouped replay with the
   whole scope after removals and changes to reserved or forbidden keys.
   Check the recorder against [complete generations](../../../verification/lean/KioSurface/BackendHistory.lean).
   Challenge the [allocation bound](../../../verification/lean/KioSurface/BackendHistory.lean)
   with a replacement that needs a withdrawn owner's only key. Reconcile
   every owner across assignments and failures. Drop a failed request
   and check that the inventory proof rejects the apparent success. Derive
   successful allocation before applying a conditional lookup proof.
   Try renewing an unchanged claim in the same generation as a higher
   priority addition. Inspect every prefix, including the provisional one.
   Replay a saved caller after an unrelated export loses its key to
   another owner. Check that the argument covers just the owners used
   by the caller. Withdrawing a used owner must invalidate that premise.
   Change a body under the same sealed signature. Check both the old
   caller's public type and the result from the new implementation.
   For [checked host calls](../../../verification/lean/KioSurface/Backend.md#checked-host-calls),
   swap two keys while keeping their inventory intact. Check the callee,
   domain groups and result node at the point where each key is used.
   For a [hidden payload](../../../verification/lean/KioSurface/Backend.md#calling-the-continuation-of-a-hidden-payload)
   trace each stage through packet construction and consumption. Check
   reified witness order, handler identity and restart after a reply.
   Drop the enclosing call in a control. The first request should still
   match but the next observation must expose the missing call.
   Follow the [public entry point](../../../verification/lean/KioSurface/Backend.md#from-the-package-entry-point-to-a-call)
   to the declaration and body. Break the route while preserving the files.
   Require a failure for that edge. Check every applicable layout and name
   the native reader assumptions that remain. For object exports try
   shadowing the receiver in a wrapper and replacing a property after
   construction or with a spread. Keep the original definitions intact.
   For [lexical renaming](../../../verification/lean/KioSurface/Backend.md#from-a-shadowed-source-name-to-a-native-reference),
   recover the nearest owner independently before and after renaming.
   Include later occupied names, inserted heads and the scope of a let
   initializer. Keep two closures live with distinguishable captured values.
   For [Java stage lookup](../../../verification/lean/KioSurface/Backend.md#looking-up-a-generic-stage-in-java),
   verify registration through the last partial block. Trace both a
   shared plan and two stages with different result types. Alter one
   registration while keeping the serialized body unchanged.
   For [effectful calls](../../../verification/lean/KioSurface/Backend.md#declared-results-of-effectful-calls),
   trace each slot through argument and return conversions at distinct
   types. Repeat with the same type and distinguish the values by their
   effects. Include failure before the last argument.
   Follow a [returned function](../../../verification/lean/KioSurface/Backend.md#using-a-function-returned-by-a-package)
   from its public type through the actual invocation. Check argument
   order, heap changes and independent captures on interleaved calls.
   For [export lookup](../../../verification/lean/KioSurface/Backend.md#joining-a-public-name-to-a-body)
   check both the preferred spelling and any fallback through native lookup.
   Verify the requests supplied to the allocator. Changing a reserved
   preferred name to its first escape before allocation can exchange
   two public spellings while preserving distinct keys and correct calls.
   Require a client that detects such a swap in each affected scope.
   A proof that private keys are unique cannot establish the spelling or
   usability of the public declaration. Exercise the same spelling family
   across a sealed change. Check equal signatures with different behavior.
   Reorder the definitions, change only bodies and verify the observed
   binding for every host.
   For callbacks, trace the saved binding in each ownership mode.
   Check [closure creation and entry](../../../verification/lean/KioSurface/Backend.md#saving-and-resuming-a-closure)
   against the lexical slots. Challenge a hidden shift of a host slot,
   a type stage consuming an argument and a discarded continuation. Check
   that creation preserves earlier handles. Exercise a relay that both
   owns a binding and saves another callback. Re-enter a prior instance
   through that relay. Challenge a fresh allocation and the order of
   the saved wrappers independently. Check nested result checks, per-instance observations and
   cleanup on failure against the actual wrapper loop.
   For a sum containing a callback, drop the reads of the alternative and
   payload independently on both the input and the forwarded copy. Check
   that each omission lets a corresponding invalid call succeed.
   State where the evidence stops. Flag claims of whole-program verification
   based on a fragment or a declaration.
   For [folds](../../../verification/lean/KioSurface/Fold.lean), trace
   [extraction](../../../verification/lean/KioSurface/Extraction.lean)
   independently of the continuation. Compare the reflected and projected
   paths with Lean, including blocked heads, mixed spines, argument order
   and the first non-binder. Check that the production view supplies the
   required identities and preserves their bindings. Check the extracted
   first and resumed Rust calls against Lean, including the zero case,
   argument order, suffix, earlier faults and a fault inside a callback.
   For [branch callbacks](../../../specs/formal/macro-termination.md#branch-callbacks-and-residual-expressions),
   check initial states, the extracted continuation and its decreasing
   bound. Distinguish constructing a residual from invoking its operands.
   Count direct applications per attempt and across any proof retry.
   Follow [operation guards](../../../verification/lean/KioSurface/Operation.lean)
   through both finish paths and unwinding. Compare the first fault with
   the complete event history, including another live thread and another
   operation using the same evaluator. Check the origin and growth of
   each reflected arity against the representability bound.
   Check both the successor and the arguments consumed. A qualified
   head must bypass a same-spelled local binder. Challenge the canonical
   fallback as well as the arithmetic.
   For [binding preservation](../../../specs/formal/prime.md#71-binding-preservation-for-ordinary-names),
   check both front ends on admitted and conflicting headers. Compare
   the visibility operations and the host identities observed after
   evaluation. Include provider growth and independent caller imports.
   With the original references, derive success of the second lookup
   and compare the ordered sequence of identities and types. Test
   adding and reordering references separately.
   For [alias members](../../../specs/formal/prime.md#72-following-aliases-to-newtype-members),
   trace each edge from its defining scope. Check the Rust index and
   suffix cache in different orders, including cycles, missing targets
   and equal arities with different kinds. Vary the alias, terminal
   member and bridge visibility separately. Verify the owner and hidden
   witness order through an independent use of the terminal declaration.
   For [equivalence checking](../../../specs/formal/equiv.md), compare the
   extracted grouping loop and argument cursor with Lean. Check original
   arm indices, fault priority and the final packet boundary. Make two
   closures fail with different measures and add a later arm that fails
   during evaluation. Verify which fault wins and whether its span belongs
   to an arm or the claim, with and without that later arm. Challenge
   a nonfinal pair and a nested application. Review the class relation
   independently of the partition proof.
   For [verdict reuse](../../../verification/lean/KioSurface/EquivReplay.md),
   follow the defining scope of each delayed call. Change a private body
   and compare hits, output and exit status with fresh evaluation on both
   sides of a passing verdict.
   For symbolic cases, compare branch payloads in both orientations,
   including a nested exchange of operands. Check restoration after
   success and failure. Distinguish a renamed binder from a captured
   payload and require the same base for both product projections.
   For the [editor](../../topics/language-surface-tooling.md#editor-proof-obligations),
   enumerate requests and actions from dispatch. Trace each handler from
   the current source and compiler index through the modeled decision to
   the protocol response. Check both directions of completion filtering
   and distinguish diagnostic fixes from behavior-preserving refactorings.
   For the [REPL](../../topics/language-surface-tooling.md#repl-proof-obligations),
   enumerate commands and session changes from dispatch, including bare
   expressions, automatic reload and browser operations. Test a first command
   after a same-timestamp edit, a file addition and a deletion. Follow source
   reads and both purity attempts through failed loads and recovery.
   Break a scratch prerequisite on a valid save, keep an independent
   definition working and restore its callers. Visit a module that scratch
   imports, then import scratch and exercise its type identity. Check
   conflicting aliases both at the prompt and after a save.
   Check the wrapper search across counter wraparound, an occupied
   spelling in the module and an unresolved one in the query. Reject a
   retry on the first overlay or loss of the second diagnostic.
   Check each new feature against the relevant Lean and Verus statements
   and written premises. Include a residual that can simplify around an
   opaque host operation.
5. Report three judgments for each obligation. How much of the specified
   guarantee does the proof statement cover? Does the argument establish that
   statement? Where does the current implementation meet its premises and
   implement the modeled rules? Cite the contract or internal consumer, the
   proof, and the code supporting the respective judgments. Identify any
   uncovered case, missing evidence or concrete contradiction under the
   judgment it affects.
   Cross-reference relevant findings from other audits and identify what
   independently found or confirmed each issue.
