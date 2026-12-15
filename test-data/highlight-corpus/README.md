# Highlight corpus

Hand-written fixtures exercising the canonical token-kind vocabulary
(defined by `TokenKind` in `kio-rs/src/tokens.rs`). Each
fixture is run through `kio debug tokens` and the resulting
JSON is locked in `expected.tokens.json`.

The CI gate, `kio-ci test run highlight-agreement`, checks the
stored bytes and passes the same compiler output to the editor comparisons.
Use `kio-ci test snapshots highlight-tokens <filter>` for a focused snapshot diff.
Add `-u` to refresh the matching snapshots after an intentional output
change. Omit the filter to select every fixture.

## Fixture layout

```text
NN_<topic>/
  source.kio              # the input
  expected.tokens.json    # the locked `kio debug tokens source.kio` output
```

`source.kio` may be any byte sequence that lexes successfully —
fixtures are not required to typecheck or to parse against the full
grammar; token classification uses recoverable source structure and lexical scope.

## Coverage

The fixtures sweep every kind in the canonical vocabulary, with at
least one fixture per kind:

- `01_minimal` — single ident, smoke check
- `02_keywords` — keyword-shaped words in isolation remain ordinary identifiers,
  including `if`, `else`, `match`, and `do`
- `03_macro_calls` — tagged algebraic, spine and dispatch macro imports,
  blockless calls, an arbitrary renamed macro, and ordinary local shadowing
  beside a user-defined `!` operator
- `macro_ufcs_receiver_scope` — macro callees beside grouped and tuple UFCS
  receivers in both directions, with ordinary parameter shadows
- `04_operators_and_brackets` — reserved (`builtin`) ops vs. user ops,
  brackets vs. separators. This deliberately invalid token stream compares
  lexical kinds and spans across tokenizers, without equating recovered entity roles.
- `05_literals` — strings, ints, floats, bools
- `06_comments` — adjacent documentation comments between a file-start line
  comment and ordinary code, plus trailing and standalone line comments
- `18_type_refs` — generic aliases, nominal payload and member declarations,
  applied type references, and function parameter and result types
- `19_module_keyword_path` — ordinary names and contextual keywords in the
  same module path, separated by slashes
- `28_label_value_labels` — compact nominal declarations, member calls and
  imported row-macro calls retain their syntax roles
- `29_file_variants` — signature changelog, dependency declaration, and
  dependency lock file syntax; package files are covered by the package
  keyword and module smoke fixtures
- `30_import_label_item` — a comment/newline-bearing nominal import selector,
  singleton blocks and contextual `import(...)` retain their syntax roles
- `27_import_operator_grammar` — full fixed and variadic selected grammars
  retain their tags, slots, separators and delimiters
- `32_callable_declaration_targets` — fixed, variadic and macro
  callable targets retain ordinary function and type-member roles across trivia
- `33_contextual_variadic` — `variadic` and mode-shaped ordinary names
  stay identifiers outside actual declarations, including calls and comments
- `34_incomplete_variadic_recovery`, `37_incomplete_operator_recovery`
  and `38_incomplete_import_recovery` — incomplete declaration/import heads
  stay neutral and do not capture the following identifier or function
- `39_variadic_modes_and_imports` — all four primary modes, finalizers,
  complete same-line and multiline heads, and contextual callable names
- `31_contextual_pure_calls` — the function-only `pure` modifier remains a
  contextual identifier in unqualified and qualified call position
- `35_qualified_import_same_leaf_alias` — a qualified import alias that repeats
  the provider path's final segment classifies both path and alias occurrences
  as module names, while the intervening contextual `as` is a declaration
  keyword
- `36_contextual_keyword_roles` — multiline import `as` remains a declaration
  keyword while same-spelled aliases, binders, and references retain their roles
- `07_placeholders_and_slots` — `_` / `__` / `___` slot tokens, `#` /
  `#1` / `#42` placeholders, and `.#` / `.$$$$` placeholder-lambda
  intros
- `08_module_smoke` — a tiny end-to-end module mixing several kinds
- `47_call_stages` — singleton type supply in calls, literals, aliases and
  higher-kinded types; successive value packets, UFCS boundaries, variadic
  frames and multiple macro block prefixes
- `48_call_stage_recovery` — malformed comma/empty/type brackets and an excluded
  typed block-call prefix beside a following ordinary declaration. Native roles
  stay snapshot-pinned; cross-tokenizer checks conserve lexical kinds and spans
  through the malformed region, then require exact following-declaration roles.
  Its completed module/import prefix is also checked independently.

When the canonical vocabulary grows, add a fixture exercising the new
kind here in the same change.

## Relationship to `test-data/goldens/`

This corpus is independent of `test-data/goldens/`. Goldens drive the
end-to-end compile pipeline (parse → typecheck → build → run); this
corpus checks source token roles independently of typechecking and execution.
