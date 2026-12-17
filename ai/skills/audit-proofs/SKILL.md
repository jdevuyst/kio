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

1. Start with the [proof index](../../../PROOFS.md) and follow each entry to its evidence. Check the written arguments and the executable Lean and Verus subjects in the reverse direction as well.
   Confirm that the standalone suite and CI check the same releases and
   that setup owns provisioning. Exercise missing-tool behavior after changes.
   Trace each proof from the suite entry point. Look for Lean modules outside
   the checked imports, theorem dependencies missing from the axiom review,
   and Verus bodies replaced by assumed contracts. Check that a negative
   control fails at the intended obligation. A broken harness can also exit
   with a failure.
   Record one entry for each obligation, including ones whose proof is missing.
   Independently read the current contracts and inspect the implementation for
   decisions that rely on an invariant, such as skipping evaluation on a cache
   hit or accepting a recursive call. Cross-check these claims against the
   inventory to find obligations never listed. For each gap, identify which
   argument or check could establish it using the [authoring guidance](../../topics/specs.md#proof-obligations).
   In the other direction, identify the current consumer of each proof and
   what it establishes beyond its assumptions. Flag abandoned or duplicate
   arguments, circular proofs, and checks that merely restate a guard while the
   real question is whether its inputs satisfy it. Recommend removal,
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
   For [result context](../../../verification/lean/KioSurface/Ordinary.md#offering-a-result-before-the-first-operand),
   follow the first candidate, retries, remaining macro stages and nested
   goals or placeholders. Compare the Rust guard with Lean and check the
   actual quoted type and specialization point in emitted Kio′.
   For [structural recursion](../../../specs/formal/macro-termination.md),
   trace both entry points through the extracted loops. Check that each
   observation has the same meaning in the evaluator, Verus and Lean.
   Distinguish alias resolution from direct and nested projected values.
   Follow formal, alias and binder contexts through the reflected walk.
   Check [expansion](../../../verification/lean/KioSurface/AliasExpansion.lean)
   at higher kinds. Verify declaration order, restoration of each
   argument's scope, transfer of extra operands and protected variables.
   Use a repeated formal and a discarded argument in both fuel positions.
   Check the actual reported measures as well as the descent verdict.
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
   For [name conversion](../../../verification/lean/KioSurface/BackendSpelling.lean),
   compare the accepted spelling, casing and path split with the actual
   Rust operations. Distinguish exact spelling from equality under native
   lookup. Include affixes, digit runs and internal separators.
   Where names can be shared, compare the overlap predicate with the
   emitted constraints and check a conflict with a later owner of the key.
   Recheck the number of distinct fallback keys after normalization.
   For [bounded names](../../../verification/lean/KioSurface/BackendBounded.lean),
   subtract all fixed parts of the native filename. Check the transition
   to numbered stems, changes of digit width and any compact alphabet.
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
   Check the generated order across execution groups. Trace a callee
   that returns a closure, an effectful type application before a value
   argument and the preserved prefix when a host operation fails.
   Trace [staged operands](../../../verification/verus/either-tail-capture/argument.md#staging-the-three-operands)
   from the original packet through the let fold to the collector.
   Check immediacy, purity, freshness and binding use independently.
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
   the published declaration is unchanged.
   For callbacks, trace the saved binding in each ownership mode. Check
   that creation preserves earlier handles. Exercise a relay that both
   owns a binding and saves another callback. Re-enter a prior instance
   through that relay. Challenge a fresh allocation and the order of
   the saved wrappers independently. Check nested result checks, per-instance observations and
   cleanup on failure against the actual wrapper loop.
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
   Follow [operation guards](../../../verification/lean/KioSurface/Operation.lean)
   through both finish paths and unwinding. Compare the first fault with
   the complete event history, including another live thread and another
   operation using the same evaluator. Check the origin and growth of
   each reflected arity against the representability bound.
   For [binding preservation](../../../specs/formal/prime.md#71-binding-preservation-for-ordinary-names),
   check both front ends on admitted and conflicting headers. Compare
   the visibility operations and the host identities observed after
   evaluation. Include provider growth and independent caller imports.
   For [equivalence checking](../../../specs/formal/equiv.md), compare the
   extracted grouping loop and argument cursor with Lean. Check original
   arm indices, fault priority and the final packet boundary. Challenge
   a nonfinal pair and a nested application. Review the class relation
   independently of the partition proof.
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
   expressions, the watcher and browser operations. Follow actual source
   reads and both purity attempts through failed loads and recovery.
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

The default Tier 5 pass reviews the arguments and existing evidence. Use the
[full-audit procedure](../audit/SKILL.md) to settle the scope of any expensive
optional prover or model-checking runs. An audit in report mode records
findings; apply the umbrella's fix mode when authorized.
