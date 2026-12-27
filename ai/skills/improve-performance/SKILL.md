---
name: improve-performance
description: Investigate and fix Kio performance regressions or choose measured improvements during a time- or token-budgeted performance pass.
allowed-tools: Read, Grep, Glob, Bash, Edit, Write
---

# Improve performance

For a regression, establish when the workflow was faster. A release review normally compares with the previous published release. For a single change, its parent or a known-fast revision can isolate the cause. Aim to restore the previous release’s performance on comparable workloads within normal variation. Use the maintainer’s baseline and goals when specified.

Measure each proposed repair against the same workload immediately before that repair. For work with no known regression, the current unmodified checkout is the starting point. When a feature adds necessary work, measure its cost separately. Pursue plausible causes within the delegated scope and budget. Bring a material residual slowdown to the maintainer when accepting it or expanding the work needs a decision.

## Scope and budget

For an open-ended request such as “Use four hours to improve performance,” choose from recent changes, recorded slowdowns and common expensive workflows. Ask about focus if the answer would change your choice. When the maintainer delegates that choice, proceed. Give known regressions priority.

Size the work to the time or tokens available and reserve enough for validation and reporting. Near the end of an approximate time budget, finish the experiment already underway, including an in-flight warm gate, and decide whether to retain the change. Honor explicit hard limits. Report actual elapsed time for a time box, any incomplete evidence, and promising follow-ups. A measured negative result can close one experiment and free the remaining budget for the next opportunity.

## Choose what to fix

Read the relevant diff alongside the timings. Identify which operation grew more expensive, how often it runs, and what changed along that path. Reproduce the slowdown with the smallest real workload that exercises it. If checking a package slowed down, run the two compilers on the same package and inspect the changed compiler passes. If a gate slowed down, separate time spent compiling Kio, running Kio, building generated code, and waiting for other jobs.

Prioritize regressions introduced by the changes under review. Investigate a recorded slowdown even when the overall gate got faster. Also pursue worthwhile improvements where the evidence leads, including in CI. For example, a test runner may check the same unchanged input twice. Establish which work can be reused and which independent check still needs to run.

### Choose a workload from the diff

Trace each relevant change to the work it can make slower. A release comparison can use focused benchmarks or a representative sample of cases, host languages and toolchain versions. Include known regressions and expensive cases alongside ordinary use. Choose the sample before looking at the results. Run the same work on both revisions and check the actual assignments.

- **Compiler and tools.** Time the affected operations, such as checking a package after an edit, requesting completion or emitting a target. Separate cold work from cache reuse.
- **Generated code.** When a change can affect what runs in the host, compare the generated programs on the same inputs. For a shared optimization, cover the affected backend families. For an emitter change, include that backend. Measure the public API in the host, separating execution from host compilation and startup. Check the results and observable effects. If the emitted files are byte-identical with the same host dependencies and build settings, record that evidence for those cases and skip duplicate runtime measurements.
- **CI.** Measure scheduling, tool preparation and the test harness when those paths change. A claim about total gate time requires timing the whole gate.

For a compiler or generated-code comparison, omit unrelated work such as proof checking, website builds or linting from the timed workload. Use the relevant commands or corpus drivers directly. Record the selection, exclusions and limits of the comparison. Required correctness checks and release gates still run separately.

### User stories

Choose the workflows affected by the change. Describe the starting state, what the person does and when they receive a useful result. Use another concrete workflow if these examples miss the wait under investigation.

| Workflow | Observable measurement |
| --- | --- |
| Run a project command | Time an ordinary invocation on an otherwise idle machine until its result is usable, for example a checked package or rendered documentation after an edit. Use a representative multi-module package for claims about core compiler use. Specify whether the run is cold, warm or after an edit. |
| Act on an error | From invoking the compiler or starting a failing test or CI run, time the first actionable error visible to the person waiting. Record completion separately when other work continues. |
| Open a project, edit or request information in an IDE | Time the action to the first usable answer for the current inputs, such as a typed hover, completion or a diagnostic for the edited document. |
| Evaluate at the REPL | Separate launch to a usable prompt, first edit to live feedback (including worker startup), and submission to a value or diagnostic. Check a replacement edit while work is pending. Count analyses on Enter with and without a ready result for the current input. |
| Build and use a package in a host | Time the affected stage of emitting code, compiling it with the native toolchain, or calling the generated public API. |
| Change a backend and run its corpus | Use the same cases and native toolchain. Distinguish worker waits, native compilation, host startup and execution. Compare first and repeat builds when investigating reuse. |
| Rerun release CI | For total gate time, compare warm runs of `kio-ci test run`. For a slower suite, replay the affected work. Match actual execution and cache reuse. |
| Edit the compiler or tooling and rerun CI | Start warm, make a representative edit and time the next gate, including the resulting rebuilds and cache invalidations. |

## Repair and verify

Implement the fix where the extra cost arises. Check that the affected operation still produces the intended result, including diagnostics, generated code, and test coverage where relevant. When new behavior has an inherent cost, distinguish that cost from avoidable repeated work.

Look for independent work that can use idle cores and repeated work that can safely be reused. For runner changes, exercise the same cases and backend behavior within the shared resource budget. For emitter or generated-code improvements, measure the host user's build or call. If a change shifts work elsewhere, measure the competing wait too. Eager parallel work, for example, can speed a valid build while delaying the first diagnostic on invalid input.

Consider available cores and memory independently. For example, a compiler may have many cores available but too little memory for a copy of the input per worker. When either resource could change the tradeoff, compare the affected workflow with contrasting capacity on that resource. Another machine or an effective process limit can supply the comparison. Record what was available, the time the user waited and, when memory matters, the peak memory of the participating processes together. Limit conclusions to the conditions exercised. See [machine shape and contention](../../topics/local-performance.md#machine-shape-and-contention) for CI measurements.

For a new or changed performance cache, verify the production reuse and invalidation decisions with Verus. Compare cached and fresh results and diagnostics after relevant input changes. Identify any premises outside the proof and the evidence for them. See the [proof audit](../audit-proofs/SKILL.md).

Measure before and after on comparable inputs. Match build profiles, toolchains and cache conditions where they matter. For a sampled gate, check which cases and backends actually ran. Repeat a noisy measurement before attributing the difference to the change. Remove experimental complexity that fails to demonstrate a benefit.

For each retained change, report who benefits, the measured effect on that operation and any remaining slowdown. A phase timing supports a claim about that phase. A whole-command or host-runtime claim needs a measurement at that boundary. Use a broader run when needed to establish the end-to-end effect. When asked for diagnosis only, present the cause and proposed repair before editing.

See [local performance guidance](../../topics/local-performance.md) and [local CI guidance](../../topics/local-ci.md) for running the measurements.
