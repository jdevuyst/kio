# Implementation evidence

Implementation arguments, measurements and decision rationale, organized by
subject. Each record states what its evidence establishes and where the claim
stops; historical measurements are not guarantees for another version or
workload.

- [Kio host APIs in use](host-api-ergonomics.md) — what callers write, what their tools tell them and where they still need extra steps.
- [Backend decisions](backend-decisions.md) — implementation choices and their correctness arguments.
- [Backend performance](backend-performance.md) — generated-code and backend mechanism measurements.
- [Call-stack safety](call-stack-safety.md) — staged experiment, depth limits, host-interface changes, and measured costs.
- [CI performance](ci-performance.md) — test-runner scheduling, build preparation and harness measurements.
- [Compiler performance](compiler-performance.md) — checking, representation and language-tooling measurements.
- [Generation baselines](generation-baselines.md) — compiler selection, harness ownership, and bounded native compatibility validation.
- [Operator grouping](operator-grouping.md) — slot usefulness, structural grouping, and provider-independence arguments.
- [Explicit Kio′ type application](prime-type-application.md) — checked residual types, the explicit typing fragment and correspondence with the compilers.
- [Reflection and projected calls](reflection-and-projected-calls.md) — regression checks for specialization, export, structural measurement and returned blocks.
- [Verifying Rust with Lean](rust-verification.md) — what Aeneas and Anneal could establish about the compiler and where translation stopped.

These records support engineering decisions, not new behavioral authority.
The [specifications](../specs/) define the language and host contracts;
[formal companions](../specs/formal/) hold language meta-theory.
[POC case studies](../docs/poc/) explain library-specific arguments, and
[`ci/reports/`](../ci/reports/) contains executable reporting harnesses.
