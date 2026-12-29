# Kio canonical style

This document specifies the canonical style produced by `kio fmt`. Kio's formatting is **opinionated and non-configurable**: there is one canonical style, and `kio fmt` produces it. Re-formatting already-canonical source is a no-op.

The reference implementation is the `kio` binary. Alternative implementations are expected to produce byte-identical output for the same input. Where this document under-specifies a detail (the long tail of trivia placement, numeric-literal canonicalization, string-literal escapes), `kio`'s output is normative and the golden corpus pins it.

## Determinism

Any conformant implementation produces **byte-identical output** for any input, across machines, OS versions, and locales. Hazards an implementation must guard against:

- HashMap or other unordered iteration in any layout decision.
- Locale-sensitive string comparison or sorting.
- Filesystem walk order in directory-mode `kio fmt` runs.

A divergence between two conformant implementations on the same input is a spec violation in one of them.

## Indent and blank lines

- **Indent.** Two spaces. No tabs anywhere.
- **Top-level item separation.** Exactly one blank line between top-level items in a module or package file. No blank line before the first or after the last.
- **`import` blocks.** See [§ `import` block ordering](#import-block-ordering) below — separated by exactly one blank line.

## Block bodies (`{ … }`)

Executable braced blocks use a **width-driven** layout: named and anonymous function bodies and every macro trailing block follow the same rule. A block stays inline only when its flat body contains no other executable braced block, the complete flat layout fits in the 100-column budget, and no comment or unconditional break prevents flattening. Other braced lists do not count as executable blocks:

```kio
fn id[A](x: A) -> A { x }
```

When the block breaks, the opener `{` stays on the head's line, the body sits at +2 indent on its own line(s), and the closer `}` returns to the surrounding column. Nested constructs then choose their own layouts at their new output columns. Sibling blocks may remain compact together:

```kio
fn choose() {
  if (ready) { run() } else { wait() };
}
```

**Block macro calls.** Formatting preserves the written prefix groups and blocks; it does not rewrite their projection into a direct call. An ordered trailing-block chain chooses one outer arm layout. It is compact only when the complete chain fits, every arm is eligible for compact layout, and no comment or unconditional break prevents flattening. Otherwise every arm expands, including empty arms and otherwise-short arms. Expressions inside the arms make independent layout decisions. The rule applies structurally to every macro head and continuation label, without consulting declarations or exposure kinds. Thus a short `do (bind) { run() }` is compact; an enclosing executable block expands around it. Empty blocks are compact `{}` or expanded braces on separate lines.

```kio
if (ready) {
  do (bind) { run() };
} else {
  wait();
}
```

**Final labelled-block elision.** When the final labelled block contains exactly one complete unspliced block macro call and its parent is not reverse-spliced, its wrapper braces are omitted if doing so preserves all comments. This is structural, not a special rule for the names `if` or `else`:

```kio
if (a) { x } else if (b) { y } else { z }
```

The nested call owns all following labelled blocks and shares the enclosing chain's arm-layout decision. A non-final outer block keeps its braces, as does a block containing several expressions, a local binding, a non-block-call expression, or wrapper-attached comments. For example, the braces in `outer (x) { a() } fallback { inner (y) { b() } } cleanup { c() }` remain necessary: `cleanup` belongs to `outer`.

A spliced child retains its label braces:
`outer (a) { A } label { inner (b) { B }.<r }`. Grouping a spliced child does
not make it eligible for elision. A reverse-spliced parent also retains its
own final-label braces, even when the child is unspliced:
`outer (a) { A } label { inner (b) { B } }.<r`. The same applies to `.<<` and
grouping around the parent. These braces are required input syntax, not just
a formatter preference. Direct and forward-spliced chains still elide eligible
braces; a deeper ordinary chain inside an explicit outer block may also elide.

**Block prefixes.** Every nonempty written prefix uses ordinary argument-list
parentheses: `if (condition) { … }`, `outer (convert(value)) { … }`, and
`form (a, b) { … }`. One product uses `form ((a, b)) { … }`. Direct
`form () { … }` supplies one unit value; `form { … }` has no prefix values.
The formatter retains the prefix-list parentheses for every expression shape,
including names, literals and operators. Nested block calls stay inside that
list, as in `outer (inner (value) { child }) { body }`. Comments within the
prefix list remain attached to their arguments and delimiters. A call with
trailing blocks has a space before its first written prefix group, even when
the whole call fits on one line. Later groups choose their own spacing, as in
`identity (accept)() { () }`. A block without a prefix follows its head
after one space, as in `scope { run() }`.

Comments between a closing brace and a continuation label stay at that block boundary. They do not change which call owns the label. Parsing and formatting require no macro-provider lookup.

## Spacing

- `x: A` — one space after `:` in type annotations.
- `let .(x: A) = e;` — typed locals use an explicit parenthesized rich pattern; the annotation uses the same spacing.
- `let .x. = e;` and `let .x. <- e;` — numbered bindings retain adjacent dots and stem, with one space after `let` and around the connective. Formatting preserves the family form even when it has one slot.
- `A & B`, `A | B` — single spaces around binary type operators.
- `A -> B` — single spaces around `->`.
- `,` separators in single-line lists — `(a, b, c)`, never `(a,b,c)` or `(a , b , c)`.

Trailing whitespace at end of line is dropped.

**Unit results on named declarations.** The formatter omits a direct `-> .`
result annotation on an ordinary `fn`, `host fn`, or body-less signature-file
export `fn`, unless the annotation carries comments. This preserves the
declaration's Unit default. Named type aliases, function-valued results such
as `-> A -> .`, function types, and anonymous-function annotations retain
their written result types.

## Declaration modifiers

When an ordinary module-body `fn` carries both `pub` and `pure`, `kio fmt` emits `pub pure` in that order, regardless of the source order. No other declaration admits `pure`. A scope restriction stays bound to `pub` with no inner spaces — `pub(a/b)` — and precedes `pure`: `kio fmt` emits `pub(a/b) pure fn f(...)`. Every singleton recursive modifier follows visibility: `pub rec type` and `pub rec(loop) fn`. A one-member braced `rec(loop)` function group formats to its singleton shorthand for private, scoped, and public members alike. A capability-free type group always keeps its bare `rec { ... }` braces; it contains at least two members and has no singleton shorthand or group-level visibility.

**Recursive type groups.** `rec {` ends the introducing line. Each complete alias or nominal `type` declaration starts on a new line at +2 indentation, preserving member order; the closing `}` returns to the group's column. Visibility and doc comments stay on the member. A member never repeats `rec` because the enclosing braces supply its scope.

## Comma-separated lists: A1 (width-driven, leading commas when broken)

Calls, value parameters, tuple expressions and variadic literals share the same **A1 layout**.

- **0–1 items.** Width alone does not break the list; comments and forced
  breaks inside an item still require the broken layout described below.
- **2+ items.** Single-line if the flat form fits within the **100-column line-length budget**; otherwise the **leading-comma multi-line** layout below.

The multi-line form puts a leading comma on every item, including the first:

```kio
fn merge_sorted_runs[A] (
  , left_run: List[A]
  , right_run: List[A]
  , compare_elements: A -> A -> Bool
  , size_limit: I32
  ) -> List[A] { left_run }
```

- The opener stays on the introducing line. A function or macro name takes a space before a broken argument group. The same rule applies after a named declaration head and between consecutive groups. A compact group stays attached, as in `send(order, address)` or `decode[Payment](payload)`. A macro with trailing blocks also spaces its first compact prefix group.
- Each comma starts two columns inside the introducing line's indentation. The space after it places the item's text two columns farther in. A nested group measures its indentation from that item's content column.
- The closing delimiter lines up with the commas. The next group, return annotation or block opener can continue on the closer's line.
- A lambda keeps its introducing dot against its first delimiter, including in broken parameter lists. The lambda body's closing brace returns to the lambda's own indentation.

```kio
prepare_confirmation_email (
  , customer_email_address
  , translate (
      , preferred_language
      , "Your receipt for order {order_number} is ready to download"
      , receipt_template_arguments
      )
  , receipt_attachment
  )
```

**Cascading on unconditional breaks.** A list whose flat form fits the budget but contains an unconditional break (a wide sub-expression that already broke, a captured comment that forces multi-line, etc.) breaks too — the trigger is "doesn't fit *or* contains a forced break." A flat list can only contain other already-flat docs.

A1 applies to every comma-separated list that remains comma-separated in canonical output:

- Signature value-parameter groups (`fn`, lambdas, `equiv`; `name: T` value params and product-destructuring patterns — `(a: A, b: B)` bare or `name: (a: A, b: B)` as-pattern — in one value group; see [`language.md` § Parameter patterns](language.md#parameter-patterns)).
- Product-valued expressions, including preassembled products of `match` clauses.
- Tuple literals (`(a, b, c)`).
- Call argument lists (`f(a, b, c)`).

Type and binder brackets are not comma lists. Each contains exactly one entry,
so multiple arguments or binders use adjacent singleton groups (`[A][B]`).
Comma-list and empty bracket forms are rejected, in both definitions and
applications, rather than split by formatting. This applies to callable
signatures, prefix-forall types, alias and nominal `type` heads,
type constructors, value instantiation and literal-carrier annotations. Function-type value groups are not comma lists; product domains use `&` (`(A & B) -> C`).

Existing nominal types use ordinary RHS references: `type Row = Existing & { Added: . };`. Formatting retains the written reference and its type arguments without introducing another declaration.

Inline `match` clauses are entries of a trailing product block, separated by semicolons: `match (v) { .() { 0 }; .[B](n: B) -> I32 { 1 } }`. The block uses the block-call layout above. A preassembled product of clauses, supplied as `match (v) { clauses }`, keeps the ordinary comma-list layout at the product's definition.

**Single-element lists do not break solely because of length.** Comments and
forced breaks still take precedence; otherwise an over-budget single item
stays on one line.

The trade-off this policy accepts is that adding or removing an item can reflow the surrounding list when its width crosses the 100-column threshold. The win is a uniform rule: short declarations stay short, and the only thing that changes when a list grows past the budget is its layout — not the form a reader has to recognize.

## Semicolon clause blocks

Compact braced sequences use one `;` between entries. In a nonempty
multiline braced sequence, the last entry also gets one `;`, before any
trailing comment. An empty block has no separator, even when its braces or
a comment occupy separate lines. Each nested block chooses its own layout.

The enclosing sequence supplies the separator for an entire entry. When an
entry ends in a block, place the separator after its closing brace and any
labelled continuations. A binding that already requires `;` keeps exactly
one. Leading separators and redundant runs have no place in canonical output.

```kio
equiv id_unit_eq {
  id_unit();
  ();
}
```

A final `;` preserves the value of a function body or a macro's trailing
block. In `fn choose()` above, the semicolon follows the complete `if` call.
At file level, a braced declaration ends at `}`. A declaration with a
required terminator still has it, including a type alias whose right-hand
side ends in braces, as in `type N = { X: . };`.

**Nominal declaration blocks.** The entries in `type { Name: Payload; Other: Payload }` use the same semicolon-clause layout. Their source order is preserved. An anonymous declaration ends at its outer `}`; a named RHS such as `type Pair = { First: .; Second: . };` keeps the alias terminator. Products, sums and parentheses on a named RHS preserve the written grouping and ordinary type meaning; formatting does not combine separate declarations into a named alias.

A written entry member body contains exactly `mk` and `get`, with independent visibility. Either role can appear first in source; canonical output puts `mk` before `get`, with comments attached to their roles. An omitted body remains omitted. Formatting an explicit singleton retains its written member body.

```kio
pub type { Celsius: . { mk; pub get } }
type Pair = { First: .; Second: . };
```

## Type-operator chains

`&` (product) and `|` (sum) chains in type position emit **without outer parentheses**:

```kio
type Pair[A][B] = A & B;
type Either[A][B] = A | B;
type Triple[A][B][C] = A & B & C;
```

Chains right-associate: `A & B & C` denotes `A & (B & C)`. Only **load-bearing** outer parens are written:

- **Mixing** different operators in one chain: `(A & B) | C` — without explicit parentheses, mixed `&`/`|` chains are rejected.
- **Function-type child of a chain**: `(A -> B) | C` — the parentheses delimit the function-valued chain item.
- **Generic child of a chain** — `A & ([X] X)` and `([X] X) | A` keep the binder and its body together.
- **Function-type parameter list**: `(A & B) -> C` — the outer parens belong to the arrow's parameter list, not to the chain. They're always written.
- **Function-type result**: `A -> (B & C)` and `A -> (B | C)` — a direct product or sum result is always parenthesized. A named function or lambda's own return annotation stays bare (`fn pair() -> A & B` or `.() -> A & B`); an arrow nested inside that annotation still groups its result (`fn factory() -> A -> (B & C)`).
- **Left-leaning same-op chain**: `(A & B) & C` keeps inner parens to preserve the AST shape (distinct from the right-leaning chain `A & B & C`).

Parenthesized unary function types parse, but they are not canonical output: `(A) -> B` emits as `A -> B`.

When a chain doesn't fit in the 100-column budget, the formatter emits the **leading-operator multi-line** layout — the A1 analogue of leading-comma for lists. Each item lives on its own line at +2 indent, prefixed with `&` (or `|`) followed by a space (including the first), and any natural terminator (`;`, `,`, `)`, `{`) lands on its own line at the same +2 indent:

```kio
type Event =
  | Click_event
  | Hover_event
  | Focus_event
  ;
```

Same width-driven trigger as the comma-separated lists: single-line if the flat form fits, multi-line otherwise. Kio and Kio' use the same chain layout and grouping rules: both parse `A & B & C` and `(A & (B & C))` to the same right-associated AST, and both retain the load-bearing parentheses listed above.

## User-operator chains

User-defined `op` applications use a width-driven, all-or-nothing semantic-segment layout. The flat form preserves the pattern's ordinary single-space spelling. When it does not fit in the 100-column budget, the first segment remains at the expression's anchor and every later segment starts on its own line at +2 indent. Segments follow the pattern's single-word boundaries: an adjacent non-spliced operand stays on the same segment, and a trailing word forms its own segment.

Identical-pattern children in recursive (`__`) and greedy (`___`) slots contribute their segments to the same layout decision. This covers right- and left-recursive binary operators, prefix and postfix operators, matched pairs, and higher-arity patterns without changing associativity. A different-pattern child is not flattened into the surrounding chain and retains any load-bearing parentheses.

```kio
let result =
  first_value
    :: second_value
    :: third_value
    :: final_value;
```

Variadic literals follow the same comma-list layout as tuples, retaining their
selected bare or marked square frame for every element count. Bare frames
use `[]` or `[a, b]`. Marked frames have a space inside each delimiter
(`[* a, b *]`), or one space between the delimiters when empty (`[* *]`).
Thus `[**]`, `[****]`, and `[*a, b*]` normalize to `[* *]`, `[** **]`, and
`[* a, b *]`, including in declarations and imports. Zero- and one-element literals
stay flat under the ordinary list rule. A longer literal stays flat when it
fits; otherwise OPEN ends the introducing line, every element's leading comma
and CLOSE are indented two spaces from the introducing line. Continuations
within an element align with its content after the comma. Leading, repeated
and trailing input commas collapse to this ordinary list layout.

Removing an edge comma must preserve the selected frame and element tree.
When necessary, the formatter inserts grouping: `[*,|x|,*]` becomes
`[* (| x |) *]`, and `[,|x|,]` becomes `[(| x |)]`. Existing grouping that
protects an element's symbolic edge remains. Signed numeric literals need no
grouping in spaced marked output, so `[* -1 *]` is canonical. Comment text
and ownership survive comma removal, midpoint separation, and regrouping;
a line comment retains its terminating newline.

```kio
let charges =
  [!
    , scheduled_shipping_surcharge
    , international_handling_charge
    , expedited_delivery_fee
    , customs_inspection_charge
    !];
```

## Call stages

Every type or binder bracket contains exactly one entry: `f[A](a)[B](b)`,
`Map[K][V]`, and `fn f[A][B]`. Empty brackets and comma-separated type or
binder lists are rejected before formatting; the formatter never splits an
admitted list into singleton groups. Each value group applies one Function
layer; formatting never moves values into another group or changes
`f(a,b)` into a call on a returned function. Normal comma-list layout applies
to value groups. Each attached type or binder group also chooses its spacing
independently. If it breaks, a space precedes `[` and `]` aligns with its
contents at +2. A wide sum or product places each leading `|` or `&` at that
same indent. Here the compact value group attaches directly to the closing bracket.

```kio
decode_event [
  | Payment_authorized
  | Payment_authorization_declined
  | Payment_authorization_expired
  | Payment_authorization_cancelled
  ](payload)
```

Literal and literal-alias carriers use the same singleton brackets, such as
`42[I32]` and `count[I32]`.

## UFCS chains

A right-leaning UFCS chain `receiver.>f(...).>>g(...).>h(...)` is the canonical surface form for chained projector / callable application. The layout is the value-position analogue of [§ Type-operator chains](#type-operator-chains) — width-driven, all-or-nothing, with the dot-splice operator (`.>` or `.>>`) leading each broken line.

- **Single-line** if the flat form fits in the 100-column budget.
- **Multi-line** otherwise: the innermost receiver lives on its own line; each `.> callee(args)` or `.>> callee(args)` starts its own line two spaces inside the receiver's indentation. The splice is followed by one space. A qualified name such as `mail.attach_receipt` stays together. All segments break together or none break — partial breaks are not produced.

```kio
let r = receiver.>f(x).>>g(y).>h(z);
```

```kio
let receipt =
  confirmed_customer_order
    .> attach_payment_confirmation(transaction_reference)
    .> apply_sales_tax(billing_address)
    .> prepare_receipt(display_currency);
```

**Wide args within a single segment** are independent: the per-segment argument list falls back to its own A1 leading-comma layout if it overflows the line, regardless of whether the surrounding chain broke.

```kio
let invoice =
  customer_order
    .> apply_discount(loyalty_discount)
    .> add_shipping_charge (
      , destination_postal_address
      , preferred_shipping_service
      , international_shipping_rate_schedule
      )
    .> total_in(billing_currency);
```

**Zero-arg segments** emit without parentheses in either layout — `r.>f` / `r.>>f` are the no-existing-arg spellings, and a broken chain writes `.> f` or `.>> f`.

Written empty UFCS tails are not formatter inputs: `r.>f()`, `r.>>f()`, `f().<r`, and `f().<<r` are parse errors. To pass Unit in addition to the receiver, write it explicitly as `(())`; the formatter preserves that nonempty list.

An ordinary call of a UFCS result keeps its grouping: `(vault.>Vault.open)()`, `(vault.>Vault.open)(())`, and `(vault.>Vault.open)(value)` call the recovered value. Their parentheses distinguish the outer call from arguments belonging to the splice.

**Left-call splices** preserve their spelling. With no existing arguments, `f.<x` and `f.<<x` emit without an empty `()`; with existing arguments, `f(a).<x` and `f(a).<<x` keep the call on the left. If the inserted right-hand value is compound enough that dropping grouping would change the parse, `kio fmt` emits parentheses, for example `f.<(x.>g)`.

**Macro-form preservation.** Blockless source-to-target macros can use a
prefix form such as `iso(r)[T]` or a receiver form such as `(r.>iso)[T]`.
The returned type stage stays after the source value stage; formatter output
never moves it onto the callee before receiver insertion. `kio fmt` preserves
prefix versus splice spelling and authored type-group boundaries. Omitted
targets remain omitted, as in `iso(r)` or `r.>iso`.

Block calls preserve their direct or spliced spelling in all four directions,
using the block-prefix and arm-layout rules above. A reverse splice stays
after the complete labelled-block chain: `f (a) { B } label { C }.<r`.
The formatter does not move it into the prefix or after only an earlier block.
An omitted prefix list remains omitted; a spliced additional Unit stays
explicit as `(())`, not the rejected empty list. Tight receiver grouping and
the braces protecting a spliced final-label child remain load-bearing.

**User-defined macro declarations.** A macro item writes the declared call type after a colon and the implementation in a body `impl` field:

```kio
pub macro checked : [Source] Source -> [Target] Target { impl checked_impl }
pub macro identity : [Source] Source -> [Target] Target { impl identity_impl }
pub macro matching : [Source] Source -> [Target] Target { impl(fills) matching_impl }
```

The call type is rendered by the ordinary type printer. Mixed value/type-binder function types keep the ordinary prefix-binder function-type spelling (`A -> [B] B -> A`); there is no separate macro-signature syntax.

Declaration entries use semicolon separators. Canonical order is `captures`, then every `block` descriptor in its original relative order, then `impl`. The descriptor spells `block product`, `block thunk`, or `block sequence`, followed by its label when present. Other declaration entries may move around the descriptors in source, but the descriptors' relative order defines the call's block order and is never sorted.

The fills marker is rendered as `impl(fills)` followed by exactly one space and
the implementation's lexical value path. Ordinary mode renders `impl` followed
by exactly one space and the same path shape. Dot-separated segments have no
surrounding spaces; slash-qualified paths and non-path expressions are not
declaration syntax.

Redundant grouping around named references in `impl`, variadic fold and
`finalize` fields, captures, recursive capabilities and UFCS callees
is omitted. Omitted finalizers stay omitted, while written `finalize ()` stays explicit;
comments within the removed grouping remain attached to the containing
declaration or expression. Thus `impl (fills)` formats as `impl fills`, while
`impl(fills) (helper)` formats as `impl(fills) helper`.

**Native binding ownership.** A macro named `let` uses the same required
prefix-list parentheses as every macro: `let (value) { body }`. Native
`let` bindings and `recur` calls retain their structural grammar. Import
aliases and transparent grouping do not change that ownership.

**Recursive-call annotations.** Recursive calls use `recur`; recursive declarations retain `rec`. Annotations use the order `poly`, `cont`, `escape`, with any implied annotation omitted. Since `escape` entails `cont`, `recur(escape, cont, poly) f(x)` emits as `recur(poly, escape) f(x)`; `recur(cont, poly) f(x)` emits as `recur(poly, cont) f(x)`.

## `op` patterns

An `op` declaration binds a fixed operator pattern to a function; `op_macro`
binds it to a macro (see [`language.md`](language.md#operators)). The pattern
and compact body fit on one line:

```kio
op _ + _ { impl add }
op _ + __ { impl add }
op _ ? _ : __ { impl if_then_else }
op _ <| ___ |> { impl index }
op_macro _ && .__ { impl and }
```

Layout rules:

- **One space between pattern units.** Each placeholder slot (`_`, `__`, `___`) and its neighboring whole symbol word are separated by exactly one space. A delay marker stays attached to its slot: `._`, `.__`, `.___`. `_+_` is rewritten to `_ + _`, and `_<|___|>` to `_ <| ___ |>`. A fused word such as `&&++` stays intact. Adjacent words, dots within words, brackets, and slot-containing pattern groups are rejected by the grammar.
- **Compact body spacing.** `op _ + _ { impl add }` is the canonical form; `op _+_{impl add;};` is rewritten to it.
- **Width and comments.** Width alone keeps the operator pattern and its implementation on one line. A comment inside the declaration body forces a multiline block, with `;` after the implementation. The top-level declaration ends at its closing brace.

Top-level item spacing (one blank line between items per [§ Indent and blank lines](#indent-and-blank-lines)) applies to `op` like every other top-level item.

**Operator import selections** retain the complete tagged grammar. Fixed
selections retain `op` or `op_macro` and render every slot kind, delay marker and whole word,
with the same spacing and necessary quotation as the declaration:
`import syntax {op _ + __; op _ <| ___ |>}`. A variadic selection renders
`op_var` and its canonical frame, bare `[]` or a spaced marked pair:
`import syntax {op_var [* *]}`. Formatting never shortens
these selections to a dispatch key or reads a provider to recover grammar.

## Variadic operator declarations

A `op_var` declaration uses one space after its keyword, bare `[]` or a
spaced marked pair such as `[* *]`. Its compact body stays on one line,
like a fixed operator declaration. The primary clause always comes first; it
renders one of `foldl`, `foldr`, `foldl1`, or `foldr1`, followed by the step
path and then the base/seed path. A written `finalize` clause follows it,
including an explicit `finalize ()`.
Dotted path segments have no surrounding spaces.

```kio
op_var [* *] { foldr cons empty }
op_var [] { foldl append empty; finalize () }
op_var [! !] { foldr1 cons singleton }
op_var [% %] { foldl1 append_entry seed_entry; finalize finish }
```

## Import block ordering

A module's imports are grouped into two blocks, in fixed order, separated by
exactly one blank line:

1. `import __intrinsics__;`
2. Every other import: `import __comptime__;`, selective
   `import module/path {fn items}`, and qualified `import module/path as alias;`.

Within each block, statements sort lexicographically by ASCII codepoint on
their full rendered string. Separate clauses remain separate. Within a selective
list, ordinary names, macros, fixed operators, and variadic operators form groups
in that order; each group retains stable name or pattern ordering. Ordinary
functions, types, and literal aliases share the ordinary-name group, and fixed
function and macro operators share the fixed-operator group.

Selective imports use braces and semicolon separators, including for one item.
When the flat form fits within the 100-column budget, it stays on one line,
for example `import module/path { type First; fn second }`. Otherwise the
opening brace stays on the introducing line and each item occupies its own
indented line and ends in `;`, including the final item. The top-level import
ends at its closing brace. An operator tag and complete grammar stay together.
An alias retains its explicit `as` and, for an operator, omits a repeated tag.

```kio
import module/path {
  type First;
  fn second;
  op _ ? _ : ___;
  op_var [% %];
}
```

Comments remain attached to their statement or selected item when sorting.
Inter-token comments follow the general conservation and relocation rules in
[Comments](#comments); none is discarded by import canonicalization.

## Named-field blocks (`build`, `source`, `resolved`)

The package-file `build { … }`, dependency `source { … }`, and dependency-lock `resolved { … }` blocks are named-field blocks. `kio fmt` renders each named field with exactly one space between the key and its value; values are not column-aligned.

The package-file `build { … }` block is canonicalized as follows (see [`grammar.md` § Package files](grammar.md#package-files) for the field set):

- **Canonical key order.** Fields emit in a fixed order regardless of the order the author wrote them, so a reordering produces no diff: `cache` first, then the optional `docs { … };` block, then the `target` blocks in source order. Inside `docs`: `md_src`, then any `support` entries in source order, then `md_out`, then `html_out`. Inside each `target`, the universally meaningful `out` key emits first, then other entries emit in ASCII order by key, including the `naming { … }` block. Inside `naming`, keys emit in ASCII order.
- **Target headers.** Bare headers print as `target js { … }`; paired headers print as `target (js, "web") { … }`, with the backend first and a space after the comma. An explicitly paired header remains paired even when its name equals its backend spelling. String escaping and chunking follow the ordinary literal rules.
- **Preserve optional settings.** Except for host-target `baseline`, omitted optional fields stay omitted. Explicitly written fields stay explicit, including `key ()` and concrete values equal to the current default. A field that accepts `()` gives it a specific meaning. Preserve it even when omission would behave differently. The formatter neither inserts nor removes these ordinary settings, and does not synthesize absent blocks or repeatable entries. Required fields still require their documented values. The `kio-prime` target has neither a `naming` block nor a `baseline` field, and a local dependency requires a string `path`. Formatting never fetches a dependency or selects a discovered manifest.
- **Materialize generation baselines.** Inside every known host target, an omitted `baseline` prints as the concrete newest baseline in this Kio build's fixed table, preserving comments on the field and its grouped value. An explicit `baseline latest` remains floating; an explicit concrete baseline remains unchanged. This rule also applies to manifests written before the field existed. It does not add a target or a build block. `fmt --check` compares against this same canonical output.
- **Field-value canonicalization.** A field value is `()`, a string literal, a number, a boolean, or a bare word (the `BlockFieldValue` grammar), subject to the field's value-kind restrictions. Redundant grouping parentheses are removed, including around a paired target's string name; comments remain attached to the owning field or target. String, number, and boolean literals canonicalize the same way they do in expression position (see [§ Numeric and string literal canonicalization](#numeric-and-string-literal-canonicalization)); `()` and bare words emit verbatim.

## Package `bridge` blocks

A package file's `bridge { … }` block lists the module-path globs that select the package's host boundary (see [`grammar.md` § Package files](grammar.md#package-files)). `kio fmt` renders it as:

- **One glob per line**, each at **2-space indent**, with `;` after every glob; the opening `bridge {` ends its line and the closing `}` returns to column 0.
- **Source order preserved — not sorted.** Unlike `import` blocks and dependency `rehost` / `retype` statements, which `kio fmt` sorts, bridge globs emit in the order the author wrote them; the formatter never reorders them.

```kio
bridge {
  app;
  app/**;
}
```

## Dependency files (`*.dep.kio`)

A `<local>.dep.kio` dependency declaration (see [`grammar.md` § Dependency file](grammar.md#dependency-file-depkio)) is user-authored and `kio fmt` canonicalizes it. The whole file is fixed: the `dep <local>;` header, exactly one blank line, then the `source { … }` block with its origin lines at +2 indent, and a trailing newline. A local `path` source emits one `path "<rel>"` line:

```
dep <local>;

source {
  path "<rel>/<name>.pkg.kio";
}
```

A `git` source emits `git`, `ref`, then `path`, in that fixed order:

```
dep <local>;

source {
  git "<url>";
  ref "<rev>";
  path "<repository-relative>/<name>.pkg.kio";
}
```

Without a selector, an omitted `path` stays omitted and a written `path ()` stays explicit. Comments preceding fields stay attached to their fields when reordered. String values canonicalize the same way string literals do in expression position (see [§ Numeric and string literal canonicalization](#numeric-and-string-literal-canonicalization)).

After the `source` block, any `rehost <from> to <to>;` statements emit — each on its own line, separated from `source` by exactly one blank line — in canonical order: sorted **lexicographically by ASCII codepoint** on the rendered `from` path, then on `to`, the same ordering rule applied to `import` imports above. Source order is not significant; `kio fmt` reorders out-of-order statements rather than erroring. Both paths render as `/`-separated module paths with no trailing item:

```
dep <local>;

source {
  path "<rel>/<name>.pkg.kio";
}

rehost <local>/<mod> to <consumer>/<mod>;
```

`retype` statements follow `rehost` statements. Sort them by source module,
then destination module, then type name, using the rendered paths. A whole
module precedes a named type with the same paths. Leading comments travel
with the statement.

## Dependency lock files (`*.lock.kio`)

A `<local>.lock.kio` lock file (see [`grammar.md` § Dependency lock file](grammar.md#dependency-lock-file-lockkio)) pins a remote `git` dependency's resolved commit and its contract-surface digest. It is **written by `kio dep fetch` / `kio dep update`** and committed to version control, and `kio fmt` canonicalizes it like a `.dep.kio`: the `lock <local>;` header, one blank line, then the `resolved { … }` block with its `git` / `ref` / `path` / `commit` / `sig` lines at +2 indent in that order, and a trailing newline:

```
lock <local>;

resolved {
  git "<url>";
  ref "<rev>";
  path "<repository-relative>/<name>.pkg.kio";
  commit "<sha>";
  sig "<digest>";
}
```

For a pathless Git source, an omitted `path` stays omitted and a written `path ()` stays explicit. Field comments move with their fields, as in dependency declarations.

## Signature files (`*.sig.kio`)

A `<pkg>.sig.kio` signature changelog (see [`versioning.md` § The `kio sig` command](versioning.md#the-kio-sig-command)) is generated by `kio sig` and canonicalized by `kio fmt` through the same signature emitter. The file begins with `sig <pkg> v(<N>);`, followed by one blank line before each version block. Version blocks emit oldest-first by version number.

Within each `v(<N>) { … }` block, the optional version doc-comment emits immediately above the `v` line as normalized `///` lines. A nonempty version-leading `with` block emits first; its module sections sort by module path, their `import` clauses use canonical import order, and declarations sort by name. Change partitions then emit in fixed order: `breaking`, then `nonbreaking`. Inside each partition, change blocks emit in fixed order: `add`, then `modify`, then `remove`, omitting empty blocks. Exact operation references sort lexicographically by their full `module/path.Item` spelling and emit before inline module sections; `remove` uses those exact references. Module sections inside inline `add` / `modify` emit sorted by module path; `import` clauses inside a section emit in canonical import order; recorded items emit sorted by their declared contract name. All signature-file nesting uses +2 indentation. Every entry of a multiline version, partition, operation or module block ends in `;`, including the last entry before any trailing comment. The file-level `v(N)` block ends at its closing brace. The file ends with a newline.

## Comments

Comment bodies are preserved byte-for-byte except for horizontal whitespace
and trailing-whitespace normalization. The 100-column line-length budget does
**not** apply to comments — long comments stay long. The attachment and
relocation rules below determine their output positions.

**Top-level item comments.** Line comments immediately preceding a top-level `import` or item (`fn`, `type`, `lit`, either `rec` group, `macro`, `op`, `equiv`, `bridge`) survive a `kio fmt` round-trip. They emit on their own lines at column 0, immediately above the item, in source order. The trivia stays attached to the item it preceded; for `import` statements that the formatter sorts into the canonical block layout, the comments ride with each `import` to its sorted position.

**File-header comments.** Line comments at the very top of a file, immediately preceding the file header — a `mod …;` (regular or root module), a `pkg …;`, or a `dep …;` — survive a `kio fmt` round-trip. They emit on their own lines at column 0, above the header, in source order, ahead of any `///` module doc-comment. (A `///` run directly above a module header is the module's doc-comment and rides the `///` rule below; the plain `//` header is what this clause preserves.)

**Doc-comments (`///`).** Doc-comments are emitted before the definition they document, at column 0, one `/// …` line per source line. The formatter normalizes each line's prefix to exactly `///` for a blank doc line (no content after the slashes) or `///` followed by a space and the line's content. The content itself is not reflowed — Kiodoc directives and Markdown indentation are preserved verbatim.

**Empty-comment-line collapse.** A run of two or more empty `//` lines (each one consisting of `//` after trailing-whitespace stripping, with no body) collapses to a single empty `//` line on emit. This composes with the blank-line policy: blank lines between items remain bounded by the surrounding item-separation rule (exactly one blank line). Doc-comment blank lines (`///` with no content) are not subject to this collapse — they are preserved verbatim.

**Comments are legal anywhere and are never dropped.** A `//` line comment may appear at any position the lexer accepts one; `kio fmt` preserves every comment across a round-trip, subject to the empty-comment-line normalization above. Comments attached to reordered imports or fields move with their owners; within each attached block, source order is preserved. Two placement disciplines apply:

- **Faithful at boundaries.** A comment at a node, container, or element boundary — above an item, above a `let` / statement / `match` clause / list element, trailing the last token before a closing delimiter (`}` / `)`) or end of file, dangling at the end of a block — is preserved *in place*.
- **Hoisted otherwise.** A genuinely interstitial comment — wedged on a token that does not start an AST node (a `:`, `->`, `,`, or mid-expression position) — is hoisted to the nearest canonical line above the enclosing construct. It is relocated, never dropped, and source order is preserved across the relocation.

**Idempotence holds after the first pass.** Because an interstitial comment may be relocated on the first format, `kio fmt` is not guaranteed to be a strict no-op on every conceivable input; but the relocation reaches a fixpoint immediately, so `fmt(fmt(s)) == fmt(s)` for every `s`.

The precise indentation and line placement of a relocated comment is part of the canonical style's long tail; `kio`'s implementation is normative for the placement choices the spec under-specifies.

When relocation brings ordinary comments from distinct token gaps together,
one blank line separates their blocks. Lines already in one comment block
stay together, including empty `//` lines separating its paragraphs; existing
physical blank lines remain block boundaries. A comment immediately above an
otherwise uncommented expression remains adjacent to that expression.
Documentation attachment is unchanged.

## Numeric and string literal canonicalization

The lexer accepts a generous input form for literals; the formatter normalizes that form to a single canonical shape on emit. The lexer already strips `_` digit separators in integer and float digit runs, so they don't survive into AST or output.

- **String `\uXXXX` escapes** — lowercase hex. The lexer accepts both `\u000B` and `\u000b` on input; the formatter emits `\u000b`. The named short escapes (`\n`, `\t`, `\r`, `\b`, `\f`, `\\`, `\"`) take precedence; only code points below 0x20 that don't have a named escape fall back to `\uXXXX`. A code point at or above 0x20 without a named escape emits as the raw character: `\u00FF`, `\u00ff`, and a raw `ÿ` on input all emit as `ÿ`.
- **Float exponents** — lowercase `e`, no leading `+`. `1.5E+10` and `1.5e10` both canonicalize to `1.5e10`; `1.5e-10` keeps the negative sign.
- **Point-free exponents** — are rejected input, including `42e0`, `42E+3`
  and `42e-0`. The formatter does not expand them to integer digits or insert
  the decimal point required for floating-point spelling.
- **Integer and float digits** — emitted as the lexer-stripped form (no separators). `1_000_000` parses to digits `"1000000"` and re-emits as `1000000`.
- **Literal annotations** — a compact `[Type]` annotation attaches directly to its literal, as in `42[I32]`. A broken annotation follows the [type-argument layout](#call-stages). An unannotated literal stays unannotated — the formatter never adds an annotation a literal didn't carry.

Formatting preserves integer versus float category. It does not insert a
decimal point because of a type annotation, expected type or visible role-bearing type.
Such a change is an explicit diagnostic repair, not canonicalization.

## String literal reflow

A string literal whose **value** (the unescaped logical content, as stored on the AST) exceeds 72 characters is emitted as a sequence of adjacent string literals, one per line, with continuation chunks lined up at the column of the first `"`.

```kio
let greeting =
  "the quick brown fox jumps over the lazy dog and then continues running "
  "back home in the late afternoon sunshine"
```

Rules:

- **Break only at whitespace word boundaries.** A "word" is a maximal run of non-whitespace; chunks form by greedy fit (as many words as fit in 72 chars of value). Whitespace at the split point belongs to the preceding chunk (trailing space).
- **Unbreakable strings overflow.** A value with no whitespace (e.g., a URL or a long identifier-like string) cannot be split — it emits as one chunk that may exceed 72 chars.
- **Continuation chunks align with the first chunk's opening quote.** Determined by the column where the first `"` lands in the surrounding context.
- **The 100-column code budget does not apply to chunked literals.** Each chunk targets 72 characters of *value*, not 72 characters of *line position* — moving the literal to a deeper indent doesn't shrink the chunks.
- **Adjacent string-literal concatenation is a parser-level fold.** Two or more string-literal tokens with only trivia between them collapse into a single AST literal whose value is the concatenation. The chunking present in source is informational; the formatter re-chunks deterministically at 72 chars on emit, so two source-level chunkings of the same logical value both round-trip to the same canonical output.

## Comments inside expression bodies

Within an expression body, comments preserve through a `kio fmt` round-trip at the following positions. In each case the comment(s) emit on their own line(s) above the relevant construct, follow the same paragraph-separator and empty-comment-collapse rules that apply to top-level item comments, and force the surrounding `{ body }` block into multi-line layout (per § Block bodies):

- **Above a `let` binding** — comments captured before the `let` keyword.
- **Between `=` and the value** — comments captured between `=` and the start of the bound expression. The value emits on its own line at +2 indent. The `;` trails the value's last token wherever it lands. This same layout also fires whenever the flat `let X = E;` form would not fit on one line — because it overflows the 100-column budget, or because the value itself forces a break (e.g., trivia captured inside a call's argument list, or any other unconditional multi-line layout). Width pressure, between-`=`-and-value trivia capture, and an already-broken value share one canonical broken shape; the let breaks at `=` first and the value renders inside its +2 nest with whatever further breaks it requires.
- **Between `;` and the next statement / final expression** — comments captured between the statement-terminating `;` and the next token. (When the next statement is another `let`, that `let`'s own "above the `let` keyword" capture handles it; the formatter does not double-emit.)
- **Above a `match` clause** — comments captured before the clause expression.
- **Inside a `match` clause body** — comments captured between the clause's `{` and the body expression.
- **Inside a call's argument list** — comments captured before each argument's first token (or before the leading `,` separator). Any comment forces the call into the multi-line A1 layout, with the comment on its own line above its argument's `, arg` line.
- **Inside a tuple literal** — same per-element capture as call arguments. Any comment forces the tuple into the multi-line A1 layout. Comment preservation applies to source formatting, not to comments inside surface forms eliminated from emitted Kio'.
- **Inside a type or binder bracket** — comments remain with its single entry.
  Multiple type arguments use separate brackets, never a leading-comma list.
  A comment that requires a line break breaks that bracket without moving the
  type across its application boundary.
- **Inside a `type { F: X; G: Y; }` block** — comments above any nominal entry and within its optional member body; the same surface-form comment lifetime applies.
- **Trailing the last element of a comma list, before the closing delimiter** — a comment after the final argument or tuple element emits on its own line below that element, inside the broken A1 layout, before the closer. The list breaks to multi-line because a comment can't sit inline before the closer.
- **Dangling at the end of a block, before `}`** — a comment after the body's last token emits on its own line at the body indent, before the closing `}`, forcing the block to multi-line layout.
- **Trailing the last item / at end of file** — a comment after the last top-level item, before end of file, emits at column 0 below the body, separated by one blank line like a top-level item.

```kio
fn f[A](v: A) {
  // above the let
  let x =
    // between = and value
    compute();
  // between `;` and the next statement / final expression
  match (v) {
    // above the clause
    .() {
      // inside the clause body
      x;
    };
    .[B](n: B) -> . {
      g (
        // before the first arg
        , n
        // before the second arg
        , x
        );
    };
  };
}
```

`kio fmt` reformats a chain of `let X = E;` statements as a single line if the chain fits within the 100-column budget (the surrounding block stays inline) and as a vertical stack if any element forces a break — either because the chain overflows or because a comment is captured at any of the trivia positions above. Mixing the two within one chain isn't supported: a chain either all fits flat or all breaks. The same principle applies to `e;` expression statements interleaved with `let` statements.

Same-line trailing comments — a `// comment` on the same line as a preceding
token — are preserved, but emit on the *next* line rather than trailing.
A trailing comment before a closing delimiter or end of file remains at the
corresponding boundary position listed above. Relocation may change the first
formatting result; formatting that result again is a no-op.
