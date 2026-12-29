# Implementation

Trigger: editing under `kio-rs/`.

- The compiler/transpiler is written in **Rust** and lives at [`kio-rs/`](../../kio-rs/) — package name `kio-lang`, two binaries from one crate: `kio` (full Kio compiler) and `kio-prime` (Kio'-only compiler). Both binaries dispatch through the shared `Pipeline` trait. `kio` selects `FullPipeline`: package block-declaration validation, `op_fold`, `block_projection`, `desugar`, and `label_elab` produce `Lowered`; name resolution and the elaboration-aware checker produce a checked Lowered tree plus `typecheck_full::Elaborations`; `substitute` consumes those records into Prime; and the standalone Prime checker validates and canonicalizes the result. `kio-prime` selects `PrimePipeline`: `prime::lower` rejects surface-only forms while converting parsed Surface directly to Prime, then the same standalone checker validates the input, bakes its node-local call/lambda completions and typed intrinsic-value wrappers into the AST, and canonicalizes it. `Package::build`, phase-polymorphic resolution, and the synthesis, checking, application, module, and environment machinery under `typecheck_core` are shared. The phase-specific pieces are the Lowered-only elaboration arms and `typecheck_full::Elaborations`, plus `prime::typer::PrimeTyper` and its narrower `PrimeElaborations`; surface-bearing variants are uninhabited at Prime. Both completion tables are consumed before their phase boundary closes. Cargo features (`surface`, `prime`, both default-on) gate the full-Kio modules (`desugar`, `macro_registry`, `full`, `label_elab`, `op_fold`, `substitute`, `typecheck_full`) and the Kio'-only modules (`prime::lower`, `prime::walk`, `prime::pipeline`); `prime::typer` and `prime::canonical` are shared so full Kio can validate and canonicalize substituted Prime. CI builds the test frontends together and checks reduced feature sets independently. The distribution excludes `prime`.
- The `kio-prime` suite runs eligible `IS_KIO_PRIME` goldens through the Kio′ frontend with JavaScript. Inspect an individual case with `kio-ci test preview kio-prime/BUCKET/CASE`. See [corpus selection](../../test-data/README.md).
- From inside `kio-rs/`, prefer `kio-ci exec cargo build`, `test`, `fmt` or `clippy` so concurrent work shares the scheduler. See [local tools](local-tools.md).
- When adding or changing actionable diagnostics, follow [the native-fix assessment and evidence requirements](language-surface-tooling.md#actionable-diagnostics-and-native-fixes).

## CLI presentation

Before changing a command, identify which streams carry human reports and
which carry data. Follow the [CLI contract](../../specs/cli.md) and the
[diagnostic rendering rules](../../specs/diagnostics.md#color-and-tty).
Use [the reader's Kio syntax](docs.md#terminology) in explanations.
Keep internal encodings independent of how a message is displayed.

- The browser REPL enables `cli` through `repl-core`. Keep terminal-only
  APIs and dependencies behind matching platform conditions. Check the
  wrapper's lockfile when changing the compiler's dependencies.
- Base styling on the destination stream. Reuse the shared terminal policy.
  Keep essential information visible without color. Treat names, paths and
  external text as data when displaying them. Escape terminal controls in
  human reports and preserve the exact bytes of machine-readable output.
- Keep a quiet success quiet. For slow work, use one delayed status line on
  terminal stderr. Clear it before reporting results or errors and on early
  return. Show a count only when the work supplies it. Keep progress out of
  worker output, logs, files and protocol streams.
- Require an explicit interactive mode for setup questions. A script must
  never wait for an answer. Give the user a copyable way to supply missing
  values. Derive previews, prompts and execution from the same choices.
- Keep top-level help easy to scan. Put examples and details in the relevant
  command's help. Use the invoked executable in examples, including the
  Prime compiler where applicable. Check related completions and manual links.

Exercise the changed paths using the [CLI output audit](../skills/audit-cli-output/SKILL.md#b-general-output-status-progress-result-repl-doclsp).

## User settings and storage

Get the maintainer’s explicit approval of each new user setting’s exact
key and value format. Keep the parser, defaults, `kio config show`,
[CLI specification](../../specs/cli.md#user-settings), command help and
[settings guide](../../docs/guides/settings.md) in sync. Test missing,
malformed and unknown settings. Reading settings must be side-effect free.

Resolve Kio’s per-user paths in [user_paths.rs](../../kio-rs/src/user_paths.rs)
with the `dirs` crate. Distinguish user configuration, persistent local data
and disposable caches. Check overrides and native paths on each supported
platform. Keep package outputs and CI tool stores independent of these paths.

## Filesystem path conflicts

Treat every package output directory as an owned tree. Register each new kind
in the [shared layout](../../kio-rs/src/output_layout.rs) alongside its inputs.
Resolve omitted settings from the same field defaults as the writer. Check
all declarations, including unselected outputs, when loading a package for
analysis. Run this check on editor overlays and before reusing cached results.
Check prepared manifests too. A complete in-memory project compares paths
relative to its logical root without consulting the host filesystem. A
partial editor overlay still needs the disk-backed project's alias checks.
Keep formatting available to repair a conflicting package file.

Checking the layout must not create files or directories. CLI and library
builders use the same validation and the same native directory claims before
writing or restoring outputs. Only selected destinations can receive a probe. Test a new
output kind against each existing kind and its inputs in both directions,
including a conflict that becomes visible only after creating a directory.

Commands that guard outputs or protect input files use the [shared filesystem
comparison](../../kio-rs/src/path_comparison.rs) for both directory identity and portability. Preserve an undetermined
result until the command obtains stronger evidence or reports why it could not
do so. A read-only preview can defer a check that requires writing a probe.
Identify which directory entries the operation changes. Unlinking a symlink
removes the link. Writing through it changes the referent. The
[package contract](../../specs/package.md#filesystem-path-conflicts) defines
the warning and error behavior.

Use the shared [output owner](../../kio-rs/src/output_layout/generated.rs)
for code and documentation. Each new disposable output needs one selection
and ownership rule for rebuild, cache restore, comparison, cleanup and
preview. Never grant deletion rights on the strength of discovery, an
ignore rule or cached data. Test a wrong marker and a good sibling together.
Preserve unrelated directories on every rejection.

## Rust compiler library

The supported Rust application interface is `kio_lang::api`. Read the crate's
[API stability policy](../../kio-rs/src/lib.rs) before changing its signatures
or documented behavior. Follow the normal public-contract review for a change
that affects this interface, including behavior or a signature type defined
in another module. Rust visibility alone does not promote an implementation
interface to the supported API. Generated Rust host bindings have a separate
contract in the [Rust backend specification](../../specs/backends/rust.md).

Keep the crate-root example and the standalone dependent test working through
ordinary public imports. Reuse the same compiler, diagnostics, formatting and
highlighting behavior across callers. Check closed source ownership and the
complete file inventory when changing source or target I/O. Use
[`audit-spec-drift`](../skills/audit-spec-drift/SKILL.md#rust-compiler-library)
to trace type and behavior compatibility to the supported interface.

## Numeric literal values

Keep numeric spelling, the selected host type, and the numeric value distinct.
Shared checking implements the [literal contract](../../specs/language.md#literals)
before publishing a successful literal resolution. Validate the already-selected
role; an out-of-range value must not trigger another carrier selection.
Trace explicit annotations and concrete local contextual inference through
aliases and retained calls, then independently checked textual Kio'. Never
search ambient roles or retry a carrier after admission/range failure.

Normalization and emitters consume the selected semantic value. Original spelling
belongs to source formatting and diagnostics; an exact textual encoding of a
checked value is not permission for each backend to reinterpret source syntax.
Any temporary selected-value record belongs in the existing phase-local completion
journal and must be consumed into the artifact. Neither a phase marker nor a
deserialized encoding proves that the value fits its declared role.

Check numeric identity across formatting, normalization, cache reuse and emitted
then reparsed Kio'. Include range endpoints, rounding boundaries, subnormals and
signed zero. Host-created values remain subject to the host's declared-type
obligations; compile-time literal validation does not add runtime host policing.

## Phase-boundary purity

The macro-specific purity, immutable-fill, retained-source, and cache
boundaries are collected in [`macros.md`](macros.md). The rules below
place those constraints in the complete compiler pipeline.

The forms whose removal needs completed typing information — imported macro calls (including `if`, `scope`, `do`, and `match`) — use the boundary-local `typecheck_full::Elaborations` table and are swapped into the AST by the Lowered → Prime substitute pass. That pass also materializes inferred literal annotations, call arguments, implicit Unit slots, and checked lambda parameter types. Earlier front-end passes remove other surface syntax: `op_fold` rewrites fixed operator chains into ordinary function or resolved macro calls, wrapping explicitly delayed operands in Unit lambdas before call preparation; package-scoped `block_projection` normalizes UFCS into its written ordinary application stages and projects generic trailing blocks according to the resolved ordinary macro declaration's product, thunk, or sequence descriptors before `desugar`; `desugar` removes tuples, placeholder lambdas, recursive-call syntax, and literal aliases, using its boundary-local `RecOrder` carrier where recursive continuation ordering needs checking. The Desugared → Lowered conversion expands compact nominal groups into ordinary nominal declarations and aliases while preserving exact member identities. Sequence projection builds ordinary nested bind calls inside a function; the imported `do` macro calls that function with the receiver, evaluating the receiver expression exactly once. Neither the projection nor typing grants a primitive by the spelling of an ordinary library declaration. `RecOrder` and recorded elaborations are consumed before Prime. The standalone Prime checker uses its narrower `PrimeElaborations` table for Kio'-admitted call/lambda completion and already-checked intrinsic-value schemes, then bakes those records before returning. Post-typecheck passes that stay inside strict Kio' (`prime::canonical`, `structural_recovery`, `route`, the `capabilities::annotate_*` suite) introduce no surface forms and don't bear on the boundary rule. Scheduled cache misses run `prime::canonical` after completion baking and before storing a typed module; the assembled package then runs standalone Prime validation and the idempotent canonicalizer again. Package-level typecheck and defensive Kio' emission likewise leave both direct compilation and emitted/reparsed Kio' with the same capture-safe statement spine.

For a trailing-block call, the parser places the UFCS receiver in the
selected prefix group, creating the group if needed. The Surface node
retains the splice direction for formatting. For an ordinary call,
`block_projection` inserts the receiver. In the trailing-block case,
`block_projection` combines the whole final prefix value and projected
block values in one right-associated product and produces the ordinary user-macro call. A syntax-derived `UserMacroCallForm::TrailingBlocks { has_final_prefix }` marker reaches Lowered typing solely to validate sequence projection at the exact checked subtree after the ordinary public call plan is fixed. It does not let source spelling, a library name, or the private ABI choose that plan. Macro substitution consumes the marker at the Lowered → Prime boundary.

Intrinsic values use the same standalone checking boundary. A bare intrinsic or
a completed type-only application records its exact checked scheme; a saturated
direct application records nothing, including when its result is callable. The
existing bake walk materializes an ordinary fully annotated function with fresh
lexical binders and a saturated intrinsic call. It retains the original selected
Bool-role identity rather than resolving a role again. The optional occurrence
map is consumed before returning Prime; emitted, cached and reparsed artifacts
contain only ordinary functions and explicit types. Revalidation introduces no
additional wrappers.

### Nominal identity across the Surface boundary

Unified `type` declarations introduce ordinary nominal entries with fixed `mk`
and `get` members. A named declaration may also introduce a transparent alias
of its written type expression. Preserve each nominal's exact declaring
identity, member visibility, parameter kinds, and written payload through
lowering and dependency materialization. A transparent alias can forward a
member namespace only under the ordinary alias rules; matching names or shapes
never establish a different identity or bypass visibility.

Native label declarations, label forwarding, and native row construction,
selection, update, and row-let forms are rejected. Imported `record`, `with`,
and `select` macros are ordinary declarations resolved through written imports;
their explicit operands and checked types determine their expansions. Do not
reconstruct an ambient field namespace or grant a library declaration compiler
privilege. An omitted member body inherits the entry's visibility; a written
body requires both fixed members and gives each its own visibility under the
ordinary intersection rule. Apply ordinary checking before emitting Kio'. See
[Nominal fields and row-typed records](../../specs/language.md#nominal-fields-and-row-typed-records)
and [Type declarations](../../specs/language.md#type-declarations).

Recursive CPS lowering preserves a suspending ordinary call as a connected
application through `RecQuote`. Each suspension contributes its public type
to the ordinary checker. After closure, `rec_quote_source::replay_children`
uses the substituted call, sequencing the callee and all leading type
applications before any value operand. The remaining operands and invocation
resume after a suspended operand returns. A type stage selected on a returned
value stays after its producing value application. Apply the same rule to
ordinary calls inside quotations, preserving the recipe's evaluation count.
Consume both recursive carriers before Prime.

`Expr::RecOrder` retains the checking direction of an ordered binding. `desugar` creates it only at `Desugared` and `Lowered` through `Phase::ExprRecOrder`, with one pending value and one already-built continuation body. The `Ordered` disposition retains three flows: `ExpectedFromBody` checks the continuation body first and obtains the pending value's exact type from the generated binder's classified use; `SynthesizedValue` synthesizes the pending value first, validates any partial source `let` annotation against that exact type, and exposes the type while checking the body; and `ElaboratedValue` checks the pending value at its ordinary source type while exposing its separately validated elaborated runtime type to the continuation binding. An exact compiler-generated `ExpectedFromBody` shape carries an annotation `(_input) -> runtime_ty`: after structural preflight, the ordinary driver reserves one input goal in that carrier's live owner delta and exposes the resulting function shell as a normal local value while checking the body. If the original continuation is an already-bound lexical path, its exact retained type is transported to that owner; a goal-free ordinary function header constrains the shell before the body starts. Open headers, function schemes, and incomplete lambda continuations retain body-first inference. Direct calls and ordinary value occurrences of the local constrain that one goal through normal typing. The input goal must be closed when the body completes; after its scope unwinds, the driver checks the sole original continuation against the same now-concrete shell. Other `ExpectedFromBody` annotations are an internal invariant failure; the legacy annotation-free pending-binding path is unchanged. Continuations with a fully concrete parameter type remain ordinary calls; in particular, expression sequencing gives its generated parameter the exact Unit type.

For recursive-source lambdas staged through a marked macro, `DeferredTail` privately records a `Required` or `Optional` candidate and the ordered flow used if the candidate is lifted. Recursive CPS lowering binds the sole unknown-input continuation with the exact function-shell carrier above. Hoisting one continuation subtree and passing only its generated path through every candidate is a private generated-tree/layout invariant, not source-language behavior; the continuation subtree is never cloned beneath candidate binders. The rare unknown-input typer state keeps the hot `RecOrderContinuation` size unchanged and costs one reusable box, one required owner-local goal, and one interned shell per active carrier. After result validation, the typer accepts only a checked recipe sealed for that invocation as structural evidence, then traces each candidate's exact `TemplateValue` identity through pairs and projections, lexical `let` aliases, and type specialization. `Either` and `If` propagate tail position into their branches; Boolean AND/OR propagate it only into their right operand, while the left operand is an escaping use; opaque subterms and non-tail uses mark escapes. Every candidate is classified successfully before any resolution is installed. A terminal-only candidate lifts with its recorded flow; an `Optional` candidate with no terminal use bypasses the wrapper, while a candidate with both terminal and escaping uses or a `Required` candidate without a terminal-only proof is rejected. This proof follows structural recipe identities and exact carrier tokens, never declaration spelling, library identity, or raw argument indices.

Materializing a classified lifted callback walks the authenticated checked-term recipe and retypes every occurrence of its exact template identity. The walk keeps subtree change propagation separate from result selection: an optional rebuilt `Arc` records whether any descendant changed, while copyable symbols in an invocation-local pair arena record only whether the node's result is public, is the selected lifted callback, or retains product-selection topology. Thus an opaque call argument, scrutinee, condition, function body, injection, or absurd input rebuilds each affected ancestor without falsely turning the enclosing public result into a selected callback. Lexical binders restore their prior symbol mapping, unchanged children remain shared, and one pair occurrence allocates at most one arena node. Since classifier success authenticates this topology before materialization, a missing template slot or a classifier/materializer disagreement is an internal invariant failure rather than a source diagnostic. The arena and rebuilt-term state are transient and are consumed before substitution closes the Lowered → Prime boundary.

`substitute` materializes the typed ordinary `let` for an ordered runtime value, substitutes a bypassed value for an unlifted optional candidate, and removes every carrier before Prime. Retained runtime observations carry the exact scoped type and whether the pending source has already been checked; explicit type applications need no value-to-type disposition. `RecOrder` is neither a surface syntax form nor a Kio' form. The parser, formatter, Kio' verifier grammar, normalizer, generator, syntax tooling, LSP, and `kio sig` therefore gain no new spelling or contract surface. Ordering, deferred-tail classification, and type-flow selection depend only on the local expression and checked recipe structure, so adding declarations to any module cannot change them.

An `Optional` carrier reached inside an ordinary computed source, outside the
macro's staged callback slots, also consumes its ordinary value through
the existing bypass. Its enclosing expected type reaches the original value
before checking; a written return annotation retains ordinary annotation
checking. The retained child completes once and publishes the checked value
only on success. This grants no recursive permission: unselected `Required`
carriers remain errors, and recipe-selected lifting retains its proof.

### Recursive-loop diagnostic ownership

The grammar-authored `rec` wrapper retains a diagnostic-only marker on its
ordinary loop application and initial-state constructor result spine through
Desugared and Lowered. After normal callee synthesis, a lazy root-scoped table
records those exact expression occurrences, the selected type, and its activated
binder goals. An existing boxed error enrichment identifies the operation or
unresolved goal that actually failed. Only matching loop operations, initial
constructor results, or selected-callee goals redirect the diagnostic to the
written loop path; recursive-body errors keep their own attribution. Nested
roots preserve the failure identity until its owning root consumes it, and
every root exit truncates its registrations.

This association does not add a checker pass or alter call planning, inference,
resolution, or accepted programs. Ordinary calls without a matching record do
not enumerate goals. The table is allocated only for an authored recursive
wrapper; error identity lives in cold boxed diagnostic storage, not the hot
call or operand structures. The marker is equality-neutral and omitted from
serialization, and Prime-shaped phases use an empty associated payload. No
artifact acquires authority from it. The selected declaration supplies a
secondary location only when its existing requirement source is available.
Choosing another loop or repairing its signature requires author intent, so
this diagnostic does not offer an automatic source replacement.

### Retained application inference

The [product and call principles](../../DESIGN.md#products-and-function-calls)
separate a function's semantic input from declaration and host parameter layout.
Keep that distinction when retaining or completing a written application.

The full-language typer may retain an unfinished immediate argument when its
parameter slot depends on other information in the same written call tree.
This remains ordinary synthesize/check typing: a retained source action is the
unconsumed edge of one derivation, not a provisional success and not a third
mode.

One finite inference domain covers a connected call-local problem. A nested
call whose unfinished result participates in its ancestor's inference joins
that outer domain, while each call retains a distinct lexical owner for its
binders, skolems, goals, and retained actions. A nested call that completes
independently uses its own domain and contributes only its closed result.
Never copy an unresolved nested goal into another owner, a cache key, a
reflected value, or a later phase.

An explicit nested application may use an already-selected monomorphic public
callable header to establish its ordinary call plan while the original callee's
validation remains retained. Transport the header and result through the
existing direct-parent owner exports. Retain each derivation until it completes;
close the callee's owner and publish the combined expression only after both
have completed. An observed header does not certify source eligibility or admit
a macro action before its inputs are checked.

The schedule is fixed and one-shot:

1. Establish or join the finite domain, allocate owner-scoped goals only for
   written omissions, apply explicit type arguments, and constrain any
   expected result. Each application owner may retain at most one pending
   expected-result equation. After an initial blocked attempt, retry it only
   when a retained child closes or one of its zonked sides changes
   structurally; record a new snapshot if that attempt also defers. A schedule
   mode change alone is not progress.
2. Enter each immediate value expression fresh once. Complete independently
   typable sources, including explicitly annotated literals. Retain an
   unresolved literal only inside the same finite connected inference domain.
3. Run the expected-only pass left to right. Consume a retained action whose
   parameter slot has become usable; a concrete admitting role-bearing type
   can determine an unannotated scalar carrier.
4. Propagate completed closed types through the finite domain. An unresolved
   literal must close at the existing local boundary or report an error; there
   is no fallback or visible-role candidate search.
5. After the complete linked-header pass, select computed non-lambda inputs
   whose public types remain open. Complete their retained ordinary producers
   through the existing modes before freezing the marked input recipes. Re-zonk
   before each visit so a root closed by another public equation keeps its
   existing deferred-body order. A local action policy keeps nested marked
   actions pending until Final without replacing ordinary completion demand.
   Within this pre-input cohort, ordinary preflight rejects known independent
   mismatches and locally unsolved required type slots. A completed macro call
   whose required input depends only on an existing strict-ancestor goal retains
   its unconsumed action and waits on that authenticated owner; it scans the
   remaining required inputs for independent local errors before waiting. A
   changed blocker permits rechecking the retained inputs, not retyping their
   sources or retrying a failed expansion. A continuation awaiting an inner
   Final action remains pending until that action actually determines its type;
   no enclosing macro prepares inputs on the assumption that it will close.
   After producer completion, select any newly usable, still-unselected direct
   lambda headers once; retain their bodies and the original sealed recipes.
   Reuse existing producer acceptance and authored-order physical closure;
   do not replay a source, snapshot an invocation twice, or ask the outer action
   to supply information required by its input. The selected ordinal cursor is
   bounded by the written producer tree. Existing acceptance traverses pair
   wrappers, so P completions over S source nodes may cost O(P*S), in addition
   to ordinary typing and equation work. Required-result checks can repeat the
   signature-plan traversal on continuation reentry; nested pair-context refresh
   retains its existing wrapper-depth traversal cost.
   After marked source recipes are snapshotted, run the `impl(fills)` source
   eligibility check before its action. Traverse every declared source and
   recipe in structural order, including ignored private slots and explicit
   product components. Every computed leaf must have a closed type, regardless
   of retained-producer state. Available expected/sibling public constraints
   may close it before this check, but later fills and body checks cannot.
   Declared generics are closed types, not unsolved goals.
   A direct Lambda may remain open only when its exact
   signature peel proves a complete `forall` and value-parameter prefix, no
   `Infer`, and all remaining `Goal` occurrences confined to the final body
   result. Reject the first other open value source at its source
   span before the enclosing action or publication. Direct lambda bodies stay
   suspended through this check. The check is
   a staged-to-recipe zip that visits each source node once; live zonking also
   traverses the corresponding type trees. It does not execute or solve through
   a recipe.
   Before snapshotting an ordinary call, its existing driver may contribute a
   callback's complete written signature to the already-selected expectation.
   This header-only pass suspends bodies, immediate-lambda callees, statement
   prefixes and nested macro actions. A goal-free pending call result may
   use the existing exact-parent header export without closing its child or
   publishing facts; every retained body still finishes in the ordinary pass.
6. Run a final preflight that checks remaining slots and terminal states
   without executing a retained source action. A required input blocked on an
   authenticated strict ancestor remains pending until that blocker changes;
   a local or root boundary rejects a wait that cannot escape it.
7. Run the final pass left to right, reuse completed derivations, consume each
   remaining action at most once, and require every owner-scoped goal to close.

Bounded continuation and pending-equation retries do not replay a source
premise, completed typing derivation, or macro action. There is no backtracking,
global worklist, or fixed-point iteration. A lambda body may contribute a
result type that is independently available, but it never discovers a missing
parameter type from uses of that parameter. A `let` or expression-statement
prefix finishes before its tail; only the tail receives the enclosing expected
type. Later uses must not infer an earlier expression-block source's missing
type or a sequence action's payload; ordinary bind carrier/result constraints
remain available. Semicolons separate clauses, and a trailing separator leaves the final
result unchanged; the separator itself is not a universal inference barrier
for every block descriptor. Marked `impl(fills)`
staging may retain a lambda body after its structural header is available. A
direct lambda with known parameter types may synthesize its independent body
under its existing lexical binders. Retain the whole scoped result, or the
blocked ordinary cursor and the authenticated result occurrence that can
receive contextual evidence. The driver prepares a callback as ordinary
child work, retaining its lexical owner, local action policy and the owning
header phase through descent and resumption. Readiness follows only the
written operands, resolved public type and locally available constraints.
Sibling results join the finite common-result relation symmetrically. A
strict observation executes once on immutable inputs; a missing required
fact produces the ordinary macro diagnostic. A declared binder is rigid;
its presence in a synthesized result does not make the result open.

Written groups select applications before inference. Explicit type arguments
use nonempty square groups; every ordinary parenthesized value group supplies
one right-associated product to exactly one Function layer. `f(a,b)` and
`f((a,b))` agree; neither spills values into a returned function. Each type or binder group has exactly one entry; comma lists and empty
groups reject, rather than being normalized by the formatter. Omitted type
arguments retain the finite connected-domain relation across written stages.
Forward UFCS selects the immediately following value group, reverse UFCS the
immediately preceding outermost value application. A trailing type application
ends that selection: `f(a)[B].<r` plans `f(a)[B](r)`, not `f(a,r)[B]`.
Whole-expression grouping is transparent; `(f(a).<r)(b)` explicitly selects an
earlier stage. Block splices use first/last prefix groups and never enter a
projected block; the final prefix value and whole projected block values supply
one product to one Function layer, with earlier prefix stages preserved.
Do not recover old flat curry crossing or receiver-relative type reservation
from inferred types, declaration groups, callee identity or private ABI.
Here, resolved call slots are the semantic public type after ordinary alias
unfolding and substitution. Signature parameter grouping,
`Type::Function.abi_arity`, callee identity or provenance, and a macro's
private implementation ABI are not call-selection inputs. They may bind
definition bodies, adapt a runtime calling convention, or decide when an
already-selected macro action is ready, but they cannot change call completion,
grouping, residualization, or UFCS placement. Counterfactual tests must give
ordinary functions and required-result/natural-result macros with the same
public type the same call result. Apply the same separation to
[semantic function reflection](macros.md#semantic-function-reflection).

A maximal direct-macro application chain is one public inference/admission
unit through transparent grouping. Plan its written stages and gather finite
public constraints before source admission and the one implementation action.
Later applications to a generated ordinary function remain result calls, not
extra reflected operands. Stop contextual lookahead when the public result
has no known callable shape; expand after ordinary admission, then continue
ordinary application if possible. A let ends the connected unit. This must
not create first-class macro values, replay input admission, or let generated
body behavior decide public input validity.

#### Written application authority

A syntactically empty direct/prefix surface call list materializes one ordinary
Unit value argument before the phase boundary while omitting leading type
arguments. The written Unit and the call's local constraints must solve those
omissions. Thus `nil()` for `nil : [A] . -> List[A]` succeeds only in a checked
position that solves `A`, and lowers to explicit `nil[A](())`.

A singleton square group containing a type or a whole-slot `_` placeholder is
different: it performs only those type applications and leaves the selected
value function residual. Substitution or alias unfolding may expose a Unit
domain, but never authorizes an unwritten Unit application. `identity[_]`
checked against `. -> .` therefore lowers to residual `identity[.]`, while
`nil[A]()` and `nil[A](())` contain the written Unit application and saturate
the Unit layer. UFCS first inserts its receiver and only then submits the
resulting prefix plan to application checking. The receiver-only spelling
omits its list, so `r.>f` normalizes to `f(r)`; a present list must be nonempty,
and `r.>f(())` normalizes to `f(r, ())`. The parser rejects `r.>f()` before the
omitted/present distinction could be erased. `().>nil[A]` normalizes to
`nil[A](())` and saturates because the receiver itself is Unit. Every selected
type stage remains before its written value stage.

Application and UFCS selection read only the resolved callee type and written
packet. They must never consult declaration arity or grouping, parameter
spelling, `Signature` / `HostFn` fields, named-callee identity, provenance, a
macro's private ABI, or parallel metadata to decide whether a value
application exists. These facts may adapt an already-selected runtime calling
convention, but they cannot change completion or residualization.

The consumer impact is narrow and end to end. The surface parser rejects a
present empty UFCS list before it would collapse to the same AST as omission;
the formatter preserves bare and nonempty forms, including bare left-callee
macro splices. Lowering materializes inferred surface types and the direct
empty call's Unit value. The independent Kio' verifier validates the resulting
explicit type/value application order and never reconstructs an omitted
application. `equiv`, `:normalize`, and `kio-gen-rs` consume the same parsed or
lowered shapes; syntax tooling recognizes all four bare forms; LSP diagnostics
carry both repairs; and `kio sig` gains no host-contract spelling or
independent completion rule.

The open-world argument is direct: the resolved callee type and written call
tree are finite inputs fixed before application. Adding another declaration
cannot alter either input, so it cannot change Unit completion, receiver
placement, or the resulting type.

A macro's private result transport is selected after its public call plan.
A natural-result `.` slot always receives Unit, even when the surrounding
context determines the result. It is eligible only when that exact declaration
binder occurs in the result and has no value dependency. A phantom binder, or
one shadowed before the result occurrence, does not qualify. A required-result
`__Type__` slot must be determined before evaluation. Input-related type slots
remain ordinary reflected inputs; their permitted observations follow the
[macro observation boundary](macros.md#observation-and-scheduling-boundary).

The implementation has one semantic evaluation request. Its checked term and
any explicitly returned fill relations are validated and published atomically
through the existing call-local constraints. Private result transport never
turns an unsolved written `_` into a new residual `Forall` or otherwise changes
the public call plan.

Every goal and retained action is consumed before Lowered becomes Prime. The
resulting calls carry explicit type arguments, inferred lambda annotations are
concrete where Kio' requires them, and standalone Prime validation never
reconstructs this inference relation. The parser, formatter, Kio' verifier
grammar, generator, syntax highlighting, and backend IR gain no spelling or
phase form. The LSP and `kio sig` consume the same completed typing decisions
as the ordinary front-end.

The open-world proof is structural: the domain is built only from resolved
callee types, written arguments, enclosing expected types, and explicit
literal annotations. It never scans an ambient declaration set. Adding an
unrelated module-body declaration therefore cannot alter the domain, its fixed
schedule, or its result.

Phase-boundary purity means each later phase consumes only the artifact declared for that phase. A phase-boundary leak is any surface/history/typer-only fact observable after the boundary closes. Use **boundary-local side channel** for temporary scaffolding consumed before a boundary closes by writing into the next-phase AST; use **cross-boundary side channel** for forbidden parallel data consumed after the boundary instead of being represented in the phase input. Keep **no-leak** / **context leak** vocabulary for session, machine, user, worktree, and scratchpad leakage in checked-in artifacts.

### User declarations are not syntax

A normal Kio declaration remains an ordinary declaration in every compiler
phase. A parser, desugarer, typer, substitute pass, structural-recovery or
`route` pass, capability annotator, evaluator, optimizer, or backend
must not grant special typing, lowering, evaluation, control-flow, visibility,
or capability behavior because a user-controlled item has a particular bare
spelling or because its resolved identity equals a compiler-hard-coded or
otherwise distinguished ordinary-library declaration. Replacing a bare-name
comparison with such a fully qualified identity does not repair the design: a
Kio-authored macro such as `match` is still a user declaration, not a
compiler primitive.

Resolved identity itself is ordinary semantic data, not forbidden provenance.
Use it generically wherever the resolved program requires exact identity:
validating a specific capture or visibility edge, comparing nominal types,
ordinary call/member dispatch, linking host declarations, choosing backend
symbols and namespaces, rendering diagnostics, and keying caches. The boundary
is whether the algorithm follows the identity selected by the program, or asks
whether that identity is one compiler-known library item in order to grant it
different semantics.

Parsed argument positions may drive a grammar-defined surface form. For an
ordinary function or macro call, however, positional behavior follows the
resolved call type and its semantic slots; a pass must not index raw source
arguments according to a remembered library ABI before ordinary call
resolution. Declaration spelling, parameter grouping, runtime ABI grouping,
and producer provenance are likewise not alternate semantic authorities.

When a library abstraction appears to need compiler cooperation, first seek a
general transformation over the elaborated structure. If structure alone is
insufficient, stop and present an explicit, general language construct or
capability for authorization; do not hide that construct behind a library name.
Reserved intrinsics and genuine grammar forms are admissible only where the
specification explicitly grants their semantics.

Regression evidence for a repaired violation covers both sides of the
counterfactual: an unrelated user declaration with the tempting spelling stays
ordinary; a differently named or rehomed declaration with the same relevant
ordinary structure receives the same general behavior; and the intended
library behavior survives every admitted reference spelling and call direction
without a name hook. If an authorized explicit capability is selected instead,
vary the name while preserving that capability. Where applicable, cover
qualified and selective imports, same-name declarations in distinct modules,
prefix and UFCS calls, and a changed library-local implementation name. A test
that exercises only the canonical library spelling cannot distinguish a
structural implementation from a spelling- or identity-based cheat.

### Artifact authority

Kio' is a strict subset of Kio, not a privileged compiler-output dialect or an extension language. Every construct and spelling accepted by `kio-prime` is accepted with the same meaning by the full Kio pipeline. Lowering may reject or desugar surface forms and synthesize ordinary subset terms; it must never introduce a Prime-only import, identifier class, AST case, or semantic privilege. The meaning of the resulting artifact is identical whether it came from lowering, a fresh `kio` or `kio-prime` parse, a cache round trip, or dynamic loading. A reserved identifier can keep generated names collision-free only when that identifier class itself belongs to the shared subset; neither the spelling nor a claim of compiler origin proves a visibility or capability fact.

### Signature-history provenance

A sealed `*.sig.kio` is compatibility history, never a second live host
contract. Current bridge-selected source builds the live requirement and
execution inventories. Replay may build a disjoint retained-facade inventory,
using the live-dominant provenance join in [`emit.md`](emit.md) § Retained host
declarations. Never reconstruct provenance from generated spelling, and never
let a history-only item enter loader matching, current-host validation, or an
execution-capable facade plan.

When testing a rebuild from emitted Kio', use the emitted package directly.
An original package's changelog must survive the build itself. Supplying
another copy in the harness can conceal a change to the host interface.

Retained closures keep their own frozen nominal declarations. If one exact
identity has incompatible snapshots, the live snapshot wins and roots that
depend on a conflicting retained snapshot are omitted; two conflicting
retained snapshots suppress every dependent retained root. Never merge, widen,
or select an epoch by replay order. The source-compatibility rule and backend
impacts are in [`emit.md`](emit.md) § Retained host declarations.

If an authorized private edge remains represented after the Prime boundary, it must be both narrow and independently checkable from ordinary shared-subset structure in the Prime artifact plus explicit package dependencies. When a public surface declaration selects one private implementation member, any receiving validator must verify only that exact declared relationship; it must not turn the selection into access to the provider module's other private functions or type members. This constraint does not choose a representation or require the edge to cross into Prime: if an intermediate compiler state cannot carry evidence that survives and validates under a fresh textual round trip, consume that state before Prime. Serialized and cached artifacts may memoize a successful validation under their normal integrity/fingerprint contract, but serialization adds no semantic authority. Direct compilation, emitted-and-reparsed Kio', and validated cache reloads must accept and reject the same authority edges. The runtime `dyn_load_prime` boundary deliberately trusts a precompiled image's function bodies and rederives only the documented structural and host/export-contract edges; successful loading is not full artifact validation.

Compile-time evaluation follows the same rule. `equiv`, the REPL `:normalize` command, user macros, generated-term templates, and future `__comptime__` hooks must all share one reducer contract: input is a Kio'-shaped core term plus an explicit primitive environment. In kio-rs, eval adapters may start from typed `Lowered` plus the boundary-local `Elaborations` table only long enough to substitute known elaborations into an `UncheckedPrime` term; after that boundary closes, the reducer and its caches must not read surface or `Lowered` expressions, `Elaborations`, live inference or resolution state, or any other cross-boundary side channel. Explicit compile-time holes are residual terms in `UncheckedPrime`.

Distinguish the type representation from the authority to inspect it. A [projected type](macros.md#observation-and-scheduling-boundary) carries an immutable snapshot for one invocation. The exact scoped type governs reflection and fills. Structural recursion measures the alias-unfolded type captured at the same time. The `Lowered` representation can preserve unresolved goals. The evaluator may observe only the information in that snapshot. It cannot ask the caller’s solver to complete it. `__term_specialize__` uses an isolated context built from canonical inputs. Keep these transient values out of persistent Prime and [reusable results](macros.md#phase-and-cache-boundary).

Entry points may differ in how they prepare a term, compare results, or reify diagnostics, but the reduction semantics belong to the shared evaluator.

### Function purity versus phase-boundary purity

The language's `pure` marker is a declaration-reference contract for an ordinary `fn`; it is not the phase-boundary property named by this section. Only an ordinary function admits the modifier. The checker examines resolved executable value references in its body, including references nested under lambdas, and admits locals, intrinsics, newtype members, and functions whose own contracts carry `pure`. It does not classify types: signatures, reflected type arguments, and local type annotations may mention host types or any other well-formed type. Do not add purity fields to type, newtype, macro, operator, fold, literal, equivalence, host, or recursive-group representations.

A user-defined macro has no purity bit. Its implementation always executes in the compile-time pure environment. A named implementation and each ordinary function in its transitive helper closure must be a `pure fn`. An implementation declared in the macro's defining module may remain private, and private helpers may appear in any implementation's transitive call closure when ordinary same-module visibility permits them. A cross-module target must be ordinarily importable into the macro's defining module, but need not meet the macro's outward visibility. Captures are different: they are explicitly quoted `__Type__` or `__Checked_term__` runtime dependencies, may name host items, and carry that outward visibility floor because the generated term may retain them. Capturing a host function does not call it during elaboration.

The marker on an ordinary function remains in Kio' long enough for a fresh parser, validated cache load, or emitted-and-reparsed package to reconstruct and validate the contract. An emitted loadable image also retains the marker, but `dyn_load_prime` recognizes only the syntax and does not re-typecheck the trusted body. Macro declarations, implementation-path selection, and the compile-time primitive environment do not cross the persistent Prime boundary. Implementation and helper `fn` declarations remain ordinary package declarations, but `RuntimeErase` replaces a function body gated by a `__Comptime__` proof with an ordinary `__absurd__` body and erases compile-time-only types before persistent Prime. After substitution, run standalone Prime validation over the assembled package. That validation, not producer provenance, decides whether a generated host or unmarked-function reference is allowed in its actual caller.

Consumer impact is deliberately narrow but end-to-end. The surface and Kio' parsers, formatter, Kio' verifier, serialization/cache paths, and `kio sig` retain and validate `pure` on ordinary functions and reject it on every other declaration. The runtime dynamic loader must recognize the same grammar and reject invalid modifier placement, but—like all body typing—it discards the marker after scanning rather than adding an independent purity checker. Syntax highlighting and the LSP continue to treat the existing contextual word as a function modifier. `equiv` and `:normalize` consume the validated term. Host preparation preserves the declaration marker through Enriched and Routed and reuses it through the conservative effect analysis described in [the backend topic](emit.md#callable-purity-and-dispatch-recovery). This adds no source-level arrow-type identity, inference rule, grammar, or independent host-emitter purity policy. Direct compilation and every full-validation textual or serialized round trip retain the same authority without changing the loader's trust boundary.

`__comptime__`-style functionality is host-provided primitive behavior in that explicit environment. It is not ambient access to builtin-module declarations or compiler internals, and builtin module surface still follows AGENTS.md § Universal rules — Builtin modules are approval-gated.

The open-world argument is: evaluation never performs ambient name lookup over the surrounding module body. Adding declarations to a module can affect compile-time evaluation only when a front-end explicitly builds a different Kio'-shaped term or a different primitive environment. Existing terms continue to reduce against the same term graph and primitive table.

Compiler hardening requirement: the full `kio` path typechecks Lowered, substitutes to Prime, and must run the standalone Prime checker over the assembled substituted package before backend consumption. That checker validates artifact authority as well as types; it must not trust that the full pipeline produced the input. Keep `prime::canonical` after elaboration baking on typed-module-cache and auxiliary-module outputs, and after validation on package outputs; its idempotence makes the repeated package/emitter defense safe. Preserve the `surface` / `prime` feature split.

## Complexity checkpoint for compiler design

A narrow language edge that starts spreading special state or branching across
several compiler phases is a reason to stop and compare designs before adding
more machinery. Report the production-code footprint, any new persistent or
transient state, every phase and consumer that must preserve it, cache and
performance consequences, and the simpler contract or architectural options.
Include deletions and consolidation opportunities: line count alone is not the
measure, but a design that removes states or paths is materially different from
one that only adds another exception.

First verify the authority baseline and the current implementation. If the
contract uniquely requires the behavior, complexity is evidence that the
architecture may need a better representation; it is not permission to narrow
the language. If more than one contract is coherent, present the comparison and
wait for the required decision before implementing one. Passing tests, an
already-large branch, or time spent on it does not settle that decision.

## Generated binding hygiene

Numbered local bindings retain their stem and source classification only in
the Surface parameter-pattern extension. The shared placeholder classifier
reads their lexical continuation before operator expansion; generated reserved
slot identities pair the parser-owned pattern ID with the slot index. Neutral
blocks use the same classifier over the following items. A same-stem local
family shadows the old family after its initializer; a different-stem local
family does not introduce a function-body barrier. Actual nested placeholder
lambdas retain that barrier. Existing pattern lowering consumes every numbered
pattern before Desugared, without adding a typechecker or Prime form.

Every value, type, or import binding synthesized by a compiler pass or emitted
backend must be capture-proof. The default is a spelling outside its relevant
user-reachable namespace: rejected by the Kio grammar for an IR binding, or
outside the image of legal Kio names under a backend's identifier mapping for
a host binding. Do not mint an ordinary user-reachable name merely because a
prefix looks private.

Treat each namespace according to the language that consumes the binding.
Value locals, type parameters, and nominal or alias owners may occupy separate
namespaces in one representation and overlap in another. A generated import
introduces its identity into the consuming namespace that actually resolves
it: an unqualified import may bind values or types, while a qualified alias may
bind a module or package name. Maintain and seed each actual namespace
independently; merge sets only where the consuming resolution rules merge them.
A collision-free value name is not evidence that the same spelling is safe in
another namespace.

A deterministic collision allocator is a constrained fallback only when no
legal target spelling can be kept outside the image of legal Kio names. For a
host backend, account for the identifier mapping it controls: first determine
whether escaping or mangling every user-derived name can reserve a class for
generated identities in that namespace. Record why neither the target grammar
nor a reserved mapping class is usable, then seed the allocator from the
complete relevant namespace before inserting the binding. A source span,
counter, hash, unusual prefix, or unused-binding convention makes a collision
less likely; none makes it impossible.

For a value allocator, "complete" includes parameters, lets, nested
lambda/case binders, path heads that a rewrite can move into local position,
prior generated names, and free names newly enclosed when a rewrite widens
scope. At item scope it also includes user-derived emitted functions and
values, fixed package/runtime helpers, wrapper methods, and namespace/object
value members. For a type allocator it includes in-scope `forall` and other
type parameters, type-path heads, alias and nominal owners, prior generated
type names, and free type names newly enclosed or substituted. For an identity
introduced by an import, seed the actual consuming namespace with every
authored, imported, and generated identity visible at the emitted use sites,
including aliases and qualifiers where those are what the consuming
representation binds. Backend sets additionally include the user-derived and
fixed runtime names introduced in that same host namespace, including
generated type aliases, nominal owners, and backend type parameters.

The declaration and every bound or qualified reference must use the same
identity without touching a shadowed inner or outer binding. Substitution
beneath `forall A` alpha-freshens `A` before descent when the replacement has
`A` free, renaming the binder and all of its bound occurrences together; this
applies equally when an occurrence is an applied type head. Keep each private
implementation supply scoped to its lexical or emitted owner: declarations
outside that owner cannot perturb its generated spelling. Adding a colliding
user binding inside that owner may select a different private spelling, but
must never change binding or program meaning. A host-visible facade identity
instead uses the shared
[historical public-name allocation](../../specs/backends/README.md#public-name-allocation):
new native collisions must not rename surviving public entries. Semantic
identity remains separate from the readable spelling allocated to it.

The rule covers local and item-level value bindings; `forall` and backend
generic parameters; generated type aliases, nominal owners, and their bound
uses; and generated imports or import aliases. The same rule applies after
source emission. A generated binding printed by the Kio' backend becomes
ordinary source on a fresh parse, so its hygiene must survive dump → parse →
Prime check without hidden compiler state. A host backend's generated binding
must be disjoint from every user-derived, fixed runtime/helper, and sibling
generated identity in the same host namespace; its rendering must also account
for host keywords and reserved syntax. Compare identities after every
transformation the renderer and host apply — escaping or raw-identifier
decoding, case/Unicode normalization where applicable, truncation, and
mangling — not by raw emitted-string inequality. Property labels and
structural-shape keys used only for lookup are not bindings; a method, type
member, namespace declaration, or other construct that introduces an identity
is.

Evidence is semantic, not prefix-shaped. A collision allocator is tested by
occupying its first candidate in the same namespace under nested shadowing and
asserting declaration/use identity; a reserved spelling is tested against
every legal user-name route into that namespace. Type substitution evidence
forces a free-name collision beneath `forall`, including an applied-head
occurrence. For bindings that reach Kio' source, also cover a fresh-load round
trip; for backend bindings, compile the emitted artifact and exercise the
binding where it is executable. Exact private spellings belong in Rust unit
tests or generator self-tests, not implementation-narrating public goldens.
[`audit-generated-binder-hygiene`](../skills/audit-generated-binder-hygiene/SKILL.md)
inventories the binding sites and checks these proofs.

## Compiler performance architecture

Compiler changes must preserve the performance architecture for both batch commands and LSP workflows. Independent package/module/target/file work fans out through the `maybe_par_iter!` family under the default `parallel` feature; source bodies and LSP syntax data stay lazy until the workflow needs them; `kio check` and `kio build` reuse the Kio-semantic cache layers instead of adding uncached hot paths; LSP analysis stays debounced, backgrounded, cancellable, and able to serve stored full/focused analysis for read-only requests; substantial new hot paths include cache or timing probes so regressions can be diagnosed.

Keep [public check timings](../../specs/cli.md#check-timings) separate from
[internal performance probes](local-performance.md#debug-probes). Observing
a check must preserve its work, results and cache decisions, even on failure.

The optional nested-call UFCS action reads one current full/focused editor
snapshot. Its request-local planner walks the source and Lowered module once,
indexes ordinary call spans, then checks only the selected spine with the
shared public-type splice routine. Rendering uses one lossless skeleton and
flat source fragments, followed by one expression parse; it never rechecks a
workspace per candidate. Token sorting and the strict query's per-call scan
of positive type-slot observations remain explicit request costs. The
`ufcs_refactor_request_scaling` test measures complete requests at increasing
chain lengths with and without unrelated type-slot facts. Ordinary CLI/REPL
and code-action requests excluding refactoring do not run this planner.

When a feature truly needs a serial pass, eager parse, cache bypass, or synchronous LSP analysis, document the ordering/freshness reason in the implementation and add a focused regression guard. When a change adds, removes, or materially changes a performance mechanism, update the inventory below in the same change; update [`audit-compiler-performance`](../skills/audit-compiler-performance/SKILL.md) too when the new mechanism needs a new detection pattern. The audit sweeps for drift.

This table is the discovery inventory; detailed measurements and settled
engineering records live in [`evidence/`](../../evidence/README.md). Follow the
owning code and tests to reassess those records. Backend reuse and cost decisions
follow [Backend quality and implementation cost](emit.md#backend-quality-and-implementation-cost).
An inventory entry identifies a mechanism to assess, not a requirement to
copy it into every applicable backend.

| Mechanism | Hot path | Anchors |
| --- | --- | --- |
| Saved-file analysis | `--linger` can reuse parsed files and a matching source-walk receipt. Reusing a checked package still requires an independent cache hit. | [Session](../../kio-rs/src/cmd/linger/), [tests](../../kio-rs/tests/linger.rs), [argument](../../verification/lean/KioSurface/Saved.md) |
| REPL feedback | Check drafts against the current prompt scope without blocking input. Reuse work only while it still applies. | [Native preview](../../kio-rs/src/repl/preview.rs), [shared analysis](../../kio-rs/src/repl_core/expr_query/preview.rs), [browser exercise](../../website/scripts/browser-site.mjs), [session argument](../../verification/lean/KioSurface/Repl.md) |
| Shared recursive-group step | A multi-member recursive function group emits one ordinary private step function, specialized only by its existing outer type parameters. Each entry retains its initial state and host-loop call; single-member groups retain their inline step. Helper names avoid all source bindings and references, and the generated artifact passes ordinary Prime validation | `kio-rs/src/pass/desugar/mod.rs`; private scaling/hygiene tests, all-backend `rec_group_shared_step` emissions and recursive runtime goldens; measured evidence in [the measurement record](../../evidence/compiler-performance.md#shared-recursive-group-step) |
| JS/TS prepared host-root reuse | Each emitted module constructs one immutable native-function root per referenced prepared host site. Deterministic exact-site names preserve parallel item emission and whole-module caching; type/value advancement and native invocation stay at their original use sites | `kio-rs/src/backends/js/emit.rs`; exact-site, staging, unused-site and warm/cold cache guards; measured evidence in [the measurement record](../../evidence/backend-performance.md#js-and-typescript-host-root-reuse) |
| JS/TS static value-group extraction | A signature stage with multiple known source parameters binds them directly from its canonical product, using the existing private argument binding as a flat cursor. Each spine edge is read once; the last parameter receives the whole remaining value, even when it is itself a product. This removes a temporary array and runtime unpacking loop without changing argument packing, public types, stage boundaries, or shared data. Emitted text grows linearly in parameter count, with no added host-parser nesting | `kio-rs/src/backends/js/emit.rs`; flat/linear arity, whole-tail, stage and name-hygiene units; runtime grouping controls and measured evidence in [the measurement record](../../evidence/backend-performance.md#js-and-typescript-signature-group-binding) |
| Python/Java direct canonical-product access | An interpreted value stage binds its existing signature names while walking the canonical domain once, with the final name receiving the whole remaining value. Python's private callable carrier passes that domain directly; its single-slot projection walks only the selected prefix without collecting every slot. Nullary groups, unary Unit, captured environments, target evaluation and type-stage timing retain their meaning; host argument accumulation retains its separate slot collection | `kio-rs/src/backends/python/runtime.py`, `kio-rs/src/backends/java/runtime.java`; each emitter's `guest_binding_does_not_collect_argument_slots` guard, Python's `product_projection_does_not_collect_argument_slots`, existing staged-call/projection runtime goldens, and bounded runtime/allocation evidence in [the measurement record](../../evidence/backend-performance.md#python-and-java-canonical-product-access) |
| Go statement-oriented body lowering | Explicit destinations and source-ordered child materialization emit ordinary Go control-flow statements instead of nested call-once closures. The recorded wide-label artifact bounds protect practical Go compilation; function values and required conversions retain their own closures | `kio-rs/src/backends/go/emit.rs`; `ai/topics/emit.md` § Runtime model; `test-data/emissions/go/wide_label_statement_lowering` measured IIFE and line-length guards, with the measurement commit cited by its `run.sh` |
| JS/TS and Python statement-spine execution | JS/TS render a contiguous `Let`/`Seq` body spine inside one call scope, retaining nested lexical blocks and separate shadow-initializer scopes. Python advances along that spine iteratively while preserving copy-on-bind environments. Initializers, nested functions, and ordinary calls keep their separate execution boundaries | `kio-rs/src/backends/js/emit.rs`, `kio-rs/src/backends/python/runtime.py`; private scope-count/evaluator-reentry guards, `exec_statement_spine_stack`, `exec_statement_spine_scopes`, and [the depth evidence](../../evidence/backend-performance.md#sequential-statement-call-depth) |
| Typed runtime-plan storage | The shared runtime-IR serializer constructs and interns body plans only for consumers whose execution needs type-stage metadata; erased consumers omit them. Java's compiler-side plans retain deterministic first-occurrence IDs, exact source-use IDs, semantic nodes, capabilities, binders, roots and nominal identities; storage identity omits only diagnostic binder spans. Serialized execution keeps root/node edges. The common value planner also serves native type rendering independently of runtime serialization | `kio-rs/src/backends/{value_plan,serialized_runtime_ir,boundary_facade}.rs`, Java emitter; exact-key/discriminator, erased/typed omission and scaling units, `value_plan_size` emissions, and measurements in [the measurement record](../../evidence/backend-performance.md#typed-runtime-plan-storage) |
| Shared literal Unit beta reduction | A literal with exactly one empty value stage reduces to its body after evaluating any explicit Unit argument exactly once. It introduces no binding or substitution and preserves returned closures and capture. The neighboring unary rule also requires exactly one value stage, so neither rule consumes a later value/type stage | `kio-rs/src/pass/optimize.rs`; nullary firing/no-op mutation, effect/capture and staged no-fire units, `exec_literal_beta_stage_order` runtime regression; measured evidence in [the measurement record](../../evidence/compiler-performance.md#shared-literal-unit-beta-reduction) |
| Settled type slots and checked-call replay | Fills type-slot materialization normalizes the same original input once within one immutable store/delta boundary; snapshot reflection retains its original two-pass behavior. Full substitution moves owned arguments into recorded call stages and borrows recorded type trees; Full and Prime share canonical-slot consumption while retaining phase-specific conversion. [Measurements](../../evidence/compiler-performance.md#settled-type-slots-and-checked-call-replay). | `kio-rs/src/pass/typecheck_core/{call_args,goals}.rs`, `kio-rs/src/pass/typecheck_core/apply/fills.rs`, `kio-rs/src/pass/substitute/{mod,checked_call_tests}.rs`, `kio-rs/src/prime/typer.rs`; exact scope/type/error, actual probe-count, owned-allocation and shared-slot guards; bounded `settled_type_slot_materialization_cost` and `recorded_call_stage_cost` comparisons |
| Demand-initialized replay requalification | Each replay input constructs its fresh Prime type requalifier only when a recorded identity-canonical type needs it; disabled evaluator and eager whole-module contexts remain distinct. Capture replay constructs its separate requalifier only for an external capture. Immutable module/elaboration inputs, per-input publication, lexical reset and exact alias allocation remain unchanged; no state is shared across inputs | `kio-rs/src/pass/substitute/mod.rs`, `kio-rs/src/pass/typecheck_full.rs`; actual-constructor firing controls, eager-reference binding equality and matched complete-case measurements in [the measurement record](../../evidence/compiler-performance.md#demand-initialized-replay-requalification) |
| `parallel` feature + `maybe_par_iter!` family | Independent package, module, target, file, and snippet fan-outs | `kio-rs/Cargo.toml`, `kio-rs/src/par.rs`, `kio-rs/src/cmd/package_fanout.rs`, `kio-rs/src/cmd/check.rs`, `kio-rs/src/cmd/build.rs`, `kio-rs/src/backends/mod.rs` |
| Selective source warnings | Pass the consumer’s requested warning kinds to analysis. Private and scoped declarations share a reachability graph, so either can require it. Skip the module warning walk when no requested kind needs it. Key cached package findings by their selection. A complete validated report can serve a narrower request. Publish complete reusable typed-module facts only. Full authored corpus reports, editor diagnostics and the Rust API each request all findings. | `kio-rs/src/{unused_code,cmd/check,cmd/compilation_warnings,cache/package_check}.rs`, [warning-cache proof](../../verification/verus/package-warning-cache/README.md), [measurements](../../evidence/compiler-performance.md#selective-source-warning-analysis) |
| Lazy module parsing and forced bodies | Package walking reads each source once in inventory order, parses independent regular-module headers through the parallel shim, then consumes results in inventory order so completion order cannot select diagnostics. Bodies remain deferred for cache summaries and focused LSP analysis; the sequential feature path shares the same collection protocol | `kio-rs/src/package_collection.rs`, `kio-rs/src/package_collection/build_input_tests.rs`, `kio-rs/src/pass/parser/`, `kio-rs/src/cmd/check.rs` |
| Macro artifact selection before copying | Artifact preparation applies its existing source cutoff and exact function selection to borrowed items before cloning them; non-function items, module metadata, imports and subsequent validation retain the same order and contents. Package-backed and auxiliary-module preparation share the helper, without new cache state. [Measurements](../../evidence/compiler-performance.md#macro-artifact-selection-before-copying). | `kio-rs/src/pass/typecheck_full.rs`, `kio-rs/src/pass/typecheck_full/eval_module_copy_tests.rs`; exact-module/cutoff equality, actual clone counts, clone-before-filter causal, and same-binary `eval_module_copy_cost` comparison |
| Build output preflight inventory | One ordinary source-path inventory and one parsed root manifest per selected package feed a global output-conflict check, then scheduled analysis consumes that same inventory and manifest. The barrier retains paths and manifests, not ordinary module source or ASTs; fresh emission and cache restore follow one admission pass. A temporary file created exclusively inside each selected output is looked up through input and output ancestors to establish physical containment. Independent packages and targets can then publish in parallel. Preflight precedes the per-package frontend interval, so cost comparisons use whole-build elapsed time and peak memory | `kio-rs/src/package_collection.rs`, `kio-rs/src/cmd/build/output_guard.rs`, `kio-rs/src/cmd/check.rs`; counting/source-size tests and multi-package cost checks cover the retained-state and no-rewalk boundaries |
| Ordered cancellable focused-module force/lower fan-out | A focused LSP request maps only its existing conservative same-package dependency closure through `maybe_par_iter!`, retains input order, selects the deterministic first error before merging, and never publishes a cancelled or partial batch. The no-`parallel` feature path uses the same collection and publication protocol sequentially | `kio-rs/src/cmd/check.rs`; causal overlap, order, cancellation, first-error, fallback, and measured-win evidence in [the measurement record](../../evidence/compiler-performance.md#ordered-cancellable-focused-module-forcelower-fan-out) |
| Package-check cache | Warm `kio check` package skip; warm no-equiv `kio test` fast path (reuses the same entry). Globally and package-locally disabled caches bypass whole-source hashing; `kio build` still hashes and warms every active package cache. Reload validates the exact semantic header/key and encoded-body digest before accepting the cached package summary; a following store atomically repairs an invalid entry | `kio-rs/src/cache/package_check.rs`, `kio-rs/src/cmd/check.rs`, `kio-rs/src/cmd/test.rs` |
| Content-addressed typed-module cache | Warm typecheck within one package and across byte-identical module inputs copied into distinct package roots during one corpus run. The semantic key contains the compiler/cache identity, pipeline, declared module path, exact source, and sorted reachable ordinary-import and macro dependency fingerprints. An [ordinary dependency](../../verification/verus/typed-dependencies/dependency-keys.md) includes each binding that gives its signatures meaning. Hash the provider with its selector and local name. An unordered collection of paths alone loses alias changes. Operator, fold, and macro implementation paths add no hidden direct-FQN edge because every cross-module target is reached through a written import. Package naming and build/bridge configuration are validated independently and remain diagnostic rather than key inputs. Cyclic dependency reachability is computed independently and iteratively per root: composing all module fingerprints costs `O(V · (V + E) · log V)` time with `O(V)` scratch, trading repeated bounded traversal for no SCC/index state whose performance value has not been measured. Globally or package-locally disabled caches bypass this fingerprint, closure, and key work. Publication validates both the exact key and the encoded-body digest before accepting a concurrent winner. An optional compressed warning section in the same entry retains source-local graph facts, diagnostic spans and removal hints. Reads validate these facts against the current source and reuse them only with a valid typed hit. A current package warning proof bypasses optional decode. Continued checks still resolve aliases and compute visibility and reachability across the current package. [Measurements](../../evidence/compiler-performance.md#source-warning-facts-on-typed-module-hits). Ordinary build jobs can share a typed root for this run. Scripted cases use a private typed root under their own invocation. Neither path enables caching for a package that disabled it. | `kio-rs/src/cache/typed.rs`, `kio-rs/src/cmd/check.rs`, `ci/src/checks/cases.rs`, `ci/src/checks/cases/invocation.rs`, `kio-rs/tests/package_check_cache_skip.rs` |
| Structural type interner, package-version user-macro memos, and per-analysis artifact memo | Structural semantic nodes may be interned across package versions. Each handle is 32 bytes on 64-bit targets and retains an optional `Arc` exact concrete view when its source metadata, path-segment spans, forall presentation, ABI/capabilities, phase extension, or descendants differ from the shared node; the handle also carries an optional occurrence-local `Arc` requirement site containing its declaring file and span. Exact-presentation reuse compares that site as well as the concrete view; semantic pointer equality, hashing, and memo keys remain node-based. Populated handle clones share the site, while a new header or projected site allocates its source record and owned path. These sites are transient diagnostic data, not shared semantic-node or serialized phase authority. A polymorphic-instantiation memo hit with the same key representation remains zero-recompute. A semantic entry with a distinct concrete key view is instead an honest presentation miss: substitution and interning derive the current call's concrete result because the cached result carries the first call's recursive source presentation, but only the single semantic entry remains stored. This bounded recomputation avoids both leaking the first writer's presentation and an unbounded per-presentation cache without making persistent keys span- or name-sensitive. [Exact-view cost record](../../evidence/compiler-performance.md#structural-type-interner-exact-view-cost). Derive template reuse from the actual evaluator inputs. Keep the source of a term (caller slot, bound name or capture), exact snapshots, captured imports and preferred export bindings distinct. Follow the [guard and replay argument](../../verification/lean/KioSurface/MacroReuse.md) for both batch sharing and memo hits. A macro template owns one immutable `CheckedTerm` and borrows its exact result type through `result_ty()`; memo hits share that checked term, and callers convert the borrowed type directly to Lowered. The ownership and cached-diagnostic guards in `memo/template_result_tests.rs` exercise the real memo miss/hit paths. Content-dependent template, prepared-value, evaluation, and polymorphic-instantiation memos live in an opaque package-version revision; the LSP revision store replaces it when the package fingerprint changes, reuses it when a disappeared focus target falls back to full analysis, and never exposes the reusable memo handle separately from a bound analysis scope. Each fresh `PackageTypecheckScope` is bound to the concrete package or auxiliary-module context it may inspect. The scheduled frontend installs every module that can be forced in that run before constructing the scope, so the lowered package remains one immutable snapshot throughout typechecking. The scope's artifact singleflight pairs one validated evaluator artifact with its exact staged implementation per provider module, macro name, and capture-import vector. Eager result inference and deferred module batches share the artifact within that analysis, but no artifact survives into another analysis. Artifact staging rechecks the provider declaration and reachable helper closure into fresh elaborations; staging and validation use private sequential entry points because they can run inside a singleflight winner, where waiting Rayon workers could otherwise starve nested work | `kio-rs/src/pass/typecheck_core/{intern,memo}.rs`, `kio-rs/src/pass/typecheck_full.rs`, `kio-rs/src/cmd/check.rs` |
| Imported newtype-variance memo | One strict-positivity request derives an exact imported provider module's newtype variance table once, retains its ready result in the request-local `VarianceEnv`, and reuses it at every branching occurrence. The resolved package's import graph and exact written provider path determine the lookup; an in-progress entry remains a conservative fail-closed recursion guard. No result crosses the request, module analysis, or phase boundary | `kio-rs/src/pass/typecheck_core/variance.rs`; deterministic firing and avoided-derivation evidence in [the measurement record](../../evidence/compiler-performance.md#imported-newtype-variance-memo) |
| Exact nominal-scope/provider acceleration and persistent alias contexts | Repeated nominal-head resolution and transparent-alias materialization. Each validated `TopLevelScope` optionally owns one `Arc`-shared index of its written type-shaped selective and qualified type-import edges; modules without such edges retain no index allocation. One call-scoped `NominalProvider` lazily caches exact owner handles, written-edge terminals, and negative borrowed-target lookups without granting spelling-based authority. Alias traversal extends structurally shared exact binder/alpha/frontier maps instead of cloning cumulative scopes, memoizes the free-rigid-name summary of each exact selected virtual view, and threads the incremental alpha allocator across nested alias owners. Phase transformations rebuild the scope from the transformed module so no stale acceleration state crosses a phase boundary. Debug/serde/cache fingerprints continue to derive from the authoritative module/import graph, never the acceleration state | `kio-rs/src/pass/resolve.rs`, `kio-rs/src/pass/typecheck_core/{aliases,persistent_exact}.rs`, `kio-rs/src/cmd/check.rs`, `kio-rs/src/pass/substitute/mod.rs`, `kio-rs/src/prime/typer.rs` |
| Shared annotation/header plans and persistent lexical views | Lambda headers and partial local annotations are classified once before mutation, then the same plan is consumed by direct, retained, and Prime policies. A stack-consumed closed plan borrows the active lexical slice and creates no transport, goal owner, subscriber, or heap state. A plan that must move promotes one exact ambient prefix into the structurally shared `PersistentExactNameMap`; sibling plans clone that root in O(1) and extend only their narrow lexical child. Sparse source-occurrence transport is allocated only when transparent-alias materialization must relate a written `_` to emitted occurrences. This state is transient and never enters serialized, cached, or public phase artifacts | `kio-rs/src/pass/typecheck_core/{annotation_plan,persistent_exact,kind_scheme,apply}.rs`, `kio-rs/src/prime/typer.rs` |
| Empty-hole completed-argument equivalence | Final application completion uses ordinary identity-aware equivalence when no private application-hole parameters or substitutions remain. Successful comparisons avoid the generic hole solver; mismatches fall through to that solver to preserve its structural diagnostic descent, and every nonempty hole state retains the solver unchanged | `kio-rs/src/pass/typecheck_core/apply.rs`, `kio-rs/src/prime/typer.rs`; firing, no-op, diagnostics, and measured-win evidence in [the measurement record](../../evidence/compiler-performance.md#empty-hole-completed-argument-equivalence) |
| Empty-substitution semantic-call handle reuse | Semantic-call selection shares the immutable interned solver, written-diagnostic, and result handles when the substitution is empty and the computed identity-canonical bit exactly equals that handle's existing bit. Every nonempty substitution and every provenance downgrade retains reconstruction, so sharing grants no new identity or phase authority | `kio-rs/src/pass/typecheck_core/apply.rs`; the four provenance cells, nonempty no-op boundary, genuine unfixed RED, and matched measured win in [the measurement record](../../evidence/compiler-performance.md#empty-substitution-semantic-call-handle-reuse) |
| Goal-free retained-publication validation proof | A Lowered owner close performs the complete publication validation once, then may carry the exact canonical goal-free `ScopedType`, rigid scope, store/context/module capability, root kind, and next direct-owner destination in a private move-only typestate. A later direct-parent/root close preserves owner/delta/revision preparation, exact scope extension, source order, and atomic commit while skipping the already-completed scoped-goal-chain, goal-usability, canonicalization, zonking, function-scheme-shape, kind, and publication-escape walks. Pending, noncanonical, and goal-bearing values retain the complete path until those checks first produce the proof; no proof enters Prime, serialization, or a cache | `kio-rs/src/pass/typecheck_core/goals.rs`, `kio-rs/src/pass/typecheck_full/publication.rs`; causal, no-op, adversarial, and measured-win evidence in [the measurement record](../../evidence/compiler-performance.md#goal-free-retained-publication-validation-proof) |
| Deferred-tail classifier and runtime-adapter arenas | Candidate-bearing marked-argument recipe classification and lifted-callback materialization. The classifier's copyable symbol handles refer to invocation-local pair nodes; each pair is marked at most once per semantic role, and lexical binders restore the prior mapping without cloning the live alias environment. The materializer independently separates an optional rebuilt checked subtree from a copyable public/selected/product result handle, allocates one pair node per changed pair occurrence, and rebuilds opaque ancestors whose descendants were retyped. Both arenas, role marks, aliases, and rebuilt-term state are transient and never enter cached, serialized, or public phase artifacts | `kio-rs/src/pass/typecheck_core/apply/fills.rs`, `kio-rs/src/normalization.rs` |
| Equiv-discharge cache and shared streaming key prelude | Warm `kio test` equiv normalization reuse; the body-free evaluator package structure (package file, module paths and imports, non-function declarations, and function headers), primitive environment, and newtype inputs are sanitized and streamed once into a fixed-size digest before the parallel fan-out; each per-`equiv` key adds its substituted terms and the owner-aware transitive closure of reachable function bodies. Reload validates the exact key and encoded-result digest; a following store atomically repairs an invalid entry | `kio-rs/src/cache/equiv.rs`, `kio-rs/src/cmd/test.rs` |
| Operation-owned evaluator driver and iterative final-owner release | Driver-controlled expressions, applications, reflection callbacks and comparison probes retain execution depth in heap-backed continuations. Inline/spilled argument storage, lazy active-call records and borrowed capture ranges are operation-local. Shared evaluator payloads transfer their recursive children into an iterative drain at final release, including escaping values; local checked-term worklists cover reification, result validation, generated-name canonicalization and template replay. Type reconstruction, replay ABI canonicalization, scope-aware type requalification/phase conversion and packet copying are iterative, and transient reconstruction results have single-owner iterative release. Reflected types charge their type and kind structure against the existing exact-call memo-key budget before key construction. This is correctness-primary stack-safety machinery: call records, worklists, payload ownership and retained buffer capacity remain costs in complete-path performance measurements | `kio-rs/src/normalization/{execution,ownership,checked_traversal,replay,type_traversal}.rs`, `kio-rs/src/normalization/execution/` |
| Compile-time evaluator memo caches | Repeated `equiv` / compile-time reduction within a run — fn-closure, eval-function, type-view, and exact-call memoization, admitted only for `memo_candidate` functions | `kio-rs/src/normalization.rs`, `kio-rs/src/pass/typecheck_core/memo.rs` (cache wiring and `ptr_eq` reuse tests); the `equiv` golden corpus is the firing coverage |
| Linear recursive-signature context partition | Signature replay collects exact-owner type-reference edges once per live canonical epoch with hash-indexed binder shadowing, preserves duplicate written edges for the iterative SCC walk, restores canonical member/component order with one node scan, and compares each retained context with its SCC through one ordered merge. Contiguous canonical module runs, context hashes, and a member bitmap avoid per-declaration or per-context tree work. All indexes and counters are invocation-local or test-only and enter no signature artifact | `kio-rs/src/pass/resolve.rs`, `kio-rs/src/sig/validate.rs`; production-firing, exact-context no-op, graph-work counts, and the avoided nested scan in [the measurement record](../../evidence/compiler-performance.md#linear-recursive-signature-context-partition) |
| Indexed fresh-signature origin slices | Signature replay indexes candidate module existence once, constructs each origin's name-only package from referenced heads and import-collision peers, and reuses that validated package for identity qualification. Final epoch construction records each module's first present compile-time import during its declaration pass, before recursive-context deduplication. Independent bounded-size declarations with bounded import lists build one bounded slice each and require one traversal per final epoch construction across modules; ordered indexes retain logarithmic factors. Error diagnostics use the complete name-only origin view, and final semantic validation still checks the complete canonical epoch before and after removals. Indexes and packages are invocation-local; construction and traversal counters are test-only | `kio-rs/src/sig/{validate,replay}.rs`; construction-seam firing, independent restoration of both whole-epoch paths and the per-module scan, slice/full equivalence, and recorded operation counts in [the measurement record](../../evidence/compiler-performance.md#indexed-fresh-signature-origin-slices) |
| Package-scoped signature identity index | One complete package-signature check shares an existing exact package-owned typecheck scope across its module checks, so the scope's lazy identity-alias index is built once. The scope is fresh for each invocation; individual-module checks keep fresh scopes, and package/module pointer assertions and execution policy remain unchanged. This is the same invocation-local ownership mechanism used by ordinary package typechecking, with no cross-package or persistent reuse | `kio-rs/src/pass/typecheck_core/modules.rs`; actual index-item/build counts, the restored per-module-scope causal, equivalence controls and recorded operation counts in [the measurement record](../../evidence/compiler-performance.md#package-scoped-signature-identity-index) |
| Direct recursive-component classification | Label expansion, projected declaration emission, split fixes, and recursive-group diagnostics classify each existing SCC from its size or singleton self-edge instead of rescanning the complete cyclic-component list. Classification examines at most the existing components and graph edges, retains projected owner self-edges, and adds no index or phase state | `kio-rs/src/pass/resolve.rs`, `kio-rs/src/pass/resolve/type_rec_classification_tests.rs`, `kio-rs/src/pass/label_elab/mod.rs`; actual-query, examined-edge, complete-output, mixed/projection, scan-restoration, and measured evidence in [the measurement record](../../evidence/compiler-performance.md#direct-recursive-component-classification) |
| Ordered recursive-group recovery correspondence | `route` pairs each source recursive-type member with its phase-rebranded member through the converter's one-for-one order rather than rescanning the source group by name for every newtype. Cardinality, variant, name, and binder equality are checked as phase contracts before declaration-owned binders protect payload alias unfolding. The pass retains no index or cache state | `kio-rs/src/pass/route.rs`; collision-sensitive wide-group firing, mutation, and measured evidence in [the measurement record](../../evidence/compiler-performance.md#ordered-recursive-group-recovery-correspondence) |
| Declined optimizer rewrites | Make the decision on borrowed input when possible. A declined rule must preserve the original tree, including the types consumed by routing and emission. Check the returned tree with distinct types at adjacent nodes. | [Match fusion](../../kio-rs/src/pass/optimize.rs) and [optimizer proofs](../../verification/lean/KioSurface/Optimization.md) |
| Haskell product projections | One pattern selects a nested field. Shared lazy tail bindings avoid traversing a whole product repeatedly while preserving field demand. | `kio-rs/src/backends/haskell/native.rs`, [demand test](../../test-data/emissions/haskell/pure_value_demand/) and [measurements](../../evidence/backend-performance.md#selecting-fields-of-haskell-products) |
| Passing a complete product | Reuse a local product when one value stage selects all its components in order, including its final tail. Check conversion and evaluation order at each use. | `kio-rs/src/backends/product_rebuild.rs`, [argument about call order](../../verification/lean/KioSurface/Backend.md#passing-a-complete-product-to-a-call) and [measurements](../../evidence/backend-performance.md#passing-a-complete-product-to-a-call) |
| Bounded tuple-let recovery | The shared Enriched optimizer removes exact ordered product reconstruction and propagates complete typed slot projections without fresh binders. At most one computed or repeated slot keeps the original binding; capture, escape, unsupported-layout and eager literal-conversion boundaries decline propagation. Nested candidate scans can overlap | `kio-rs/src/pass/optimize.rs`; private firing/no-op and effect/capture guards, public packet-effect runtime cases, and [runtime and bounded compiler-cost evidence](../../evidence/compiler-performance.md#bounded-tuple-let-recovery) |
| Shared callable-purity proof | Structural conditional/either recovery and optimizer let fusion/DCE reuse validated declaration purity retained through Prime, Enriched, and Routed. A conservative expression walk distinguishes effect-free evaluation from capability-free values, checks supplied callbacks, and respects lexical shadowing; unknown factories retain eager evaluation order. Per-consumer facts follow exact local and imported declarations, without callee-body traversal or a package-wide effect solver | `kio-rs/src/pass/purity.rs`, `kio-rs/src/pass/structural_recovery.rs`, `kio-rs/src/pass/optimize.rs`; firing, negative controls, cache invalidation, and measured avoided factory calls are recorded in [the measurement record](../../evidence/backend-performance.md#callable-purity-dispatch-recovery); that record also carries bounded compiler cost observations |
| Enriched-IR cache | `kio build` structural recovery + optimization reuse. Newtype inputs retain each consumer's written local, selective, or qualified lexical head plus the exact canonical owner/declaration identity; same-provider aliases share inverse-pair semantics without admitting unrelated same-spelled declarations. Keys also include each consumer's visible declared-pure function facts, including imported markers. Reload validates the exact key and encoded-module digest; a following store atomically repairs an invalid entry | `kio-rs/src/cache/enriched.rs`, `kio-rs/src/pass/resolve.rs`, `kio-rs/src/pass/structural_recovery.rs`, `kio-rs/src/pass/optimize.rs`, `kio-rs/src/cmd/build.rs` |
| Emit and artifact caches | `kio build` backend output reuse. Reload validates every exact semantic header/key field and the emitted-text or deterministic content-tree digest before accepting an entry. A following store atomically repairs an invalid entry, and publication accepts only an exact validated concurrent winner. Disabled caches take the ordinary uncached emit path without artifact fingerprint rendering or emit-key context rendering / serialization; semantic target validation, signature handling, and backend preparation still run | `kio-rs/src/cache/emit.rs`, `kio-rs/src/cache/artifact.rs`, `kio-rs/src/cmd/build.rs`, `kio-rs/src/backends/` |
| Bounded Python typed-stub packages | Python stub rendering partitions the one prepared declaration inventory into deterministic private modules of at most 256 declarations, qualifies cross-shard references to their one defining module, and re-exports every shard through one public `__init__.pyi`; it does not duplicate declarations or repeat semantic preparation. This is correctness-primary host-checker scaling rather than a latency optimization. [Host-checker scaling evidence](../../evidence/compiler-performance.md#bounded-python-typed-stub-packages). | `kio-rs/src/backends/python/stub.rs`, `kio-rs/src/cmd/build.rs`, `ci/src/checks/artifact/python.rs`, `ci/src/checks/artifact/python/layout.rs`, `ci/tests/checks.rs`; deterministic structure, cross-shard identity, strict Pyright/mypy execution, runtime/type-view coexistence, stale-artifact replacement, and missing-shard/re-export guards are focused there |
| Exact Python TypedDict definition sharing | Class-form structural dictionaries retain every prepared-site name, but equal ordered field annotations and equal selected TypeVar identities/order share one definition through ordinary aliases. One render-local ordered map retains only exact keys and representative names; functional TypedDicts, nominal carriers, protocols, and recursive expansion keep their existing paths. [Definition-sharing evidence](../../evidence/compiler-performance.md#exact-python-typeddict-definition-sharing). | `kio-rs/src/backends/python/stub.rs` exact-key/no-op unit, `test-data/emissions/python/typed_dict_definition_sharing` portable definition-count proxy, `test-data/emissions/python/typed_stub_skin` strict host interface, and the exact Python `dyn_load_prime` POC |
| Kiodoc snippet cache | Package checks key the ordered paths and bytes written to scratch. Packages with targets or documentation paths need a fresh layout check, so they bypass verdict reuse. Parser checks key the selected file kind and rewritten source. Readers validate the key and result digest. A package verdict that differs from the declared expectation is recomputed for the compiler diagnostic. | `kio-rs/src/kiodoc/cache.rs`, `kio-rs/src/kiodoc/validate.rs` |
| Semantic cache GC | Bounded on-disk semantic-cache growth | `kio-rs/src/cache/gc.rs`, `kio-rs/src/cmd/cache.rs` |
| LSP open-document caches and bounded stored analysis | Syntax requests and hover/definition/references/completion data. A focused shard and its freshness watermark exist only while its document is open; closing the document drops both. Publishing a successful full analysis advances the watermark for each focused lifecycle whose file appears in that analysis and whose current open-document version the full snapshot covers, preventing older in-flight focused results from resurrecting state. It drops only those focused shards whose snapshots are no newer than that full snapshot. Failed full analyses do not evict shards, and newer, version-uncovered, or unrelated shards remain available. Completion additionally authenticates relevant dependency freshness and the snapshot's captured canonical-path/source identity before reusing typed metadata; a stale dependency schedules focused background refresh, while unrelated overlay edits do not invalidate completion metadata. Authenticated expression completion builds its declaration/provider indexes once per request and reuses them across candidates; this adds no persistent resolver or analysis cache | `kio-rs/src/lsp/state.rs`, `kio-rs/src/lsp/snapshot.rs`, `kio-rs/src/lsp/mod.rs`, `kio-rs/src/lsp/completion.rs` |
| LSP signature argument presentation | Existing editor-facts collection records type-free source roles and selected public-type packet slices through atomic checker publication. Sparse position-index storage is bounded by checked call occurrences, layers and written arguments, lives with its analysis, and is absent outside editor collection. Source-call lookup does not visit unrelated calls; copied observations must agree. Declaration labels are display-only projections, with one UTF-16 pass for negotiated offset labels. No extra checker, module walk, persistent cache or runtime transcript is introduced | `kio-rs/src/pass/typecheck_core/apply.rs`, `kio-rs/src/pass/typecheck_full.rs`, `kio-rs/src/pass/typecheck_full/publication.rs`, `kio-rs/src/lsp/signature_help.rs`; source-count, publication, copied-observation and wide-label work tests |
| LSP debounce, focused work, cancellation, and worker threads | Interactive diagnostics and typed foreground requests | `kio-rs/src/lsp/worker.rs`, `kio-rs/src/lsp/cancel.rs`, `kio-rs/src/cmd/check.rs` |
| Request-local whole-chain UFCS refactoring | One source/Lowered call-span inventory and one lossless source skeleton per requested action, shared public-type splice proof on the selected spine, and one contextual expression parse. Complete-request probes include increasing chain length and unrelated positive type-slot facts; no workspace recheck per candidate or persistent request cache | `kio-rs/src/lsp/ufcs_refactor.rs`, `kio-rs/src/lsp/ufcs_refactor/{source,tests}.rs`; `ufcs_refactor_request_scaling` |
| Timing, cache, and sampled-implementation replay probes | Use `--case-seed` for case selection, `--impl-seed` for backend and version draws, and `--gen-seed` for generated inputs. Compare actual assignments and input inventories before attributing a timing change. | `kio-rs/src/timing.rs`, `kio-rs/src/cmd/build_timing.rs`, `kio-rs/src/cmd/check.rs`, `kio-rs/src/lsp/worker.rs`, `kio-rs/src/cache/`, `ci/src/checks/options.rs`, `ci/src/checks/host.rs` |
| Native CI resource scheduler | One Rust engine shared across worktrees owns `work`, optional capacity-one `cargo`, and `compiler` admission in canonical order. Work defaults to `std::thread::available_parallelism`; omitted compiler capacity uses paced best-effort aggregate feedback, bounded by live CPU and fixed ceilings. One small transient record is read and updated by the FIFO head under the existing state lock; fixed-only activity bypasses it. Idle, unavailable, stale, malformed, and unwritable paths preserve a one-producer fallback. Feedback is not a per-command reservation or OOM guarantee. The versioned compiler trace renders typed decisions outside the state lock and classifies no tool. Unix inherited descriptors, Windows suspended spawn/Job Objects, and isolated readiness keep resource leases tied to the supervised process tree | `ci/src/exec.rs`, `ci/infra/kio-ci-scheduler-rs/src/standalone.rs`, `ci/infra/kio-ci-scheduler-rs/src/{compiler_admission,compiler_feedback,compiler_trace}.rs`, `ci/infra/kio-ci-scheduler-rs/src/compiler_feedback/host.rs`, native runners; policy/cadence/fallback, current-client minima, queue/trace, lifetime, readiness and platform controls are swept by `audit-compiler-performance` §§ 7–8 |
| Corpus discovery and selection | Discover cases and validate their metadata before sampling. Resolve eligible routes and share source checks across host assignments. Inspect the plan with `kio-ci test preview`. | `ci/src/corpus.rs`, `ci/src/checks/selection.rs`, `ci/src/checks/cases.rs`, `ci/src/plan/compile.rs` and [matched measurements](../../evidence/ci-performance.md#a-mixed-run-through-both-ci-entry-points) |
| Lazy dynamic-Prime driver preparation | Only selected dynamic cases need the loader. Share its preparation result within the run and reuse complete builds keyed by the compiler, builder and assembled source tree across runs. | `ci/src/checks/cases/dynamic.rs` and [driver preparation measurements](../../evidence/ci-performance.md#phase-local-dynamic-prime-driver-preparation) |
| Authored golden warning cache reuse | Collect each invocation’s diagnostics separately. Check authored packages that reports did not cover. A regular case without explicit warning expectations may reuse its workdir cache. Keep auxiliary roots, custom scripts and independent cold checks separate. | `ci/src/checks/warnings.rs`, `ci/src/checks/warnings/inventory.rs`, `ci/src/checks/warm.rs` and [warning measurements](../../evidence/ci-performance.md#warning-reports-in-scripted-cases) |
| Streaming and reusable dynamic-loader declaration scopes | The Kio-authored dynamic Prime loader streams its unprocessed suffix and reversed processed prefix, then reuses the exact scope advanced past one successfully resolved declaration only for a later declaration with the same owner and a strictly increasing cutoff. Owner/cutoff discontinuities and intervening source-local host functions rebuild the complete scope | `test-data/poc/dyn_load_prime/workdir/src/loader.kio`, `test-data/poc/dyn_load_prime/run.sh`; firing, fallback, and measured evidence in [the measurement record](../../evidence/compiler-performance.md#streaming-and-reusable-dynamic-loader-declaration-scopes) |
| Exact public bridge scope for scripted dynamic-load hosts | Each `DYN_LOAD_HOST` success golden builds the full loader and exposes the eight `testapi` modules used by the `testapi-dyn-load` protocol. Keep all internal modules in ordinary typechecking and emission and retain the package `equiv` checks in scripts that run `kio test`. Check the marker, shared loader, runner call, root manifest and exact bridge with `repo-lint/dyn-load-host-surface`. | [Host check](../../ci/src/checks/repo/dynamic.rs), [shared packages](../../test-data/meta/poc.tsv), [runner protocols](../../ci/infra/kio-test-runner-rs/src/shared/protocol.rs) and [measurement record](../../evidence/ci-performance.md#exact-public-bridge-scope-for-scripted-dynamic-load-hosts) |
| Native test-runner compiler observer | `KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER` supplies one opaque executable outside every actual Rust, Go, Java, Haskell, and Swift runner compile. The shared constructor builds the complete observer / optional Rust cache-wrapper / compiler argv before admission. It is independent of artifact-cache mode and absent from artifact identity; identity probes, runtime launches, warm hits, and same-key waiters stay outside it. The sccache adapter peels only an exact configured observer layer before readiness classification, while the scheduler remains tool-agnostic | `ci/infra/kio-test-runner-rs/src/shared/compiler_observer.rs`, native runner/cache adapters, `ci/infra/kio-test-runner-rs/src/shared/sccache.rs`, `ci/src/exec.rs`; parser/argv, per-route construction, miss/hit, readiness, lease, and crash guards are swept by `audit-compiler-performance` § 7 |
| Persistent corpus-tool Cargo targets | Both test frontends share `kio-rs/target/kio-corpus-tools/compilers/`. Cargo validates freshness. Keep the Cargo lease through the private copy. Disabling scheduling selects an invocation-private target. | `ci/src/checks/hygiene/tools.rs`, `ci/tests/checks/hygiene.rs` and [build measurements](../../evidence/ci-performance.md#persistent-corpus-tool-cargo-targets) |
| CI compiler snapshots and hygiene test profiles | The shared corpus-tool helper builds `kio-lang` and `blake3` at dev opt-level 2 for the shared compiler build on both admission routes. The all-features `kio-rs` hygiene test uses the ordinary test profile or optimizes only `kio-lang` according to the [memory policy](../../ci/README.md#scheduling-history). All retain debug assertions and overflow checks. The test runner crate separately optimizes `blake3` for [toolchain fingerprints](../../evidence/ci-performance.md#runner-cache-fingerprints) and `rquickjs-sys` for interpreter stack use. The ordinary `kio-rs` profiles are unchanged. Persistent targets amortize preparation, while initial and source-edit rebuild costs remain part of measured comparisons | `ci/src/checks/hygiene/tools.rs`, `ci/src/checks/hygiene/compiler.rs`, `ci/tests/checks/hygiene.rs`; exact-key/route and hygiene-argv firing, ordinary-tool/test controls and measured cost/win evidence for [snapshots](../../evidence/ci-performance.md#package-only-optimization-of-ci-compiler-snapshots) and [hygiene](../../evidence/ci-performance.md#package-only-optimization-of-ci-hygiene-tests) |
| Golden Kio′ roundtrip multi-target batching | Build the direct and Prime targets together for an expected success. On failure, retry the direct target to distinguish an inapplicable target from a combined-build regression. A successful direct build makes the combined failure fatal. Compare the direct and recompiled outputs byte for byte. | `ci/src/checks/roundtrip.rs`, `ci/tests/checks.rs` |

## No `allow(dead_code)` in hand-written code

Hand-written Rust under `kio-rs/` and `test-data/` must not carry `#![allow(dead_code)]` or `#[allow(dead_code)]`. The attribute suppresses a signal that AGENTS.md § Universal rules — No partial implementations commits to listening to: unused code is scaffolding for work that hasn't landed.

The `kio-rs` library crate root sets the Rust `dead_code` lint to `forbid`, so a
local allowance cannot override this rule anywhere in the compiler modules.
The two thin binary crate roots set the same forbid outside `cfg(test)`: Rust's
synthetic binary test harness injects its own `allow(dead_code)` for the unused
`main`, and those entry points contain no test-only hand-written code. The
repository-wide rule still governs hand-written fixture code outside that
crate. When the compiler flags a symbol as dead, the resolution is one of:

- **Delete the symbol** — the comment claiming "future use" is not a substitute for an actual user. Forward-compat hooks land when the user lands, not before.
- **`#[cfg(test)]`-gate it** — when the symbol is genuinely used only by `#[cfg(test)]` code paths.
- **`#[cfg(feature = "…")]`-gate it** — when a cargo feature genuinely splits which call sites compile.

The single carve-out is `allow(dead_code)` that the Rust backend stamps into *emitted* package code (in `kio-rs/src/backends/rust/emit.rs` and `kio-rs/src/backends/rust/runtime.rs`). An emitted package may not exercise every helper its runtime provides, so the emitted-side allow is load-bearing. These occur as string literals or `push_str` arguments, not as attributes on hand-written items; the distinction is mechanical.

[`audit-partial-implementations`](../skills/audit-partial-implementations/SKILL.md) sweeps for violations.
