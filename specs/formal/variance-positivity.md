# Variance and recursive positivity

Kio checks the position of each occurrence of a member of a recursive component. An arrow domain reverses the position. A second domain reverses it again. Two different members that each appear negatively in the other's payload both fail the check. The check starts at the root of each declaration. [Strict positivity](prime.md#25-strict-positivity)

## Signed occurrences

Associate a set of signs with each variance. Phantom admits neither sign, covariant admits positive, contravariant admits negative, and invariant admits both. The following statements hold for every modeled finite payload and every assignment of variances to its operator slots.

| Lean theorem | Statement |
| --- | --- |
| `join_iff`, `compose_iff` | Join is union of signs. Composition admits a sign exactly when it is the product of a sign from each operand. An empty set on either side gives an empty product. |
| `infer_iff` | Bottom-up inference admits sign `s` exactly when there is a path of that sign to a marked occurrence. The path records the identity of the occurrence's member. |
| `check_iff`, `group_accepts_iff` | The top-down check from positive succeeds exactly when no negative path reaches any marked member. The group passes exactly when this holds for each payload separately. |

Mark occurrences of one resolved formal parameter to infer its variance. Mark occurrences of any nominal in the current recursive component to check positivity. Constants and other resolved identities contribute no path. The model represents sums and products by two positive positions, and functions by a negative domain and positive result. A binder preserves the body's position once its bound names have been resolved. Application preserves the occurrence of its head and composes each argument with its slot variance. When computing the variance of an applied abstract parameter, its head occurrence also contributes invariance. A roleless host or an abstract constructor gives an unknown argument slot. For a recursive member directly inside such a slot, `unknown_slot` proves that only a phantom enclosing position can pass. [Occurrence proofs](../../verification/lean/KioPrime/Variance.lean) · [Kio position rules](../../verification/lean/KioPrime/PositivityRules.lean)

## Parameter inference

There is one table entry per resolved local nominal parameter. A row computes its contribution from the current table and joins those signs into its own entry. Later rows in a sweep see the earlier writes. Imported slots use their supplied provider summaries. The bottom table starts with two missing signs per entry. Each changed update adds at least one sign. Thus a table with `n` slots permits at most `2n` strictly increasing updates. A final sweep detects stability.

`infer_mono` proves that adding signs to slot summaries can only add signs to inferred occurrences. `inferTable_stable` proves that no individual row can change the returned table. `inferTable_least` proves that this table is included pointwise in every same-length table closed under all the rows. The general sweep proof admits any fixed visit order covering the slots. A test places a reference to a contravariant parameter before the row that establishes its sign. That sign must propagate back on a later sweep. [Finite iteration](../../verification/lean/KioPrime/VarianceTable.lean) · [Instantiation on Kio slots](../../verification/lean/KioPrime/PositivityRules.lean)

## Semantic consequence

`denote_order` relates the interpretation of a payload under two assignments to its recursive members. A positive path requires the old member interpretation to be below the new one. A negative path requires the reverse relation. Each interpreted constructor must respect the directions declared for its slots. The proof works by induction on the payload and reverses the two assignments when descending a negative position.

`positive_monotone` consequently proves that pointwise enlargement of the recursive members enlarges the interpretation of every accepted payload. `group_leastFixed` applies this to a simultaneous family of payloads. In a partially ordered candidate space with arbitrary greatest lower bounds, there exists a family `X` such that each payload interpreted at `X` equals its corresponding member of `X`. Every family closed under the same payload operators contains `X` pointwise. The proof takes the pointwise meet of the closed families and proves equality in both directions. The arrow lemma checks contravariance in the set of admissible arguments and covariance in results for an arbitrary application operation. The witness lemma checks inclusion under universal and existential quantification. [Semantic monotonicity](../../verification/lean/KioPrime/Variance.lean) · [Simultaneous fixed point](../../verification/lean/KioPrime/PositiveFamilies.lean)

The [normalization proof](normalization.md#resolved-operations-and-recursive-types) instantiates this result with indexed families of reducibility candidates. It supplies the meets and checks that they preserve the variance constraints on the indices. A recursive application can change the index. The abstract proof requires each operator to respect its slots. For [resolved trees](normalization.md#deriving-the-recursive-equations), Lean derives this property and the candidate equations from the computed rows and the occurrence checks. The [written argument](prime.md#5-strong-normalization) connects a well-formed module to this interpretation.

## Connection to the compiler

The [Rust checker](../../kio-rs/src/pass/typecheck_core/variance.rs) unfolds transparent aliases, resolves local and imported nominal slots, accounts for binder shadowing and determines the members of a recursive component. These operations supply the inputs to the Lean model. Its correspondence with the full Rust traversal, imported caches and resolution is a written mapping. The [proof driver](../../verification/lean/KioPrime/PositivityExamples.lean) exercises concrete declarations with the full and standalone compilers, including a double reversal, unknown and phantom slots, an indirect wrapper and negative occurrences across a mutual component. A separate [exhaustive comparison](../../verification/lean/check_variance.py) compiles the production Rust variance enum and its implementation unchanged. It compares the four acceptance decisions, sixteen joins and sixteen compositions with the Lean results.

With the [pinned Lean toolchain](../../verification/lean/lean-toolchain) on `PATH`, run `sh verification/lean/check.sh --model-only` from the repository root. The driver checks the theorem axiom lists and rejects controls that lose a double reversal or assume an unknown slot is covariant. With the core development environment, `sh verification/check.sh` also builds both Kio compilers and runs the Rust and source comparisons. [Proof environment](../../verification/README.md)
