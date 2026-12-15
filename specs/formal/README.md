# Formal semantics of Kio' and the Kio → Kio' boundary

This directory holds the formal companion to the prose specs in [`../`](../). Most pages here pin Kio'-level meta-theory (typing, reduction, equivalence); [`elaboration.md`](elaboration.md) is the page whose subject is the **surface-to-core boundary** — how a Kio surface program becomes a Kio' tree. The prose pages remain the contract; the pages here pin down the meta-theory the prose claims, as inference rules and proof sketches. The per-form semantics and soundness arguments of the reference coercion-macro libraries (the algebraic and spine palettes, `match`, `derive`) are not language meta-theory — they are documented as case studies of the executable proof-of-concept package those libraries live in; see [`../../docs/poc/macros.md`](../../docs/poc/macros.md) and [`../../docs/poc/optics.md`](../../docs/poc/optics.md).

The repository’s [proof index](../../PROOFS.md) links the guarantees below to written arguments, machine-checked proofs, and evidence about the compiler.

## Pages

| Page | Status | Subject |
|---|---|---|
| [`prime.md`](prime.md) | **Foundational.** Read first. | Kio' typing, reduction, type safety, strong normalization, decidability. |
| [`elaboration.md`](elaboration.md) | Builds on `prime.md`. | The bidirectional elaborator from Kio surface to Kio': two modes ⇑ / ⇓, source-bounded exact type-argument inference, shallow skolemization, positional type-args, no let-generalization, shared callable-layer selection for ordinary and user-macro calls, the named-callable registry for ordinary intrinsics, and the IR-preservation contract. Builds on PJ-V-W-S 2007. |
| [`equiv.md`](equiv.md) | Builds on `prime.md`. | The reduction strategy and equivalence relation `kio test` uses to discharge `equiv` items. |
| [Variance and recursive positivity](variance-positivity.md) | Builds on the recursive type rules in `prime.md`. | Signed occurrences, variance inference and the positivity check for recursive payloads. |
| [Strong normalization in Lean](normalization.md) | Builds on explicit typing and the positivity check. | Finiteness under arbitrary reduction, indexed candidate families and resolved primitive operations. |
| [Host-free evaluation](host-free-evaluation.md) | Builds on core type safety and normalization. | Closed CBV evaluation, executable dependencies and the bottom and loop corollaries. |
| [Macro termination](macro-termination.md) | Builds on core computability. | Composition of bounded callbacks, primitive termination and first-fault observation. |

## Reading order

1. **[`prime.md`](prime.md)** for the typing rules, reduction relation, and the meta-theorem statements.
2. **[`elaboration.md`](elaboration.md)** when you want the surface-to-Kio' bridge: how surface forms reduce to standard call shapes, how type-args are inferred at calls, why `let` neither narrows nor generalizes, and the IR-preservation contract that ties typing decisions to the later IR.
3. **[`equiv.md`](equiv.md)** when you want to know what `kio test` actually discharges.

## Pointers from informal specs

Each prose spec page that has a formal counterpart links here:

- [`../prime.md`](../prime.md) → [`prime.md`](prime.md)
- [`../language.md`](../language.md) § Type system → [`elaboration.md`](elaboration.md)
- [`../language.md`](../language.md) § Equivalence claims → [`equiv.md`](equiv.md)
- [`../cli.md`](../cli.md) § kio test → [`equiv.md`](equiv.md)

## Not formalized

The following Kio' / surface concerns have written-down prose but no formal companion. They are intentionally out of scope here; the prose specs are the contract.

- The **construction of module contexts**, including import resolution and the import-cycle rule. [`prime.md` § 2.7](prime.md#27-module-well-formedness) states module well-formedness relative to those contexts, and [§ 7](prime.md#7-open-world) gives the open-world argument; the detailed resolution rules remain in the prose module-system contract.
- The **codegen contract** for each backend (`../backends/`). Codegen is described at the value-shape and host-record level; nothing here commits to a specific operational semantics on the host side.
- **Source-level static rules** that are not type-directed (parse productions, naming conventions, `pub` visibility, import resolution). These are grammar / front-end concerns; the inference-rule presentation in `prime.md` assumes a well-formed elaborated tree as input.
- **Host items** beyond their declared signatures. Host operations are opaque in `prime.md` and `equiv.md`; their argument subterms still normalize. Whatever the host actually does is outside Kio's contract by design (see [`../prime.md`](../prime.md) § Host declarations).
