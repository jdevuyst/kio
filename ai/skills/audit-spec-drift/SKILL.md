---
name: audit-spec-drift
description: Audit specification clarity for human technical readers and drift between compiler/backend behavior and its authoritative contracts
allowed-tools: Read, Grep, Glob, Bash
---

# Spec drift audit

`specs/` is the contract. ai/topics/specs.md is explicit: "Specified behavior is a contract; don't break it inadvertently." This skill finds places where the implementation has drifted from the spec — in either direction. Every implementation of a backend that exists in the audited tree must conform independently; see § 7.

Read AGENTS.md § Universal rules — Backend decisions propagate by semantic
applicability, ai/topics/specs.md and the index it links, and
[`ai/topics/emit.md`](../../topics/emit.md) § Decision record and propagation
gate before starting.

## Human-readable contracts

Apply `ai/topics/specs.md`'s "Write for human technical readers" rule to the
selected specifications. Read each page's prose and examples, checking defined
notation and terms, explicit conditions and exceptions, interpretable example
prerequisites, and the distinction between normative requirements, rationale,
implementation history, and validation evidence. Flag notes to self, AI-to-AI
handoffs, unexplained shorthand, and maintenance bookkeeping that obscure the
contract. Preserve formal precision and audience-appropriate technical detail;
specialized terminology alone is not a finding.

Apply [People and programs](../../topics/docs.md#people-and-programs): when
prose says a host, compiler or tool reads or learns something, distinguish the
actual automated mechanism from an action its developer must take. Flag hidden
configuration steps or unclear actors; ordinary technical shorthand alone is
not a finding.

Compare relevant explanations in `TERMINOLOGY.md` with the owning contract.
Flag misleading shorthand and meaningful missing distinctions under
[`docs.md` § Terminology](../../topics/docs.md#terminology); do not turn the
glossary into a duplicate specification. A genuine ambiguity needs a contract
decision, and glossary wording cannot supply behavioral authority.

For a prose-focused request, keep the audit within that scope: consult linked
contracts or implementation evidence only to resolve a specific doubt. Do not
expand it automatically into the implementation comparisons below. Distinguish
meaning-preserving editorial corrections from missing, conflicting, or
ambiguous rules that need a contract decision; clarity work cannot settle or
rewrite normative behavior without authority.

## 1. CLI surface

Compare the `kio` binary's argument handling — `kio-rs/src/main.rs`, dispatching through the hand-rolled `kio_lang::run` in `kio-rs/src/lib.rs` (there is no clap) — against `specs/cli.md`:

- Every subcommand and flag listed in `cli.md` must exist in the binary with matching semantics.
- Check that `cli.md` covers every public flag, including the `check --timings` reports. Under AGENTS.md § Debugging, profiling and timing, internal probes such as `kio debug tokens` stay out of public specs. Check the spelling of each internal option and its documentation in agent guidance or code comments.
- Keep the internal `kio-prime` interface out of `cli.md`. Check that the shared signature history rules for `sig`, `check` and `build` agree with `versioning.md` and both compilers.
- Include binary-entry dispatch for `kio manual`, both normal and distribution
  builds, all advertised operations, help/streams/path errors/exit codes and archive
  formats. Verify the top-level offline pointer, whole-file manual targets,
  offline-first plus release-tagged web references, and that every printed
  manual path resolves in the actual bundle. Inspect help's contents/tree
  agreement and default-format extraction guidance through `audit-cli-output`;
  inventory/package/platform evidence belongs to `audit-bundled-docs`.

## 2. Exit codes

Compare `specs/exit-codes.md` against the actual exit codes the binaries return. Find every `process::exit`, `ExitCode::from(...)`, and error → exit-code mapping in kio-rs, and verify each category lands on the documented code. Tests that assert exit codes (`ci/src/checks/cases/` and `ci/src/corpus/`) should use the same codes.

## 3. Grammar

`specs/grammar.md` carries the canonical productions in three layers (Kio' / Kio surface / package files). Compare against the kio-rs parser (`kio-rs/src/pass/parser/`, `kio-rs/src/pass/lexer.rs`):

- Every production in `grammar.md` should be parseable.
- Productions the parser accepts should appear in `grammar.md`.
- The Kio' subset (productions tagged Kio') should match what `prime::lower` accepts.
- Identifier character classes and naming roles must agree across the canonical
  `IDENT` production, `language.md` / `prime.md`, the full and independent
  Prime lexers, and editor classifiers. In particular, do not let prose claim
  Unicode identifier characters while the grammar and consumers admit only
  ASCII.

This isn't a line-by-line diff — focus on shape: missing productions, ambiguous-looking productions, productions that admit syntax the parser rejects (or vice versa).

Apply [`language-surface-tooling.md` § Consistent syntax across
contexts](../../topics/language-surface-tooling.md#consistent-syntax-across-contexts)
to grouping parentheses. Inventory value/type entry points, including
configuration defaults and Kio-family file kinds; compare bare, grouped and
nested-grouped forms for the same accepted construct. Distinguish grouping from
argument-list, pattern and operator-grammar roles, and require contract evidence
for deliberate restrictions. Report incidental parser divergence and missing
specification separately; a consistency finding grants no contract-change
authority and does not imply all syntax must be redesigned.

Apply [`language-surface-tooling.md` § Readable
grouping](../../topics/language-surface-tooling.md#readable-grouping) to the
selected grammar and any proposed replacement. Check interactions between
boundary and chaining rules, including competing permissions, rather than
accepting parser determinism as the justification. Trace focused grouping and
formatter-meaning witnesses; separate definite contract violations from rules
that still need a design decision.

For fixed operators, check the complete definition-validity classification
against [the operator contract](../../../specs/language.md#operators), including
every position of a same-operator slot and opposing exposed chain directions.
Finite examples supplement the structural argument; they do not establish that
all ineffective slots are rejected. Verify leading extent is chosen before
operand admission, without retrying a smaller successful parse. At use sites,
compare explicit competing trees and their formatted forms, including closed
results nested under a leading-chain operator. For variadic brackets, derive
the mirrored frame from source before resolving its binding, and check native
type syntax, signed literals and grouped symbolic elements at that boundary.

## 4. Package files

Compare analogous fields across configuration, operator, macro and type
declarations by semantic role using the cross-context guidance above. Check
shared accepted syntax, optional absence/defaults, comment ownership and tooling;
distinguish existing references from newly declared names and collections.
Report incidental parser differences separately from deliberate contracts.

`specs/package.md` defines `<pkg>.pkg.kio` and the build target blocks. Compare against kio-rs's package handling (`kio-rs/src/package*`):

- Every required field listed in the spec is required in code.
- Every field code reads is documented in the spec.
- Per-target build-block keys live in `package.md` § Build target files, *not* in per-backend pages.

For commands that protect sources or compare output directories, trace each
caller to the shared [filesystem path rules](../../../specs/package.md#filesystem-path-conflicts).
Check that distinct directories with similar names stay usable, that aliases
on the actual filesystem protect the affected entry, and that inconclusive
lookups have the same meaning across callers. Verify that a read-only preview
keeps its no-write contract when a comparison needs a probe.

Inventory every package output directory from the commands and library
entry points that write or restore files. Trace each kind to the [shared layout](../../../kio-rs/src/output_layout.rs)
and its [ownership rule](../../topics/implementation.md#filesystem-path-conflicts).
Check omitted defaults, disabled outputs and unselected targets. Exercise
equal and nested paths in both directions, aliases through symlinks, and
missing names that coincide only on some filesystems. Verify rejection by
package checks, tests, editor analysis and both builders, including warm
cache hits. Compare typechecking and single-target compilation through
`Sources::from_dir` and `Sources::from_files`. Both must check unselected
targets. A complete source map must work without a directory on disk.
Keep package formatting usable. Check that failed writes leave
inputs and existing outputs intact and that the shared probe leaves no files.
Trace the entries each operation replaces and the paths needed to reach
other trees. Include a terminal symlink, an intermediate link, a link in
a chain and a directory traversed before `..`. Repeat from a missing
destination through publication, rebuild and cleanup. Check that a sibling
using the same parent link still works. Compare portability warnings
before and after replacing a link. Trace documentation inputs through
linked pages, the nearest package for references, support modules and
asset directories, including a dangling asset root activated by publication.
For each kind, find both the early registration and the writer's call to
shared admission. Exercise the reduced Kio′ CLI independently when package
settings are shared across feature sets.

Check the [package compatibility rules](../../../specs/versioning.md) against
the `kio sig` goldens. Starting from a sealed contract, verify that a
compatible addition can be staged normally and that a breaking change
requires explicit acknowledgment. When a backend uses the same history for
naming, verify that its choice of host names cannot change either verdict.

## 5. Style

`specs/style.md` describes the canonical style `kio fmt` produces. Compare against `kio-rs/src/pretty.rs`, its layout engine `kio-rs/src/doc.rs`, and routing in `kio-rs/src/cmd/fmt.rs`:

- A1 leading-comma layout, indent rules, import ordering, literal canonicalization.
- If the formatter has knobs the spec doesn't mention, flag it.
- Enumerate every Kio-family file kind from `kio-rs/src/file_kind.rs` and `KioFileKind` in `kio-rs/src/ast.rs`. Each kind should either have formatter routing plus style/spec coverage, or a spec-stated reason formatting is irrelevant. Hard-coded module/package-only lists in `kio fmt`, LSP formatting, highlighters, IDE plugins, Kiodoc variants, or docs are drift unless the omitted kind is outside that surface by construction.

Apply [`language-surface-tooling.md` § Canonical formatting, not spelling
preservation](../../topics/language-surface-tooling.md#canonical-formatting-not-spelling-preservation):

- Inventory source-spelling flags and preservation branches. For each, identify
  the load-bearing syntax, comment ownership, or explicit style rule that
  requires preservation. Accepted input alone does not justify retaining
  redundant syntax; a test pinning that retention is evidence, not authority.
  Report unresolved canonical choices separately from implementation defects.
- Require convergence witnesses for canonicalization rules: distinct accepted
  input spellings produce one exact expected result. Idempotence and a green
  corpus-format check do not establish this. Check meaning and comments before
  and after rewrites, including trivia on removed wrappers and shortened
  payloads, and controls where apparently redundant syntax is load-bearing.
- Trace actual CI coverage for published snippets and affected CLI, LSP and
  Kiodoc formatting paths. Distinguish typechecking, canonicality and Markdown
  linting; enumerate excluded or ignored examples. Unexpected formatter
  failures must fail the check, not be classified as intentionally nonparsing
  fixtures. Do not silently rewrite protected or hand-written public content
  to clear a finding.

## 6. Surface and Prime semantics

Trace [numeric literal values](../../topics/implementation.md#numeric-literal-values)
from explicit literal annotations and concrete local contextual inference
through normalization and host construction. Unresolved carriers fail at the
existing local boundary without an ambient role census or fallback. Cover all
four categories and checked Boolean specialization, including rigid generic
Boolean rejection and ordinary generic result types. Check the
selected role's integer bounds and floating-point rounding rules, including
signed minima, subnormals, overflow, underflow and signed zero. Equivalent
spellings must agree before and after formatting, cache reuse and textual Prime
round trips. Inspect actual host values where constant syntax or intermediate
precision can alter them; compiler acceptance and generated text alone are not
runtime conformance. Distinguish compiler-owned literal conversion from the
host's responsibility for its custom carriers and supplied values.

`specs/language.md`, `specs/prime.md`, and `specs/formal/elaboration.md` describe what typechecks and what doesn't. Check the typer (`typecheck_core`, `typecheck_full`, `prime::typer`) against:

- Each typing rule named in the spec.
- The bidirectional discipline pinned by `specs/formal/elaboration.md`: source-bounded exact type-argument inference, shallow skolemization, positional type-args, no implicit generalization, no backward type flow from later uses. An inferred whole type-argument goal may copy one complete polytype already exposed by finite connected application evidence, but the typer must never invent or generalize a `forall`, guess binder placement, leave inference goals beneath a `forall`, search ambient declarations, backtrack, or strip a binder to match an arrow. Check repeated occurrences in a product against equal and conflicting complete schemes in operands and expected results. Compare inferred, explicit and placeholder spellings in both operand orders. Check the emitted type application itself when specializing earlier would also typecheck. Verify that this is the ordinary call rule rather than tuple / `__pair__` / named-producer special authority, and that lowering materializes the inferred type argument because Kio' still requires it explicitly.
- **Local binding modes** (`specs/formal/elaboration.md` § 6): an untyped `let` synthesizes its RHS and preserves that type without narrowing, widening, generalization or defaulting. A fully concrete binding pattern instead supplies the expected RHS type through E-LetCheck / E-LetPatternCheck. Admitted partial patterns synthesize the RHS first, then compare concrete leaves and fill elided leaves; they never push a partial expected product into the RHS. The local binder determines the mode before the body is examined; later uses cannot infer the RHS.
- **The one-shot local discipline** (the **One-shot local discipline** contract bullet and § 10's **Finite owner-scoped application domains** in `specs/formal/elaboration.md`): the elaborator remains syntax-directed, but one finite inference domain may connect application layers and unfinished nested applications from the same written call tree. Every equality goal is source-bounded and owner-scoped; independently completed nested calls contribute only closed results, and no goal escapes its lexical owner. Each source premise is entered once and each retained source action is consumed at most once. Each application owner carries at most one pending expected-result equation; a connected tree may contain finitely many, one per owner. An initial blocked attempt records both zonked equation sides. Each retry requires a distinct retained-child closure or a structural change to either side since the preceding attempt; another deferral replaces the snapshot. Merely entering another schedule mode never justifies a retry. Check that a completed macro with a required input blocked solely on an existing strict-ancestor goal waits with its actual owner delta, while an independently unsolved local input still fails. A sibling may close that ancestor within the same connected call; a `let`, sequence prefix, or root boundary does not let later uses resolve it. Require both sibling orders and nested ownership controls, and verify source bodies and macro actions run at most once across wakeup. A wait is not a retry of a failed expansion. Flag derivation replay, backtracking, fixed-point iteration, worklists, global constraint stores, owner escape, or backward inference from later clauses into an expression-block prefix or a sequence source's payload. Ordinary bind carrier/result constraints and product-block result cooperation remain valid; a trailing separator creates no inference barrier. Do not flag a finite connected domain merely because it crosses an application-node boundary, and do not infer an asymptotic bound: substitution and rank-N comparison can be super-linear. Watch changes to the application lifecycle in `typecheck_core/apply.rs`, `apply/frontier.rs`, and `goals.rs` for both illicit global solving and accidental re-execution.
- **Written application authority.** Check one value group per Function layer, product equivalence `f(a,b) = f((a,b))`, separate explicit type suffixes `f[A]`, and unchanged omission against ordinary, intrinsic, host, UFCS and macro calls. Type and binder brackets each contain exactly one entry; reject comma lists and empty brackets; one value list never crosses a curry layer. Compare postfix type suffixes with expression-start varops without whitespace/import-driven fallback. Type-only `nil[A]` remains residual; `nil[A]()` and `().>nil[A]` apply Unit. Selected empty UFCS lists reject, while receiver-only forms omit the list. Verify forward insertion into the following group, reverse into the preceding outermost value call, transparent whole grouping, and a final type suffix as a no-backward-search boundary. Block splices select first/last prefix groups, never projected blocks; the whole final prefix value and projected block values form one right-associated product for one Function layer, with earlier stages preserved. Check direct calls and residualization after all syntactic blocks, including Unit and nested products. Flag declaration grouping, ABI fields, identity or private macro ABI deciding stage selection. Prime must carry the applications in written semantic order without producer-history reconstruction.

- The macro call mechanism (`specs/language.md` § Macros are imported, not ambient): a direct local call head resolving through ordinary lexical ownership to an earlier same-module `macro` or an explicit tagged `macro name` import, checked against its call type, recorded in the `Elaborations` side channel, and substituted at the Lowered → Prime boundary. Every nonempty written block prefix requires argument-list parentheses, including names, signed literals and Boolean literals; zero-prefix, direct Unit and spliced Unit distinctions follow the ordinary call rules. The reference coercion palettes (algebraic `iso`/`into`/`onto`/`align`/`ease`/`atom`, spine `fit`/`reorder_*`/`narrow_*`/`widen_*`/`flatten_*`/`one_*`) plus `match`/`derive` are user-defined libraries in `test-data/poc/macros/`; their per-form rules are documented as case studies in `docs/poc/macros.md` and `docs/poc/optics.md`, not in `specs/`. Drift to check there is between those POC `.kio` sources, the macro implementations the compiler ships, and the case-study prose.
- **No user-declaration privilege by spelling or distinguished library identity** (AGENTS.md § Universal rules — User declarations never become compiler primitives by name). Sweep semantic branches in parsing, desugaring, recursive lowering, structural recovery (including `route`), capability annotation, typing, substitution, evaluation, optimization, and every backend for hard-coded user-spellable names, constants that expand to shipped library names, or comparisons against compiler-hard-coded or otherwise distinguished ordinary-library identities. A branch that changes typing, tail-position status, argument interpretation, lowering, visibility, capabilities, or evaluation is a finding; changing the key from `"match"` to a hard-coded fully qualified `match` declaration does not cure it. Generic use of the identity selected by the resolved program is legitimate for exact capture/visibility-edge validation, nominal equality, ordinary dispatch, host linking/backend naming, diagnostics, and caching. Raw argument indices are admissible for a grammar-defined form, but not as a remembered user-library ABI in place of resolved semantic slots. Reserved intrinsics are exempt only when their compiler semantics are explicit in the specification. Also flag spec prose that grants compiler-only behavior to one Kio-authored library declaration without defining an explicit general language construct or capability. Require a same-spelling unrelated declaration as a negative control, a differently named or rehomed structurally equivalent declaration as a positive control for general behavior (or a renamed declaration carrying the authorized explicit capability), and every applicable qualified/selective and prefix/UFCS route.
- The Kio'-subset rules in `prime.md`: explicit quantifiers and ordinary universal call arguments coexist with bounded local lambda checking and existential-witness recovery. Compare those rules and their artifact materialization using [`audit-prime-grammar`'s completion inventory](../audit-prime-grammar/SKILL.md#explicit-core-completion-boundary); the independent grammar verifier remains syntax-only.

This is broad — focus on recent typer changes (`git log --since="3 months ago" -- kio-rs/src/pass/typecheck_core/ kio-rs/src/pass/typecheck_full.rs`) and check whether each commit has a corresponding spec update.

### Macro rejections

Check [failure ownership](../../topics/macros.md#macro-rejections) in
both `impl` and `impl(fills)`. Compare a discarded rejection, one inside a
returned term, and an evaluated primitive fault whose result is discarded.
Try a generated unit term where a known input fixes a different declared
result. Contrast that with a natural result incompatible with the caller
and with disagreeing fill candidates. Check the keyword as well as the
exit status. The same cases must work through an unrelated user macro.

### Semantic function reflection

Check [the reflection boundary](../../topics/macros.md#semantic-function-reflection)
through public builtin schemes, closed and projected observers, constructors,
checked-term reconstruction and caches. Compare separately declared value
parameters with one product parameter of the same logical domain, including a
product-valued final parameter and nullary versus Unit-valued parameters.
Require identical reflected domain/result information for those equivalent
function types, with inferred and faithfully annotated inputs. A renamed helper
or indirect layout-dependent rejection is still an observable distinction.

Verify quoted/rebuilt applications evaluate an effectful argument packet once
and preserve host-facing call adaptation. Internal parameter metadata may serve
those consumers; it must not become a semantic reflection input. Keep kind arity
separate. Trace the actual assertions and their counterexamples; accepted source
or matching printed types alone cannot establish this boundary. These checks
address parameter layout, not a proof of every annotation-stability property.

Check [the observation boundary](../../topics/macros.md#observation-and-scheduling-boundary)
for reflected generic parameters as well. Compare repeated views and independently
reconstructed equivalent complete schemes, including direct variable equality
and variable-to-Type equality; distinguish binder positions, kinds, and genuine
free environments. A comparison requiring unavailable information must fail,
while inspection and storage that do not require it remain valid. Exercise both
quantified Type and checked-term constructors: reject a free variable opened from
another scheme, and retain intact nested schemes, live enclosing parameters and
genuine caller variables. Check actual free occurrences inside checked terms,
not remembered but unused context.

Trace actual generic type arguments through ordinary helpers and closures into
reflection, using differing concrete instantiations and shared/reconstructed
controls. Assess generic function comparison against its formal contract;
concrete instantiation checks alone do not establish that result. Printed names,
allocation/cache history and producer provenance must not replace semantic type
and lexical identity.

### Incomplete type observations

Check [the observation boundary](../../topics/macros.md#observation-and-scheduling-boundary)
against each public observer's specified information requirements. Trace both
ordinary reflected and projected values through views, equality, specialization,
instantiation, named metadata, displays and folds. Check unknown inference goals
separately from rigid generic variables and known constructors with opaque
children. Rejecting every incomplete type is not equivalent to rejecting only
an observation that needs its missing information.

Require counterexamples where an unknown used to select a recoverable error or
mismatch branch, paired with known-match and known-mismatch controls. Check
discarded evaluated results, unevaluated branches and cache reuse: an evaluated
missing-information failure must survive to the macro boundary, while mere
transport remains valid. Inspect recursion measures and binder identities as
separate possible observations under their own contracts; these observer checks
alone do not prove general annotation stability or inline/let equivalence.

## 7. Per-backend specs

For lazy hosts or emitted lazy representations, check the evaluation contract
using [Strict evaluation on lazy targets](../../topics/emit.md#strict-evaluation-on-lazy-targets).
Inspect pure computation and facade demand, not only observable effect order;
distinguish permitted optimization from deferred-work retention.

Start from every normative shared law in `specs/backends/README.md`, including
every `**Applies when:**` clause. Restate its semantic predicate, enumerate
every shipping backend and semantically distinct occurrence, and compare each
applicable implementation against the shared law. Then check that the
per-backend page references the shared heading and records only its host
realization or concrete caveat. A law left only in one backend page or emitter,
a family-inferred result without backend evidence, and an applicable peer left
unassessed are drift findings.

For each `specs/backends/<lang>.md`, discover every implementation of that
backend in the audited tree and check each one implements what the page
documents. A shipping backend is presumed to implement the full Kio contract
and carries no independent backend version or maturity tier. Its required Host
API stability field governs compatibility only: `evolving` does not authorize
implementation drift or a break absent explicit approval, while `stable`
prohibits compatibility breaks within a retained concrete generation baseline.
Check that `latest` stays floating. An omitted baseline can advance until
the formatter writes the concrete choice. Both `baseline` and `output`
reject Unit. This exception never authorizes breaking a concrete baseline. Verify
fixed-catalog selection, resolved cache identity, formatter pinning and
JS/TypeScript runtime-baseline agreement against the shared baseline contract.
Distinguish documented floors from exact installed or tested tool versions;
newer-tool success and missing historical tools do not change those floors. Run
`repo-lint/backend-api-stability` for exact field/value/mirror,
default, rollout boundary, rename/removal, and transition-record checks.
Spec-omits-impl-has is a finding when the omitted behavior is host-observable
contract surface; internal helper factoring and other codegen details that
never cross the host boundary remain outside the per-backend spec.
Spec-has-impl-doesn't is always a finding. A concrete known-caveat banner
reports a defect or host-source incompatibility; it does not authorize a
fixable implementation gap as contract.

**Opaque host-type identity is not host-representation injectivity.** Check
that one declaration-keyed binding entry exists where the backend exposes
typed bindings, but do not require different Kio `host type` declarations to
select different concrete host types or type constructors. Flag an emitter or
backend spec that invents wrappers, brands, tags, defined types, `NewType`s,
or markers solely to preserve the declarations' distinct Kio identities in
the host representation. Explicit Kio nominal type representation and
independently justified target representations are separate from this check.
Do not apply the wrapper ban to an independently authorized,
declaration-scoped adapter for a relationship the host cannot state; audit
that adapter against its own narrow scope and failure or unsafe invariant.
This conditional does not authorize or claim that such an adapter exists.

**Every implementation of one backend conforms.** Discover the backend
implementations present in the audited tree rather than assuming a fixed
implementation inventory. Every implementation independently respects
`specs/backends/<lang>.md`; the spec is the single contract, not whichever
emitter was inspected first. When more than one exists, behavior present in
only one is drift in another implementation or in the spec. Conformant
implementations need not emit identical source: naming, statement ordering,
helper factoring, and whitespace may differ while the specified value
representation, host-call ABI, calling convention, and runtime behavior agree.
A byte-for-byte cross-implementation requirement is itself a finding.

**Retained signature-history provenance.** For every backend that consumes
sealed `*.sig.kio` history, inventory the complete emitted host-visible
retained closure, not only the removed root. Flag any history-only method,
binding, carrier, alias, shell, constructor, or helper without the target's recognized
deprecation marker; any method implementation or type/generic selection a
current host must provide because of history; and any history-only entry in
loader matching, current-host validation, a runtime adapter, capability,
dispatch, or execution plan. Also flag the converse: an exact declaration
reached live must not become deprecated merely because history reaches it too.
Also construct incompatible same-identity declaration epochs: live must win,
and every retained root and dependency that cannot keep its exact frozen
meaning must be omitted rather than merged, widened, or chosen by replay order.
Require matching concrete source-edit caveats for that omission. Where
optional retention is impossible, require omission plus the ordinary
mutual-cited concrete host-source caveat.

**Degraded-support cross-reference.** A code comment in `kio-rs/src/backends/<lang>*` saying a spec-admitted feature, public member, or boundary shape is degraded, unsupported, omitted, dropped, substituted, or replaced by a placeholder must be mutually anchored to a spec limitation or known-broken-behavior section:

- Grep the emitter case-insensitively for the suspect-phrase set (`degenerate`, `degenerated`, `omit`, `omits`, `omitted`, `omitting`, `omission`, `drop`, `drops`, `dropped`, `dropping`, `unsupported`, "not supported", "substitute … with `()`", "for shadowing", "not for actual invocation", "placeholder for", "we simplify by"). Classify each hit by its subject before checking citations: `omit` / `drop` is a limitation signal only when the emitter withholds host-observable, spec-admitted behavior, not when it removes redundant syntax, an internal helper, or another representation detail that leaves the contract intact.
- `Carve-out` / `Carve-outs` is not a limitation signal by itself. Backend specs use `### Carve-outs` for ordinary conforming FFI representations, including unit and function values. Do not enumerate such a section unless its substance separately says that admitted behavior is unavailable, unsupported, degraded, omitted, or dropped.
- A code comment with no spec anchor — emitter degrades, spec silent — is drift (the user has no way to discover the limitation from the contract).
- A spec limitation with no corresponding code comment — spec says "feature X is degraded on this backend" but the emitter has no comment at the degradation site — is also drift (a future change to the emitter could silently break the spec'd contract).

Both directions are findings. The fix is symmetric: name the spec section in the code comment, name the file/site in the spec disclaimer, and mirror the concrete caveat in the top banners of the backend spec and host guide.

**Per-backend contract-limitation discharge (report-only).** The publication-header and mutual-cite checks above verify that a limitation is visible in the spec, host guide, and emitter — they do **not** verify that the impossibility *claim* is true. No audit can decide that mechanically: whether a backend genuinely cannot express a spec-admitted shape is a semantic judgment. The signal-based sweeps elsewhere leave this gap wide open — [`audit-partial-implementations`](../audit-partial-implementations/SKILL.md) § 6 explicitly **excludes** arms terminating in `unreachable!` / `panic!` / span-bearing `Err(...)` (its § 6 list, "arms terminating in … these are proven-invariant paths or surfaced errors, not silent gaps"), and its § 2 only classifies the *shape* of such arms (panic vs. user-error), never whether the impossibility holds. Consider an emitter `EmitError` / `Err` / `unreachable!` arm over a spec-admitted shape with all three publication sites present: a detailed limitation and concrete top banner in `specs/backends/<lang>.md`, a matching top banner in `docs/hosts/<lang>.md`, and a comment at the exact emitter degradation site citing the detailed spec section. Those sites can pass every mechanical publication and signal check while the impossibility claim is still false. If the host's escape hatch can express the shape, the manual discharge below must still return `fixable` and report a finding.

This check closes that gap by forcing a manual discharge per claimed contract limitation. It cannot auto-verify — it **lists** and **demands a decision**:

1. **Enumerate every claimed per-backend contract limitation**, from the implementation and publication surfaces:
   - Each emitter arm — `EmitError` / `EmitError::unsupported` / `Err(...)` / `unreachable!` / `panic!` / `unimplemented!()` — taken over a shape the spec *admits* on that backend (`kio-rs/src/backends/<lang>*`). An arm guarding a genuinely out-of-spec input is not a contract limitation; one rejecting a spec-admitted shape is.
   - Each `specs/backends/<lang>.md` paragraph that substantively claims a per-backend limitation or says admitted behavior is known broken, unavailable, unsupported, degraded, omitted, or dropped, plus the required matching top banners in that spec and `docs/hosts/<lang>.md`. Do not include a `Carve-out` / `Carve-outs` heading or representation note unless it makes one of those substantive claims.
2. **For each, force the discharge question:** *is this GENUINELY impossible — the host's escape hatch is exhausted — or is it fixable work presented as a limitation?* The escape-hatch standard is [`ai/topics/emit.md`](../../topics/emit.md) § The escape hatch: a shortcoming is genuinely impossible only when the host language has **no** escape hatch (no `unsafe`, no FFI, no unchecked cast — e.g. Elm). Where an escape hatch exists, the default is to fix it with the safe / idiomatic construct; "the safe path is hard" is not "impossible." A safe fix that was simply not yet attempted is a partial implementation (cross-ref [`audit-partial-implementations`](../audit-partial-implementations/SKILL.md) § 6), not a limitation.
3. **Report each claimed limitation with its discharge verdict** — `genuine` (escape hatch exhausted or absent; both banners and the exact emitter citation are present) or `fixable` (a safe path exists that wasn't taken). A `fixable` verdict is a finding even though all three sites are intact, because the limitation is false. This step is **report-only**: it lists the claimed limitations and records the manual verdict; it does not auto-verify impossibility and cannot pass/fail on the claim itself.

## Rust compiler library

Trace `kio_lang::api` and every input and result type through its public
signatures to the [crate's compatibility policy](../../../kio-rs/src/lib.rs).
Check the documented feature conditions and whether a raw implementation type,
enum, writable field or newly promised behavior crosses the intended boundary.
Verify that the crate-root quick start and a separate dependent exercise the
supported paths with real compiler operations. Check source ownership,
warning/error information and the complete selected package output when those
operations change. Verify that evolving public modules point to the canonical
policy. This check is separate from the generated Rust host API.

## 8. Recent commits

Run `git log --since="3 months ago" --full-diff --stat -- kio-rs/src/` and look for commits that touch implementation files matching a spec topic (CLI, parser, typer, format, backend) *without* touching the relevant `specs/*.md`. Each such commit is a candidate for drift.

## How to report

Group findings into:

1. **Spec says X, impl does Y** — break of contract; user-visible.
2. **Impl does X, spec is silent** — undocumented behavior the user may come to rely on.
3. **Drift candidates** — recent commits without paired spec changes.
4. **Internal options** — probes exposed publicly, outside their designated namespace or missing internal documentation.
5. **Per-backend contract-limitation discharge (report-only)** — each claimed limitation (an emitter `Err` / `unreachable!` arm over a spec-admitted shape, or spec prose saying admitted behavior is unavailable / unsupported / degraded / omitted / dropped), its mirrored spec/host-guide banners, its `genuine` / `fixable` verdict per § 7, and for `fixable` verdicts the safe path that was not taken.
6. **Backend implementation conformance** — for every implementation found,
   behavior that drifts from the shared and per-backend specs, including
   behavior present in one implementation but not another, plus any
   byte-for-byte cross-emitter requirement that should instead be
   FFI-contract/behavioral equivalence (§ 7).
7. **Specification prose** — unclear terms or notation, obscured rules or
   exceptions, missing example prerequisites, and implementation or maintenance
   narration that obscures the human reader's contract. Separate editorial
   corrections from ambiguities requiring a contract decision.

For behavioral drift, cite the spec section and code file/line. For prose
findings, cite the affected passages and relevant linked contract, explaining
the reader impact without inventing an implementation defect.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
