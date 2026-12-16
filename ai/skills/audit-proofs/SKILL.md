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
   For caches, compare the live reuse paths with the cases actually exercised
   by applicable verification targets. A checked helper can have a caller
   that bypasses it. Trace both a cache hit and an invalidation or stale result
   through the consumer. Report a new cache missing its required proof, an
   uncovered assumption, or a required verification target absent from CI
   even when the existing verification targets all pass.
   For [backend emission](../../topics/emit.md#backend-proof-obligations),
   check names and uses, evaluation order, optimization firing and behavior,
   declaration agreement and captured bindings on every applicable host.
   Trace each model premise through the current renderer and runtime. State
   where the evidence stops, including any unsupported claim of whole-program
   verification from a fragment or a declaration.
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
