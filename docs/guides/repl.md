# Trying ideas in the REPL

Run `kio repl` in any directory, even an empty one. You can define a function,
try it on sample inputs and change it without creating a file. In a project,
you can also use the modules under the current directory. You don't need a
package file.

## Start in scratch

The prompt starts in **scratch**, a module that belongs to this session.
Try entering these lines one at a time.

```kio-repl
kio> let sample = ();
kio> pure fn read() { sample }
kio> :normalize read()
()
kio> pure fn next() { () }
kio> pure fn read() { next() }
kio> :source read
pure fn read() { next() }
```

At the prompt, `let sample = ()` and `let sample = ();` both define
`sample` for the session. A `let` inside a block stays in that block.
You can also enter imports, types, functions and literal aliases using
the same syntax as a source file. For example, `lit fee = 3;` gives the
number a name. In a module with an integer type called `Num`, use
`:type fee[Num]` to check it at that type.

Try typing `read()` and pausing before you press Enter. The prompt can
show the type of an expression or point out a type error while you type.
You can keep editing without running the expression. Some mistakes are
clear even before you finish a call. In `total(item__count,`, for example,
the prompt can underline `item__count` because words inside a name need
a single underscore.

Press Enter to submit your input. To start another line without submitting,
press Ctrl+J or Shift+Enter. Some terminals send Shift+Enter as Enter.
Use Ctrl+J in those terminals.

To change a definition, enter it again. Here the second `read` uses a
helper defined later. Kio puts the declarations in dependency order and
checks their callers again. Try replacing `next` with a call to `read`.
Kio explains the cycle and keeps the working definitions.

Try `:undef next`. Kio tells you that `read` still uses it. You can
revise `read` first, or use `:undef -r next` to remove `next` and its
callers together. Either way, `sample` survives. No command edits your files.

You can name several parts of a value at once. For example,
`let .(left, right) = ((), ());` adds both names to scratch. They belong
to one declaration. If you enter `:undef left`, the REPL points out that
removing the declaration would also remove `right`. Use `:undef -r left`
to remove both names and any definitions that depend on them.

The REPL simplifies expressions as far as it can without executing host
code. For example, if a calculation needs a host function, you'll see the
call that remains. Use `:t` to see the type or `:pure` to check whether a
function or expression meets Kio's purity rules.

## Inspect a module

Suppose the package — call it `my_package` — has a module `my_package/examples`. Its body declares two documented placeholder functions (the snippet below is that module body):

<!--kio {harness=module placeholder="__INSERT_CODE_HERE__"}
bridge {
  kiodoc;
}

mod kiodoc;

__INSERT_CODE_HERE__
-->

```kio {@module}
host type Int role(i32);

host fn mul(p0: Int, p1: Int) -> Int;

/// An example function that multiplies its two arguments.
///
/// See [`example_fn2`] for a related example.
pub fn example_fn1(x: Int, y: Int) -> Int { mul(x, y) }

/// Another example function that multiplies its two arguments.
pub fn example_fn2(x: Int, y: Int) -> Int { mul(x, y) }
```

Enter the module and ask about `example_fn1`.

```text
kio> :enter my_package/examples
entered my_package/examples
kio> :t example_fn1
example_fn1 : (Int & Int) -> Int
kio> :signature example_fn1
pub fn example_fn1(x: Int, y: Int) -> Int
kio> :doc example_fn1
An example function that multiplies its two arguments.

See `example_fn2` for a related example.

pub fn example_fn1(x: Int, y: Int) -> Int
kio> :source example_fn1
/// An example function that multiplies its two arguments.
///
/// See [`example_fn2`] for a related example.
pub fn example_fn1(x: Int, y: Int) -> Int { mul(x, y) }
```

`:t` gives the type, `:signature` the declaration header, `:doc` renders the doc-comment followed by the signature, and `:source` prints the canonical declaration with its body and preceding comments.

## The meta-command set

A `<name>` argument is resolved through the **current scope**: the items the current module declares, the names it imports, and any module alias it sets. `:scope` enumerates exactly this set. A fully-qualified item path — `my_package/examples.example_fn1` (module `my_package/examples`, item `example_fn1`) — resolves directly, regardless of which module is current. A `<module-path>` argument is a loaded module's path.

| Command | What it does |
|---------|--------------|
| `:enter <module-path>` | Work in a module with its private names and operators in scope |
| `:signature <name>` | Print a name's declaration header |
| `:source <name>` | Print a name's canonical source (header and body) |
| `:view <name>` | Open the original source at the declaration in the terminal |
| `:t <name-or-expr>` | Print the synthesized type of a name or an expression |
| `:pure <name-or-expr>` | Report whether a function or expression satisfies the compiler's purity rule |
| `:normalize <expr>` | Show what the expression reduces to — the form the compiler uses when checking `equiv` proofs |
| `:doc <name>` | Render a name's doc-comment and signature |
| `:ls [-v] [<module-path>]` | Browse a module or alias without entering it. Use `-v` for full signatures |
| `:mods` | List loaded modules — `*` marks the current one |
| `:packages [<package>]` | List the `*.pkg.kio` packages, or view one's contract |
| `:scope [-v]` | List everything in the current scope (`-v` for full signatures) |
| `:leave` | Return to scratch |
| `:undef [-r] <name>` | Remove a definition entered at the prompt. Include its callers with `-r` |
| `:which <name>` | Which loaded module declares a name |
| `:refs <name>` | Every reference to a name across loaded modules |
| `:help` | List the commands |
| `:reset` | Clear all prompt definitions and imports and return to scratch |
| `:quit` | Leave the REPL (Ctrl-D also works) |

`:signature`, `:source`, and `:t` are the **named-item query trio** — three fixed views of one named item: its declaration header, its full source, and the type of the value it binds. Kiodoc spells the same three as the `@signature` / `@source` / `@type` directives. They share the rendering of a selected declaration; Kiodoc's [directive arguments](../../specs/kiodoc.md#code-embedding-directives) retain their own lookup syntax.

Use `:signature` or `:doc` to see whether a declaration is a function, macro,
host function or host type. A function's `pure` modifier appears with its
signature. The absence of `pure` does not mean every call has effects, and a
function-valued local's type alone does not establish a purity guarantee.

Use these commands to explore the current module.

- `:which example_fn1` gives the full name `my_package/examples.example_fn1`.
  This works for both private and public declarations.
- `:refs example_fn1` finds calls, uses in types and mentions in imports.
  Each result shows the location and enclosing item in the form
  `module-path:line:col  in <kind> <name>`.
- `:scope` groups names by where they came from. It lists local declarations,
  imports by source, operators, module aliases and the state of intrinsics.

For a wider view, use `:packages` (or `:pkgs`) to list the `*.pkg.kio` files
under the current directory. Pass the package name without the suffix to
see which modules its bridge selects. You can explore modules without a
package file. Looking up a package leaves the loaded modules unchanged.

### Synonyms

Most commands have a short and a long spelling. Both are first-class — use whichever reads better (and `:help` answers to `:?` as well as `:h`):

| Short | Long | Short | Long |
|-------|------|-------|------|
| `:sig` | `:signature` | `:src` | `:source` |
| `:q` | `:quit` | `:t` | `:type` |
| `:h` / `:?` | `:help` | `:norm` | `:normalize` |
| `:ls` | `:list` | `:mods` | `:modules` |
| `:refs` | `:references` | `:pkgs` | `:packages` |

## Ask about a saved file

When you know where a call is written, you can inspect it directly.
Suppose the name of a function starts at line 12, column 8 of `orders.kio`.
Run these commands from the project's root.

```sh
kio query hover orders.kio 12:8
kio query definition orders.kio 12:8
kio query references orders.kio 12:8
```

The first command shows the type at that call and any documentation on
the function. The second prints the declaration's location and source
line. The third lists uses of the same binding,
including calls through an alias.

For a list of names available at the cursor, use `completion`. To find out
which parameter an argument belongs to, use `signature-help` with a position
inside that argument. Line and column numbers start at 1.

To read the surrounding code, open the [viewer](../../specs/cli.md#kio-view).

```sh
kio view orders.kio 12:8
```

Move with the arrow keys. Press Tab to hide or show the type and
documentation, `]` to jump to the next diagnostic and `q` to quit.
The viewer follows saved changes, even when the change is in an imported
file. To print the file once with line numbers and error messages, use
`kio view -P orders.kio`.

At the terminal REPL, try `:view example_fn1` to see the declaration in
context. Like `:source`, it uses the version the prompt checked. It shows
the original spacing and surrounding lines, including your own input
for declarations entered at the prompt. If a save failed to check, you can still read
the previous version. Press `q` to return to the prompt.

Use [`--linger`](settings.md#keep-analysis-available-between-commands) to
reuse work from a recent check. Both `kio query` and `kio view` read saved files. An editor
running [`kio lsp`](../../specs/cli.md#kio-lsp) can also inspect unsaved
changes you have made in that editor.

## Selecting a declaration

`:signature` (`:sig`), `:source` (`:src`), `:view`, `:doc`, `:which`, and `:refs`
accept a declaration name or a complete operator selector. For an operator,
include the `op`, `op_macro`, or `op_var` keyword and every slot, including
any delay marker. A symbol such as `+` alone cannot identify the declaration.

```text
:sig add
:sig math/arith.add
:sig Name
:sig op _ + _
:sig math/arith.(op _ + _)
:sig control.(op_macro _ && .__)
:sig collections.(op_var [* *])
:sig math/arith.(op _ (=) _)
```

Use `:sig Name` for the declaration of a nominal type. To inspect its
constructor and projector as values, use `:type Name.mk` and `:type Name.get`.

A short selector uses the current module's declarations and selective imports.
A module path followed by a dot selects the provider directly, even when it
is not current. For a qualified operator, wrap the entire tagged selector in
parentheses: `math/arith.(op _ + _)`. These outer parentheses are required;
ordinary names keep `math/arith.add`, without parentheses. Parentheses inside
the operator pattern keep their import meaning: `(=)` quotes the equals token.
Slots use `_`, `__`, or `___` directly; parentheses containing slots are rejected.

An explicit module alias works too. If the current module imports `math/arith`
as `arithmetic`, use `:sig arithmetic.(op _ + _)`. Selectors name declarations;
they do not rename imports or accept a whole `import` statement or a list.
This is inspector syntax, not new Kio expression syntax: `:type`, `:pure`,
`:normalize`, and expression input keep their existing rules.

`:which op _ + _` searches every loaded module and lists each provider if
several declare that grammar. Qualify the selector to choose one. For an
operator, `:refs` follows its selected provider and grammar across loaded
modules, including import and use sites; another provider's identically
spelled operator does not count.
For a type alias `Field` and a function `field`, `:sig Field` shows the alias
and `:sig field` shows the function.
`:help` includes a qualified-operator example, and Tab inserts the complete
selector with its required parentheses.

## Expression queries

Expressions use the loaded module's ordinary literal rules. A scalar literal needs an explicit
annotation such as `42[Int]` or a concrete local context that determines its
carrier. A bare `42` query without that evidence is unresolved. `role` alone
does not select a carrier,
and `42[Float]` does not convert integer spelling into a float. See
[literal types and local inference](typechecking.md#literal-types-and-local-inference).

A line that doesn't start with `:` is a bare query. The REPL looks at what the line is and dispatches it the same way the matching meta-command would:

- A **name** — a single identifier or a module-qualified path — routes to `:doc`: it prints the name's doc-comment and signature (or, for a loaded module path, the module summary). Use an explicit declaration command with a complete selector to inspect an operator.
- Any **other expression** — a literal, an application, an operator expression — prints its type first, then what the expression reduces to: the `:type` and `:normalize` views together. Expressions that call host functions usually can't reduce all the way, so the type line is the dependable summary even when the reduced form stays partial.

Either way, a dim footer lists the other commands that fit the same input — each under its full spelling, in the order `:help` lists them — so you can see your options. Input that is neither a name nor a Kio expression prints one line pointing you at `:help`.

```text
kio> example_fn1
An example function that multiplies its two arguments.

See `example_fn2` for a related example.

pub fn example_fn1(x: Int, y: Int) -> Int
(also: :signature  :source  :type  :pure  :normalize  :doc  :which  :references)
kio> example_fn1(3, 4)
example_fn1(3, 4) : Int
mul(3[Int], 4[Int])
(also: :type  :pure  :normalize)
```

A single identifier on its own is read as that name, not as a zero-argument call. To reduce a single name instead of viewing its doc, use `:normalize` explicitly: `:normalize example_fn1` reduces it; `example_fn1` on its own prints the doc-comment and signature.

`:normalize <expr>` shows what the expression reduces to: the REPL simplifies as far as its reduction rules allow — running through function bodies, substituting `let`-bindings, and reducing the intrinsics produced by macro calls. Literals are already values. Host functions never execute here, even when all their arguments are known. An intrinsic can also remain residual when an opaque input hides information its rule needs, such as a product projection whose pair is unknown; free variables likewise remain symbolic.

Numeric literals display their checked values. For example, `010[Int]`
normalizes to `10[Int]`. If `Float` has `role(f32)`, `0.1[Float]` can display
as `0.10000000149011612[Float]`: that decimal preserves the selected binary32
value across host backends. Negative floating zero retains its sign. Source
formatting preserves source digits; normalization shows the semantic value.

Host calls remain visible even when their `()` result is discarded, so an extra `print(...)` still changes the residual form. A call to an opaque generic value also keeps its type arguments, for example `callee[T](arg)[U]`; the brackets show type-application stages that could not reduce. A function result is summarized by where it came from and which parameter groups remain, for example `<closure provider.wrap(x)(y)>`. This is an explanation, not Kio code: the REPL does not repeat the function body or its captured values, and two matching closure summaries are not proof that the functions are equivalent. If reduction leaves a nominal constructor or projector from a dependency in any other result that the current module cannot identify clearly, the REPL prints ordinary qualified `import` lines that distinguish the declarations, then a blank line and the reduced expression. Those lines explain which declarations the answer means; they do not change the loaded module's scope or promise that copying the output produces a complete program. Private declarations and missing surrounding type information can still keep such a copy from type-checking. The REPL omits the extra lines when the current module already has an unshadowed name for every declaration. Reduction uses the same rules as `equiv` proofs (Kio's mechanism for asserting two expressions are equivalent; see [`specs/formal/equiv.md`](../../specs/formal/equiv.md)); the informational closure summary is only a display of that internal result.

`:t` reports just the synthesized type — the same line a bare expression already prints first — and accepts either a name/FQN or an expression. These remain distinct input categories: a spelling that resolves as a declared name or exact item FQN, such as `my_package/examples.example_fn1`, or names a loaded module uses the name branch. Otherwise, a path-shaped spelling that parses in the current module uses the expression branch. That includes an alias-qualified value path such as `value.item`, and a slash-operator expression with either a bare or dotted right operand when `/` is imported. Once that expression parses, any type error is reported as an expression error; if the expression parse also fails, the name-resolution error is reported. Asked of a type-level name (a nominal type or alias), `:t` reports a kind error: a type-level name binds no value, so it has no type to print (use `:signature` for its declaration header). Asked of a `lit` alias, `:t` asks for an annotated expression such as `name[Type]`, because the literal gets its concrete type from the use site.

`:pure` accepts the same two categories and prints either `pure` or `impure`. For a declaration name or exact FQN, it reads the declaration contract: a `pure fn` is pure, while an unmarked `fn` or a `host fn` is impure. Other declaration kinds receive a kind-aware error because they are not executable value bindings. For an expression, the REPL asks whether the compiler would admit that expression as the body of an ordinary `pure fn`. If only an unrestricted function admits it, the answer is `impure`; if neither context admits it, the REPL shows the underlying syntax or type error instead. This is a compile-time query and does not evaluate the expression. The pure context includes nested lambda bodies, so a lambda that refers to a host function is impure even when the query only constructs the lambda and never calls it.

```text
kio> :pure example_fn1
impure
kio> :pure .(x: .) { x }
pure
```

```text
kio> :t example_fn1(3, 4)
example_fn1(3, 4) : Int
kio> :normalize example_fn1(3, 4)
mul(3[Int], 4[Int])
```

An expression that does not parse, or does not type-check, reports the error and leaves the session unchanged. A misspelled name gets a spelling diagnostic. If Kio cannot tell what you entered, it explains the syntax error and marks the relevant part of your input. The `<repl>` line and column refer to that expression, without the command prefix. Expression queries use the names in your current scope, including definitions you entered at the prompt.

`:t` and `:pure` accept both categories described above. `:normalize` accepts only an expression.

- `:signature`, `:source`, `:view`, `:doc`, `:which` and `:refs` accept a name or a fully qualified item path. `:doc` also accepts a loaded module path or an imported module alias.
- `:enter` takes a saved module path. `:ls` accepts a module path or an imported module alias. With no argument, it lists the current module.
- `:undef` takes the name of a definition you entered at the prompt in the current module.

A slash-qualified item path is not a Kio expression: source code must import the item selectively or import its module under an alias and use `alias.item`. The REPL can still answer `:pure my_package/examples.example_fn1` without an import because that input uses `:pure`'s separate FQN/name branch. When a single-category command fails and the argument looks like the *other* category — a slash-qualified FQN handed to `:normalize`, or an expression like `1 + 2` handed to `:signature` — the error adds a one-line nudge toward the command that fits. The nudge is only a suggestion: a command that succeeds is never second-guessed, and the REPL never quietly switches commands on you.

## Browse, import or enter

Use `:ls my_package/examples` to see the declarations without changing
scope. To use a public function from scratch, enter
`import my_package/examples as ex;`. You can now type `:ls ex` or
`:t ex.example_fn1`.

Use `:enter my_package/examples` to work in that module's scope. You can
also start there with `kio repl my_package/examples`. A module path appears
above `kio>` while you are visiting. In scratch you see just `kio>`.

You can use the file's private functions and operators in expressions
and in your own definitions. For instance, enter `let sample = ()` here,
then use `:leave` to return to scratch. Enter the module again and
`:normalize sample` still gives `()`. Each module remembers what you
added until you reset the session or quit.

Nothing you enter changes the file. You can't replace a definition from
the file at the prompt. If you later save a definition called `sample` in
the file, the REPL removes your prompt definition and tells you.

To use a definition from scratch, enter `import __scratch__ as s;` and
refer to it as `s.sample`. This works even if scratch already imports the
module you entered. Use `:scope` to see which imports came from the file
and which you added at the prompt. If a saved edit takes an alias, the
REPL tells you the new spelling and updates uses of that alias in your
prompt definitions.

A line starting with `:` is a REPL command. If your module defines a prefix
operator starting with `:`, pass the expression to `:normalize` or `:t`.

## Tab completion

Press Tab to accept a suggested continuation or see the available
choices. You can press Tab on an empty line to browse commands.
Editing the line closes the menu.

At the start of a line, completion offers `:command` spellings — both the short and long forms. In an argument position, it offers the names the session knows: package module paths, the item names of loaded modules, and their fully-qualified paths.

Expression completion uses the current module's declarations and explicit imports, together with locals bound in the expression being typed. Loading another module does not make its names available as bare expression names. An inner binding hides an outer binding with the same name. Commands that inspect declared names, such as `:source` and `:doc`, still browse the loaded modules' names and fully-qualified paths.

Expression suggestions also follow the syntax at the cursor: type positions
offer type names, operator positions offer the selected operators, and closed
keyword positions offer the choices valid there. Suggestions respect type/value
naming namespaces and insert canonical spellings. Comments and string contents do not receive unrelated
name suggestions.

The menu displays a bounded portion of the results while retaining all matches.
Declaration suggestions identify their kind and show the available type or
signature, including `pure` for a function declared with that contract.
In the terminal, press Tab to move through the candidates, Enter to accept one,
or Escape to dismiss the menu. A match beyond the first displayed portion is
still reachable.

```text
kio> :ent<Tab>
kio> :enter
kio> :enter my_package/<Tab>
my_package/app   my_package/examples   my_package/util
kio> :sig math/arith.(op _ +<Tab>
kio> :sig math/arith.(op _ + _)
```

While you type a function call in the terminal, the REPL can show its
signature beside your input. For example, after `example_fn1(2,` it
highlights `y: Int`. The signature is a hint. Accepting a completion never
inserts it. If the argument grouping is unclear, use `:signature example_fn1`
to inspect the whole declaration.

## Auto-reload

While a REPL session is open, editing any `.kio` file of the package on disk triggers a re-typecheck. The check runs the next time you submit a command, so that command sees the current file contents:

```text
kio> :t example_fn1
example_fn1 : (Int & Int) -> Int
   ... you edit examples.kio in your editor, adding an `example_fn3` function ...
kio> :ls my_package/examples
reloaded my_package/examples
my_package/examples:
  pub fn example_fn1
  pub fn example_fn2
  pub fn example_fn3
```

The REPL checks saved changes before the next command, including changes to
imported files. If the program fails to check, you get the diagnostic and
can keep working with the last version that passed. Save a fix and try again.

A valid save takes effect even if it breaks an experiment. For instance, if
you rename a function that a prompt definition calls, `:scope` shows which
definitions are unavailable. Use `:source` to read what you entered. Fix the
name by entering the definition again, restore the function in your file or
use `:undef` to remove the experiment. Unrelated work stays available.

## Highlighting

When `kio repl`'s output goes to an interactive terminal, types, signatures, and source spans are syntax-highlighted. When the output is redirected to a file or a pipe, or the terminal is `dumb`, the REPL falls back to plain text — so capturing a session transcript gives you clean, escape-free text. The `NO_COLOR` convention is honored.

Move the cursor onto a parenthesis, bracket or brace to see its partner.
If the delimiters do not match, only the one under the cursor is marked.
An error such as `error[type-error]` has the same label as in `kio view`.

## Where to go next

`kio repl` is for *exploring* a package. To *build* one, see [the tooling tutorial](../tutorials/tooling.md); for the language itself, [the language tutorial](../tutorials/language.md). The full `kio repl` contract — every command, every exit code — is in [`specs/cli.md`](../../specs/cli.md).
