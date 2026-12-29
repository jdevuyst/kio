# Kio CLI

The `kio` command-line program drives the Kio transpiler. This document covers the implemented command surface.

For the underlying data model — `<name>.pkg.kio` and its optional `build { ... }` block — see [`package.md`](package.md).

Exit codes signal the **category** of an error (parse, type, macro, …) so that tests can assert implementation-agnostically; see [`exit-codes.md`](exit-codes.md) for the table.

## Terminal output

Human-readable reports use emphasis on capable terminals. Every result
remains understandable in plain text. Kio checks stdout and stderr
independently. A redirected stream, `TERM=dumb`, or `NO_COLOR` set to
any value (including the empty string) disables styling on that stream.
See [diagnostic formatting](diagnostics.md#color-and-tty).

Long checks, builds, tests, documentation tasks and transfers can show
a temporary progress line on an interactive stderr after a short delay.
It clears before the command reports the result.

Commands that return source, paths, scripts, archives or protocol messages
preserve their documented output format. Terminal styling never becomes
part of those bytes.

## Global options

- `--no-cache` — Accepted by every subcommand and may appear before, between, or after positional arguments. In `kio build`, a token consumed as a package-option value or appearing after `--` is literal, not a global option. Disable every persistent on-disk Kio cache for this invocation: both reads and writes. An implementation that keeps no such caches treats the flag as a no-op. The intent is to force a cold semantic run for diagnosis or benchmarking while leaving host-toolchain caches alone. The caches that fall under this contract are Kio-semantic by definition (package-check, typed-module, enriched-IR, emit/artifact, equiv, doc-snippet, …); host-toolchain caches that are content-addressed by their host inputs (e.g., `cargo`'s `target/`, `rustc`'s incremental cache, an emitted Rust crate's compiled artifacts) are outside the scope of this flag and remain on.

- `-V` / `--version` — Recognized at the top level, before any subcommand. Prints the binary name and version (`kio <version>`) and exits `0`. A build ahead of its release tag appends a `-dev (<commit>)` provenance marker — with `-dirty` when the working tree carries uncommitted tracked changes; a released build, or a build from a published crate, prints the bare version.

## Error and warning keywords

Kio reports a compiler error as `error[keyword]` and a warning as `warning[keyword]`. Source locations, messages, related spans and suggested edits describe the individual occurrence. The keyword identifies a documented condition across the CLI and language server. An error without a more specific keyword uses its family, such as `type-error`. The process exit status identifies the command outcome. Several keywords can share an error category. The [code index](../docs/codes/README.md) lists the published keywords.

For macro failures, `macro-rejected` identifies an explanation supplied
by the macro. The compiler uses `macro-error` for its own expansion errors.
Both keywords have exit status `15`. The terminal and language server share
the [attribution and input location](diagnostics.md#macro-rejections).

Commands that report warnings (`check`, `build`, `test`, `sig`, `dep fetch`, `dep remap`, `dep update` and `clean dep`) accept the repeatable option `--ignore-warning KEYWORD`. Each occurrence suppresses that kind for this invocation. An unknown keyword, error keyword, number or missing argument is a usage error (status 2), checked before the command changes files. Suppression affects reporting and strict warning counts. All other validation, including authorization for a breaking dependency update, still applies.

## `kio explain`

`kio explain <keyword|number>` writes the installed version’s explanation to standard output. A keyword selects its article. A decimal process status selects its section of the [exit-code reference](../docs/codes/exit-codes.md). The full CLI reads the bundled manual offline. Reports from the standalone checker use the same keywords and can be looked up with the full CLI. Success returns 0. An unknown identifier, unknown number, or wrong number of operands returns 2.

On a capable terminal, `kio explain` emphasizes the heading and inline
code and resolves article links to offline reading commands and versioned
web links. A pipe receives the original Markdown.

## `kio manual`

Reads documentation bundled with the executable, without a source checkout,
network access, package discovery, compiler-cache initialization, browser, or
pager. It works from any current directory. Top-level `kio --help` explicitly
points to this offline capability.

The virtual root contains `KIO-FOR-AGENTS.md`, `TERMINOLOGY.md`, and the complete tracked `docs/`
and `specs/` trees, including regular non-Markdown files. Tracked files remain
included even when an ignore rule matches them; untracked and generated ignored
files are excluded. Symlinks and other non-regular entries are rejected during
bundle assembly. Files retain their original bytes and repository-relative
paths. The bundle belongs to the executable's version and has a deterministic
content identity; it never reads replacement documentation from the current
directory.

The bare command gives a short entry point identifying the bundled version and
content identity, naming the available operations, and pointing to
`kio manual cat docs/README.md`, `kio manual cat KIO-FOR-AGENTS.md`, and
`kio manual tree`. There is no search or partial-read operation: export the tree
to use ordinary local tools.

### Operations

```sh
kio manual ls [path]
kio manual tree [path]
kio manual cat <path>
kio manual skill
kio manual export [--format=tar.gz-concat|tar|tar.gz]
```

- `ls` lists immediate children of a directory, one per line, in lexical path
  order; directory names end with `/`.
- `tree` lists all descendants in lexical path order, with directories before
  their own children, directory names ending with `/`, and two ASCII spaces of
  indentation per nesting level. Its output describes the complete exported
  logical tree, without internal payload/index files.
- `ls` and `tree` default to the virtual root; an empty path or `.` explicitly
  names that root. A trailing `/` on a directory is accepted. A file is not a
  directory.
- `cat` requires one regular-file path and writes that complete file's exact
  bytes to stdout, without a banner, decoration, or appended newline.
- `skill` takes no operands and writes a complete UTF-8 `SKILL.md` to stdout,
  including on a terminal. Its YAML header names the skill `kio` and
  describes when to use it. The body directs the agent to run
  `kio manual cat KIO-FOR-AGENTS.md` with the project’s compiler. The command
  creates no files. The skill is a separate output, outside the manual tree
  and its archives.
- `export` writes the complete archive to stdout and refuses binary output to
  a terminal. The format option accepts either `--format=VALUE` or
  `--format VALUE`; the default is `tar.gz-concat`.

Paths use `/` separators relative to the virtual root. Absolute paths,
backslashes, empty internal components, `.` or `..` components, and control
characters are rejected. Missing paths, wrong entry kinds, unknown operations,
unknown flags/formats, missing arguments, and extra arguments are usage errors.
The global `--no-cache` flag remains accepted anywhere and has no effect on
manual access. Each operation accepts `-h` or `--help` as its sole argument;
the manual container accepts either flag alone. Help writes readable text to
stdout and exits successfully.

### Export formats

All formats extract the same files and original bytes beneath the same virtual
root. Entries are ordered deterministically, with regular-file mode `0644`,
zero timestamps and numeric ownership, no absolute paths or traversal, and no
symlinks. Gzip metadata is normalized too. Identical bundle and format inputs
produce identical archive bytes.

`tar.gz-concat` consists of concatenated complete single-file tar.gz archives:
each gzip member contains one tar file entry, its padding, and tar end markers.
Export copies the stored compressed members directly. Extraction must read
past the inner tar end markers:

```sh
kio manual export | tar --ignore-zeros -xzf -
```

The final `-` selects standard input; extraction writes into the current
directory without an intermediate archive file. Without `--ignore-zeros`, a
reader can report success after extracting only the first file. The suggested
suffix `.tar.gz-concat` identifies this command's format; it does not enable
the necessary reader option automatically.

The conventional alternatives contain one tar archive with one end marker:

```sh
kio manual export --format=tar | tar -xf -
kio manual export --format=tar.gz | tar -xzf -
```

Prefer `tar.gz-concat` for direct compressed export, or `tar` for immediate
local extraction without recompression. Choose `tar.gz` when a conventional
compressed archive is needed. These describe processing choices, not a promised
end-to-end timing advantage. Export help briefly names `KIO-FOR-AGENTS.md` and `TERMINOLOGY.md`
before `docs/` and `specs/`, identifies the default, points to `kio manual tree`
for complete contents, and includes these commands and their explanation.

**Streams and exit codes:** success is `0`; usage failures, missing paths, and
terminal archive refusal are `2`; archive or output I/O failure is `1`.
Diagnostics go to stderr, never into file or archive bytes. An output error
may leave a partial stream; a failed export must not be treated as complete.

### Documentation references

When console output refers to documentation present in the bundle, it prints
the copyable `kio manual cat <path>` command first and retains the clickable
release-tagged web URL beside or below it. Web fragments remain on the URL;
the manual command reads the whole file. This applies equally to terminals and
captured output. External-action links, such as bug-report and dependency URLs,
do not acquire a manual command.

## `kio init [<package-name>]`

Scaffolds a new Kio package in the current directory. With no
`<package-name>`, the command uses the current directory's basename.
The package name must be a value-name identifier: each lowercase ASCII word
contains letters followed by optional digits, with one underscore between
words. One leading underscore and any trailing underscores are allowed;
`_a`, `a1_b2`, and `foo__` are valid, while `_1a`, `a1b`, `foo_123`,
`foo__bar`, and names beginning with `__` are not.

**Behavior:**

1. Determine the package name from the positional argument or current
   directory basename.
2. Reject invalid package names at the CLI-usage tier.
3. Refuse to overwrite an existing package. If there is a `*.pkg.kio`
   file at the root or `src/main.kio` already exists, exit with a
   usage error and identify the conflicting file.
4. Create `<package-name>.pkg.kio` and `src/main.kio`.
5. Create a package-local `README.md` by default, including in an existing
   repository. Skip it for `--no-readme` or if any directory entry here is
   named `README` or starts with `README.` (ASCII case-insensitive).
   When creation is possible, `-i` offers it with a default of yes.
   `--dry-run` previews the same decision. `kio setup` never creates a README.

The generated package file declares a JS build target under
`out/js/` with the compiler's latest concrete generation baseline,
a package cache under `out/.kio-cache/`, and a
`bridge { main }` block selecting the root module. The generated
`src/main.kio` module declares a `String` host type with `role(str)`,
a `print(p0: String)` host fn, and a `pub fn main` that prints
a hello-world string. No other host declarations are generated.

An explicit `--target <name>` replaces the default target. Repeat it to select
several, in order of first occurrence. Each uses `out/<name>/` and the latest
generation baseline when applicable. `--no-targets` omits all targets but
keeps the cache. These two options conflict. The package name and targets
belong to `init` alone.

`--starter-deps` is an opt-in `init` option. The wizard offers it with a
negative default. Fetch the `macros` library from Kio's Git repository at
`releases/v<compiler-version>` using the ordinary dependency workflow. The
version is the package version without development build metadata. Create
`macros.dep.kio`, `macros.lock.kio`, `deps/orig/macros/` and
`deps/remapped/macros/`. Preserve the starter's imports and bridge.
An existing destination, `src/macros/` or `src/macros.kio` blocks
initialization. A fetch error leaves the project untouched. Preview and
interactive planning use temporary download storage. Both may need network
access. Apply the exact files shown for review without fetching again.

Apply the same defaults as [`kio setup --defaults`](#kio-setup) and accept
the integration options below. `-i` also asks for the package name and targets
when omitted. After creating the package, point to the selected host guides,
`kio setup` for status and
`kio setup -i` for changes. Omit the success hint on preview, cancellation
or error. An existing destination, including a dangling link, blocks creation.

## `kio setup`

Configure integrations with other tools in the current directory. With no
arguments, show the current settings, the effect of the defaults and how to
change them. This inspection makes no changes. Explicit options request only
the named integrations. Combine them in one invocation. `--defaults` selects
the same integrations as `kio init`, with any explicit overrides.

| Option | Behavior | Included in defaults |
| --- | --- | --- |
| `--git` | Initialize Git unless already in a working tree. | Yes, when available. Report a missing Git executable and skip this step unless explicitly requested. |
| `--skill` | Install the exact output of `kio manual skill` at `.agents/skills/kio/SKILL.md`. | Yes |
| `--agents-md` | Append a marked Kio section to `AGENTS.md` or create the file. Preserve existing instructions and avoid duplicate pointers. | No |
| `--git-hooks[=LIST]` | Add [pre-commit checks](#pre-commit-checks). The default selection is `fmt`. | No |
| `--license=<ID>` | Create a `LICENSE` file from a selected template. | No |

Use `--no-git` or `--no-skill` to skip a default. Skipping leaves existing
integrations in place. Conflicting requests fail regardless of option order.
Neither command adds package-level Git ignore rules.

`kio setup --remove` requires one or more removable integrations. Select
`--skill`, `--agents-md`, `--git-hooks` or a combination. Removal only affects
the unchanged skill, Kio section or selected checks. Preserve the rest of `AGENTS.md`. An edited installation
requires review. Default installation skips a conflicting skill and reports it.
An explicit installation or removal conflict prevents the whole request.
Removal cannot delete a repository or license or be combined with `--defaults`.

Both commands accept `--dry-run` to show the validated plan without changing
the project, Git settings or shared cache. Only `-i` or `--interactive` enables prompts.
It requires a terminal and asks for confirmation after showing the changes.
During guided setup, keep installed items by default and allow their removal.
Cancel without making changes. Explicit flags take precedence over prompts.
Reapplying the same integration choices makes no further changes.
License creation always refuses an existing license.

Check all requested operations before writing. Refuse to follow links when
installing or removing project files. Recheck file contents before applying
edits. If a later operation fails, attempt to restore earlier edits that still
match what Kio wrote and report any remaining changes. This does not guarantee
atomicity across files or protect against concurrent filesystem changes.

### Pre-commit checks

`kio init --git-hooks` and `kio setup --git-hooks` install a Git
pre-commit hook for `fmt`. Use `--git-hooks=LIST` to add a comma-separated
selection. Repeated checks run once. The hook runs the `kio` on Git's
`PATH` in the context of the package that installed it.

| Name | Checks |
| --- | --- |
| `fmt` | Formatting of added or modified files that belong to the staged package, using the directory selection rules of [`kio fmt`](#kio-fmt). |
| `doc-fmt` | Formatting of Kio examples in the staged documentation tree. |
| `check` | Typechecking of the staged package. |
| `test` | Package tests, including typechecking. With both `check` and `test`, run `test` once. |
| `sig` | Signature status as reported by `kio sig status`. |
| `git-artifacts` | Generated code for all configured targets and every enabled documentation format, subject to staged Git ignore rules. |
| `build` | Generated code for every configured target, including ignored paths. |
| `doc-check` | Documentation validation. A documentation build includes this step. |
| `doc-build-html` | The generated HTML site, including ignored paths. Requires HTML output. |
| `doc-build-md` | The generated Markdown site, including ignored paths. Requires Markdown output. |

Formatting runs first. A check reads the contents Git is about to commit,
including any unchanged inputs it needs. A partially staged file contributes
its staged version. Checks leave the index, working files, caches and output
directories alone. Unresolved conflicts and unsupported inputs such as
symbolic links or Git submodules in the snapshot cause an error.
Paths used for comparison must stay inside the staged working tree. A sibling
output inside that tree can participate even if it is outside the package.

The [code](#kio-build) and [documentation](#kio-doc-build) comparisons
report missing, changed and extra files. The hook validates documentation
once when both formats are requested. `git-artifacts` always checks tracked
files. It skips a missing expected file only if the staged repository's
`.gitignore` rules exclude it. This also applies when a complete directory
is missing. Personal Git excludes, `.git/info/exclude` and unstaged edits
to ignore files have no effect. Explicit checks override these exclusions
for the requested outputs. The hook reports the number checked and skipped
and identifies absent configurations.

The hook is opt-in. Git must already be set up or be initialized by the
same request. Kio only manages its own unchanged pre-commit script. It
leaves a custom hook or `core.hooksPath` configuration in place and
reports the conflict. Repeating installation adds only the requested
checks. Use `kio setup --remove --git-hooks=LIST` to remove selected checks
or `kio setup --remove --git-hooks` for all of them. Guided setup starts
with the installed list. Edit the list or enter `none`, review the plan
and confirm.

### Choosing a license

On either command, `--license` alone lists the visible templates without
creating project files. `kio setup -i --license` starts at the picker.
No license is preselected. For scripts, supply a catalog ID with
`--license=<ID>`. When the template requires a name, use
`--copyright-holder <name>` or answer the prompt in interactive mode.
The current year is determined in UTC. Kio substitutes these fields
locally. It does not infer the holder from Git. It refuses to replace an
existing license, including `LICENSE`, `LICENCE` or `COPYING` with or without
a file extension. Missing required fields and invalid selections prevent
all project changes.

On the first request Git downloads [Choose a License](https://github.com/github/choosealicense.com)
into the shared Git cache. Kio lists entries marked `hidden: false` and
reads the chosen template at the displayed commit. No checkout or package
dependency is created. Selecting an ID and filling in the copyright holder
do not send those choices to the source. Ordinary setup works offline.

A license request tries to refresh a catalog aged 30 days or more.
After a failed attempt, use the last validated revision with a warning
and wait at least one day before retrying. A first download failure stops
the command. The transfer wait is limited to 15 seconds. A preview uses
temporary storage for any required download and does not advance the
refresh or retry clocks. To force a new download on the next request,
use the specific `kio cache clear` command shown alongside the source.

**Exit codes for both commands.** See [exit codes](exit-codes.md).

- `0` — success, including status, preview and cancellation.
- `2` — usage error, invalid name, conflicting request or existing file conflict.
- `1` — filesystem or tool failure.

## `kio check [<module>...]`

Runs Kio's typechecker on the current source tree and reports type errors. Does not produce build output. Purely local — no network, no fetching.

Use [`--linger`](#saved-file-sessions) to reuse analysis between checks
and share it with the REPL. Each invocation still checks saved files.

Run `kio check` at the package root. Kio checks the [entire
package](package.md#module-name-rules), including dependencies. Selectors
must name modules in that package. For example, `kio check tax/rates` and
`kio check src/tax/rates.kio` both validate the selection and check the
whole package. For an unknown selector, list the available modules
and report a usage error (exit code `2`).

Without a package file in the current directory, supply the filenames of
all the modules to check. For example, if `bill.kio` imports `tax/rates`,
run `kio check bill.kio tax/rates.kio`. Only the files named on the
command line are read. Each must be a module file under the current
directory, with its declared module path relative to that directory.
Omitting filenames or supplying a module name instead is a usage error
(exit code `2`).

A successful check reports unused-code warnings for the selected package.
An unused value parameter or local binding can be marked intentional by
prefixing its name with `_`. Reachability includes the package's public API
and its `equiv` tests. A plain `pub` declaration may have callers outside
the package. A declaration with `pub(path)` has a known set of possible
callers, so the checker can warn when it is unused. A warning can point to
a documentation link that refers to the declaration or its import. Use
`kio doc check` to validate documentation links and examples.

Pass `--deny-warnings` to make a successful check exit with code 90 if it
emitted any warning after applying the invocation’s `--ignore-warning` options,
including a signature advisory or a cache-write warning.
Compilation and usage errors keep their own exit codes. A module selector
validates membership. Unused-code warnings still cover the whole selected package.
The signature advisory applies only to a whole-package check.

### Check timings

Use one of these options to report the work done by this invocation on
stderr. Specifying an unknown view or more than one timing option is a
usage error (status `2`).

- `--timings` summarizes elapsed time, reuse, waits, the slowest modules
  and the most expensive macros. It points to the detailed views.
- `--timings=modules` lists each module and whether Kio checked it,
  reused a result or stopped before reaching it. For checked modules it
  reports elapsed time and, when known, why the module needed checking,
  which import finished last and how long the module waited to start.
- `--timings=macros` groups user macro calls by macro and source location.
  It counts calls and actual evaluations separately, ranks macros by
  total evaluation time and identifies the slowest individual evaluation.
  A shared result can satisfy several calls. Shared preparation and waits
  for shared results are reported separately. During a long evaluation,
  interactive progress shows its location and elapsed time.

Module times include macro work. Parallel work overlaps, so adding the
reported durations can give a larger number than the elapsed time.
With `--linger`, the report includes the current request's connection,
startup and wait time. It excludes earlier requests and idle time.
Collecting timings preserves reuse and never triggers another evaluation.
It leaves the usual diagnostics, exit status and session lifetime unchanged.

## `kio build`

Transpiles one or more packages to one or more compilation targets declared in the `build { ... }` block of `<name>.pkg.kio`.

```text
kio build [--check] [--package NAME]... [--skip-unsupported-targets] [TARGET]...
```

Every positional argument is a target name. `--package` is repeatable and
`--pkg` is its alias. Each occurrence takes one package name, either as its
next argument or after `=`. A consumed package value is literal, even when it
starts with `-`. Options may be interspersed with target names; their position
does not create groups or limit which targets they apply to.
`--` ends option parsing: every following argument is a literal target name,
including `--help`, `--no-cache`, or strings that resemble file paths.
An unknown option or a package option missing its value is a usage error (`2`).
`-h` and `--help` print the command help when parsed as options, not name values.

With no package selector, discover every package in the current directory's
subtree. `--package NAME` selects the discovered `<NAME>.pkg.kio`, whose
declaration must agree with its filename. Names are not directory or file
paths. An unknown name is a build error. If more than one discovered package
has a requested name, report an ambiguity with their locations; selecting a
narrower current directory disambiguates them. Unfiltered discovery continues
to build independent packages that happen to share a name.

With no target names, emit every target in each selected package. Otherwise,
emit the requested target names wherever they occur in those packages.
Each requested name must match at least one target across the selected package
set; a name missing everywhere is a build error before any output is written.
Validate selected package manifests before selection; skip a package with no
matching targets before checking its module bodies or emitting output. A
package without a build block has no matching targets in this mode.

Names are exact: `target js` has name `js`, while `target (js, "web")` has
name `web`. There is no selection by backend group: `kio build js` does not
select targets named `web` or `worker` that use backend `js`. Package and
target selectors form one invocation-wide selection, not argument groups:
`kio build --pkg a web --pkg b worker` is equivalent to
`kio build --pkg a --pkg b web worker`: each builds each matching target in
either package. Repeated names select the same package or target only once.

**Behavior:**

1. Confirm the package marker — exactly one `<name>.pkg.kio` at the package root — before walking the source tree. If absent, exit with a message pointing at how to scaffold one.
2. Read the `build { ... }` block off the parsed package file. With no target names, a package file with no build block is a build error with a message pointing at how to add one.
3. For each selected target, hand the target block's key/value map to the backend explicitly named in its header, independently of the target name.
4. Each backend validates its keys (unknown keys are an error) and writes output under the target's `out` directory (relative to the package root).
5. `--skip-unsupported-targets` only affects implicit selection (no target names). When set, a target whose backend isn't recognized by this build of `kio` is skipped instead of erroring; each skip emits `warning[skipped-unsupported-target]: skipping target '<name>': no backend in this kio build` on stderr unless that warning is ignored. Control characters in the target name are escaped. Exit 0 if every target that did run succeeded, including the case where every target was skipped. Explicitly selected targets with an unsupported backend still error. The flag suppresses unsupported-backend skips only — other build-time failures remain errors: duplicate target names, key-validation errors, codegen errors, and runtime audits. Malformed manifests and module parse / use / type errors retain their corresponding compile-time error categories.

With `--check`, Kio generates the selected targets in memory and compares
their files with the selected output directories on disk. The same package
and target selectors, signatures and source checks apply. Kio leaves the
outputs and caches untouched. It skips the write probes used to reserve
output directories. A successful comparison does not establish that the
caller has permission to write there.

The comparison reports each missing, changed or extra file on standard
output, in path order within each package. File contents must match byte
for byte. Empty directories and file timestamps do not affect the result.
A symbolic link in an output tree is a difference. Kio does not descend
through it. The command returns `0` for a match and `41` for differences.
An error building or reading a selected target takes precedence over `41`.

The contract for per-backend output layout and incremental behavior is backend-specific and documented alongside each backend in [`specs/backends/`](backends/) ([`backends/js.md`](backends/js.md), [`backends/rust.md`](backends/rust.md)).

For each successfully built target, `kio build` warns when a valid explicit
name has a known conflict in its host's ordinary import or loading workflow.
The warning identifies the target, field and reason. A build that restores
cached output reports the same warning. See the [backend naming contract](backends/README.md#the-package-namespace).

Package loading checks [directory separation](package.md#build-target-files)
for every declared output. `kio check`, `kio test` and the editor report
conflicts even if no build is requested. The check creates no directories
or probe files. `kio fmt` can still format a package file with a conflict.

Before writing, `kio build` and `kio doc build` prepare only the selected
destinations. They use temporary files to identify aliases on the actual
filesystem, then remove those files before emission or cache restore.
A confirmed conflict returns build error `40` and preserves the existing
contents of the outputs. Independent later package failures still do not
roll back successful packages.

Rebuilds, including cache restores, follow the [generated directory
rules](package.md#generated-directories). To inspect differences without
replacing the contents, use `--check`. To remove output without building it,
use [`kio clean build`](#kio-clean-build).

## `kio test [<module>...]`

Runs [equivalence claims](language.md#equivalence-claims-equiv) by
partially evaluating each arm and comparing the residual normal forms.
See the [formal account](formal/equiv.md) for the reduction rules.

The [input rules for `kio check`](#kio-check-module) apply here too.
In a package, selectors limit which modules' claims run. The whole
package must still typecheck. Without a package file, list all input
files explicitly. Kio runs the claims in those files.

**Dependency modules are skipped by default.** A [dependency](package.md#dependency-files) materializes its modules under the `<local>/…` re-rooted root (the dependency's local name becomes a synthetic leading module segment — see [`package.md` § Dependency files](package.md#dependency-files)). `kio test` discharges only the **current package's own** equiv blocks — every module whose leading path segment is *not* a declared dependency's local name — so testing a dependency's internal laws stays the dependency author's job, not the consumer's. Pass `--include-deps` to discharge the dependency modules' equiv blocks as well. When the default skips one or more dependency equiv blocks, `kio test` prints a one-line note to **stderr** (stdout, which the result line and any failure detail go to, stays the consumer's own blocks only): `note: <N> equiv block(s) in dependency modules skipped; pass --include-deps to include`. The note is suppressed when nothing is skipped (the package declares no dependency, or `--include-deps` was given). A `<module>` selector still composes with the default: a selector that matches a dependency module discharges it only under `--include-deps`.

**Behavior:**

1. Run the same parse / use-resolution / name-resolution / type-check pipeline as `kio check`. Compile-time failures surface their own category exit code per [`exit-codes.md`](exit-codes.md); the runner reports nothing past that point.
2. Walk every typechecked module that is in scope — the modules matching the `<module>` selectors (or all of them when none is given), minus the dependency modules unless `--include-deps` was passed — and select each `equiv` declaration.
3. For each equiv, evaluate every arm body via the host-independent partial evaluator and group the residual normal forms by α+η-equivalence (see [`specs/formal/equiv.md`](formal/equiv.md) § 4). Parametric equivs run too: type parameters represent arbitrary types shared across the arms, and each value parameter is bound, once per equiv block, to a fresh opaque atom shared across every arm so equal references on different sides compare equal. Opaque polymorphic applications retain their type arguments for residual comparison; known type abstractions and type-insensitive primitives reduce under their rules. An executed structural-recursion totality fault in an arm or in an α/η closure-comparison probe aborts discharge before normal-form grouping and reports the Totality category. When the package enables `build { cache "<path>"; }`, an implementation may reuse a fresh per-equiv cached result instead of re-running the evaluator; the printed result and exit code are identical to a fresh discharge, stale or malformed cache entries are ignored, and a totality-fault outcome is never stored as an ordinary equiv result.
4. Print one line per equiv to stdout, indented two spaces: `` pass equiv `<name>` in <module> `` for a single NF group, or `` fail equiv `<name>` in <module>: arms split into <N> normal-form groups `` followed by one further-indented (four spaces) `group <label> (arms <indices>): <pretty-NF>` line per class. Labels follow the first appearance of each class, from `A` through `Z`, then `AA`, `AB` and so on. The `<name>` in equiv lines is wrapped in backticks; module paths are not.
5. If the source tree contains `.kio` source but zero `equiv` items, print `no equiv blocks found` (no indent) and exit `0` — absence of tests is not a failure.
6. Otherwise print a final summary line preceded by a blank line: `result: <n>/<total> equiv blocks passed` on success or `result: <n>/<total> equiv blocks failed` on failure. The noun agrees with `<n>`: `block` for `1`, `blocks` otherwise.

**Failure modes.** Apart from `0` (every equiv passed), `kio test` exits with one of:

- `50` — at least one equiv split into ≥2 normal-form groups (the `5x` test-error tier).
- `16` — an evaluated structural-recursion entry or callback edge failed its totality check, including one executed by an α/η closure-comparison probe.
- `2` — CLI usage error: an unknown flag, an unknown selector or a missing package when no explicit files were supplied.
- Any compile-time category code if step 1 fails before the runner sees an `equiv`.

The full table of category codes lives in [`exit-codes.md`](exit-codes.md).

This is the `kio test` surface.

## `kio fmt`

Formats Kio-family source files in place to the canonical style. The canonical style is specified in [`style.md`](style.md); the rules below describe what the CLI does, not what the output looks like.

Kio's formatting is opinionated and non-configurable: there is one canonical style, and `kio fmt` produces it. Running `kio fmt` on already-formatted source is a no-op.

**Selecting what to format.** With no arguments, start at the current
directory. A directory inside a package selects that package's files
under the directory. This includes root metadata, modules in `src/`
and declared dependencies in `deps/remapped/`. Skip `deps/orig/`
and unrelated files. Outside a package, walk recursively, skipping
`out`, `target` and hidden directories. On reaching a package, apply
the package rules. A directory walk does not follow directory symlinks.

An explicit filename selects that file regardless of package membership.
Visit arguments in command-line order. Ordinary modules are parsed from their written import clauses, including complete operator grammars, without reading provider declarations. Each selected file retains its declared module-path context: the declaration plus `.kio` must be an exact suffix of the selected path, and a mismatch is a parse error. A nearby `*.pkg.kio` file does not alter that context. Provider availability, visibility, and matching exports are resolution checks, not formatting prerequisites.

Kio-family source files include regular modules (`*.kio`), package files (`*.pkg.kio`), signature changelogs (`*.sig.kio`), dependency declarations (`*.dep.kio`), and dependency lock files (`*.lock.kio`).

**Modes:**

- **Default (rewrite).** Format each visited file in place. Each file whose canonical form differs from disk is listed on stdout, one path per line. A run with no changes prints nothing. Writes are atomic — the canonical form is written to a sibling temp file and renamed over the original — so an interrupted `kio fmt` never leaves a half-written file.
- **`--check`.** Don't write anything. List paths whose canonical form differs from disk on stdout, one per line, and exit `60` if any do (`0` if every file is already canonical). With `kio fmt --check -`, a difference prints `<stdin>` and returns [exit code 60](exit-codes.md).
- **`-` (stdin).** Read source from stdin. Unless `--check` is present, write the canonical form to stdout. The stream is parsed as a regular `*.kio` module (there is no way for stdin to identify itself as another Kio-family file kind). Its written import grammars are parsed independently of any provider source tree. Useful for editor integration. Cannot be mixed with file or directory arguments.

**Encoding and line endings.** Source must be valid UTF-8; non-UTF-8 input is rejected at the parse-error category (exit code `11` — see [`exit-codes.md`](exit-codes.md)). Output is always LF; a CRLF or mixed-line-ending input rewrites to LF and is reported as "would change" under `--check` even when no other reformatting is needed.

**Parse failures.** Bail with the parse error's exit-code category — see [`exit-codes.md`](exit-codes.md). The formatter does not attempt partial formatting on syntactically invalid input.

## `kio doc <subcommand>`

`kio doc` is a subcommand container for the package's Kiodoc
content. It has three subcommands — `check` (validate), `fmt`
(canonicalize Markdown snippets), and `build` (validate, then
render a documentation site). All three read the `docs` field of
the `build { ... }` block in the package's
`<name>.pkg.kio` (see
[`package.md` § Build target files](package.md#build-target-files))
in each package. `check` and `fmt` require a package with a `docs` block in
the current directory. `build` discovers packages in and below the current
directory and skips packages without a `docs` block. See
[`kiodoc.md`](kiodoc.md) for the directive contract and the
rendered-output structure.

### `kio doc check [<path>...]`

Validates the Kiodoc directives, embedded Kio snippets, intra-doc
links, and `///` doc-comments in the package, without rendering.

With no positional argument, Kio checks Markdown under the directory named
by `docs.md_src` and doc-comments in the package's regular modules. This includes
private modules. A module belongs to the nearest enclosing package, so a
nested package supplies its own module documentation. With one or more `<path>` arguments, only the matching files are validated — each `<path>` must point at a markdown file under the docs tree or a regular module file under the package. Unknown paths exit at the CLI-usage tier (code `2`) with a diagnostic naming the available files.

`kio doc check` accepts **paths only** (not module names): the two surfaces it validates — markdown files and `.kio` doc-comments — are file-keyed, not module-keyed, and a single dispatch surface keeps the contract obvious. (`kio test`, where the natural unit *is* a module, also accepts module-name selectors.)

**What it validates.** `kio doc check`:

1. Walks the `docs.md_src` directory recursively, validating every
   `.md` file. For each: parse Markdown fences (visible
   ` ```LANG {attrs}\n…\n``` ` and the hidden HTML-comment form
   `<!--LANG {attrs}\n<body>\n-->`), build the document model
   (harness declarations indexed by name — forward references are
   an error; document-scoped support files; snippets in source
   order; output fences paired with their preceding snippet via the
   pairing rule), and for each `kio` fence not marked `{ignore}`
   validate the resulting Kio input: standalone module snippets,
   harness-substituted snippets, file-backed harness snippets, and
   `variant=KIND` file-kind snippets. The actual check or parser
   exit must match `check_exit_code=N` (default `0`).
2. Walks the package's regular module `*.kio` source files
   (excluding `*.pkg.kio`, `*.sig.kio`, `*.dep.kio`, and
   `*.lock.kio`), collecting
   every `///` doc-comment on the module node and each top-level
   declaration. Each `kio` fence marked `{@}` is wrapped in a
   synthetic top-level fn in the surrounding module's namespace
   and validated with `kio check`. See [`kiodoc.md`](kiodoc.md)
   § Doc-comment input surface.
3. Validates every `` [`name`] `` intra-doc link and every
   `` [`@signature term`] `` / `` [`@source term`] `` /
   `` [`@type term`] `` directive in the prose of both surfaces.

The Markdown walker skips `out`, `target` and hidden directories.
Module documentation follows [package membership](package.md#module-name-rules). The run-trigger attributes (`stdout`,
`stderr`, `run_exit_code=N`) are recognized only structurally —
their pairing rules are enforced, but the snippet is not run and
output is not compared.

### `kio doc fmt [--check] [<path>...]`

Formats formattable Kiodoc `kio` snippet fences in Markdown files
under the package's `docs.md_src` tree. It does not format `///`
doc-comments; those are module-source input, not Markdown files.

With no positional argument, every markdown file under `docs.md_src`
is visited. With one or more `<path>` arguments, each path must
point at a markdown file or directory under the configured docs
tree; directories are walked recursively. Unknown paths, paths
outside the docs tree, and non-Markdown files exit at the CLI-usage
tier (code `2`).

`kio doc fmt` uses the Kiodoc document model, not a raw Markdown
fence scan. For each non-ignored `kio` snippet, it applies the same
snippet placeholders, harness substitution, accumulating-harness
aggregation, file-backed harness assembly, and `variant=KIND`
routing that `kio doc check` uses. The resulting virtual Kio source
is formatted with the same parser and pretty-printer used by
`kio fmt`, and the command rewrites the original fence body only
when the formatted virtual source maps cleanly back to that body.

Opaque/output/text fences are skipped. Invalid snippets and snippets
whose formatted virtual source cannot be mapped cleanly back to the
visible fence body are reported as Kiodoc contract diagnostics
(exit `70`); the command does not partially rewrite a file in that
case.

Modes:

- **Default (rewrite).** Format each visited Markdown file in place.
  Each file whose canonical form differs from disk is listed on
  stdout, one path per line. A run with no changes prints nothing.
- **`--check`.** Don't write anything. List Markdown files whose
  formattable snippet bodies differ from canonical output on stdout,
  one per line, and exit `60` if any do (`0` if every file is
  already canonical).

### `kio doc build`

```sh
kio doc build [--format=html|md]... [--check]
```

By default, build every enabled format in each package. A `docs` block
enables HTML at `out/docs/` unless you choose another directory or disable
it with `html_out ()`. To enable Markdown, set `md_out` to a directory.
Omitting `md_out` or writing `md_out ()` disables Markdown.

Kio checks [directory separation](package.md#build-target-files) across
the workspace before rendering or comparing files. Selecting one format
does not permit writing over the other format's directory. Overlap is a
build error (status 40).

Use `--format=html` or `--format=md` to select one format. The value can
also follow a space. Repeat the option to request both. Each requested
format must be enabled in at least one package. Otherwise the command
reports the missing format and exits with `40` before writing any output.
In a workspace, each package builds only the selected formats it enables.

The command validates each selected package before rendering it. Links
can cross module and page boundaries, so a build always covers the whole
package. To validate individual files, use [`kio doc check`](#kio-doc-check-path).
With no format selection, a package with both outputs disabled is still
validated. The command reports each site it writes and its destination,
or says when a package has no enabled outputs. Rebuilding replaces the
entire [generated directory](package.md#generated-directories) for each
selected site. This removes stale pages, local edits and extra files.

Add `--check` to compare the same sites without writing them. The
[build comparison rules](#kio-build) apply to each selected directory,
including the final HTML assets after source overrides. See
[`kiodoc.md`](kiodoc.md) for the site structure, URLs and anchors.

**Exit codes.** Per [`exit-codes.md`](exit-codes.md):

- `0` — validation passed, rendering succeeded when requested and any selected checks matched.
- `41` — `kio doc build --check` found missing, changed or extra output files.
- `70` — at least one Kiodoc contract violation (undeclared
  harness, multi-`@NAME` on one fence, forward harness reference,
  duplicate harness declaration, repeated attribute, unknown
  attribute, missing or orphan output fence, intervening fence
  between snippet and output, `{@NAME}` / `{}` / attribute-less
  ` ```kio ` inside a `///` doc-comment, unresolved intra-doc link or directive term,
  snippet whose `kio check` exit didn't match `check_exit_code`,
  or `kio doc fmt` found an invalid or unmappable Markdown snippet).
- `60` — `kio doc fmt --check` found at least one Markdown file
  whose formattable snippets are not canonical.
- `40` — no package was found or the site could not be rendered. The build skips packages without a `docs` field.
- `2` — CLI usage error (an unknown flag or subcommand).

**Diagnostics map back to source.** When a snippet's `kio check`
fails, the diagnostic locates the error in the originating source
file — `<path>:<line>:<col>: <message>` referring to the source
line, not a temporary path. On any check failure, the runner also
prints the assembled source for the failing snippet (after harness
substitution, or with the synthetic fn appended for `{@}`
snippets) so the author can see what was actually compiled.

## `kio sig <subcommand>`

Both `kio sig` and `kio-prime sig` inspect and manage a package's history. Commands that typecheck the package use the source language accepted by that compiler.

The command records and gates the package's versioned **contract-surface changelog** (`<pkg>.sig.kio`). The full contract — the compatibility relation, the changelog grammar, and the per-subcommand semantics — is specified in [`versioning.md`](versioning.md); this section is the command-line surface.

Bare `kio sig` reports the same state as `kio sig status` without changing
files. Before the first seal the baseline is empty. Review initial host
requirements (`80`) before using `kio sig stage --force`. Initial exports
alone (`81`) need only `kio sig stage`. An unchanged empty interface (`0`)
has nothing to seal.

**Subcommands:**

- `kio sig stage [--force]` — record the live delta into the current draft. Bare `stage` records a **compatible** delta (writing into the draft's `nonbreaking` partition) and errors if the live surface breaks the last sealed contract; `--force` records a break (writing a `breaking` section), staying unsealed-pending until a `commit`.
- `kio sig commit [-m | --message "<message>"]` — seal the current draft and increment `v(N)`. Records no contract change of its own; errors on any unrecorded delta (compatible or breaking). The optional `-m` / `--message` message is stored as the sealed version block's doc comment and shown by `kio sig log`.
- `kio sig uncommit` — pop the most recent sealed version back into the draft (tip-only). `--force`-gated: it refuses by default with a note that it rewrites a sealed contract (prefer a forward fix), proceeding only with `--force`.
- `kio sig status` — the authoritative CI gate. Exits `0` (clean), `80` (unrecorded break of the sealed contract), `81` (unrecorded compatible drift), or `82` (a recorded break not yet sealed), per the precedence in [`versioning.md` § The `kio sig` command](versioning.md#the-kio-sig-command) and [`exit-codes.md`](exit-codes.md).
- `kio sig log [--breaking] [--since <N>]` — pretty-print the changelog, each version with its commit message. `--breaking` and `--since <N>` are **read-only display filters**.

The write-path subcommands (`stage`, `commit`, `uncommit`) accept `--stdout` to print the would-be changelog instead of writing the file.

**Package scope.** `kio sig` operates per package: an argument that names an existing path (a directory or a `*.pkg.kio` file) is a **package selector**, anything else is not a valid `kio sig` positional. With no selector it discovers and processes every package in the current directory's subtree, each with its own changelog and generation (no cross-package rollback); with selectors it scopes a subset.

**Build-time staleness warning.** When a package has a `<pkg>.sig.kio`, checking the whole package or building it warns about an unrecorded break against its last sealed contract. The same rule applies to `kio-prime check` and `kio-prime build`. By default the command succeeds with the warning. With `check --deny-warnings`, a visible warning makes a successful check exit with code 90. Use `kio sig status` for the detailed compatibility verdict. See [Build-time staleness warning](versioning.md#build-time-staleness-warning).

## `kio query`

`kio query [--linger[=DURATION]] <operation> <file.kio> <line>:<column>`
answers one question about a saved file and exits. It uses the
[language server's operations](#kio-lsp) in the current process. It reads
saved sources, including imported modules. It has no access to an editor's
unsaved buffers. The [session option](#saved-file-sessions) permits
reuse of saved analysis. For both `kio query` and `kio view`, a module
inside a package must [belong to it](package.md#module-name-rules).

Lines and columns start at 1. A column counts Unicode scalar values,
including one for a tab. The position just after the last character of a
line is valid. CRLF counts as one line break.

| Operation | Result |
| --- | --- |
| `hover` | The type at the cursor and, when available, the declaration signature and Kiodoc text. |
| `definition` | The resolved declaration's location and line of source. |
| `references` | Uses of that binding, each with its location and source line. Excludes the declaration. |
| `completion` | Candidate names with any available detail at this position. |
| `signature-help` | The enclosing call's signature and the active parameter, numbered from 1 when available. |

Locations use `path:line:column`, relative to the project root for files
inside it. Navigation results appear in file and source order. A successful
query prints its answer or a message identifying the empty result and
exits with status 0. Invalid arguments, including a position outside the
file, give status 2. A failed analysis reports the current error with its
[exit status](exit-codes.md) and supplies no answer from an older check.

## `kio view`

`kio view [-P] [--linger[=DURATION]] <file.kio> [<line>:<column>]`
opens a read-only view of one saved file. Positions use the same
[one-based coordinates as queries](#kio-query). The cursor starts at
the given position or at the beginning of the file.

In an interactive terminal the viewer shows line numbers, highlights
source and marks diagnostics. Move the cursor to see messages on that
line and the type or documentation at the cursor when available.

| Keys | Action |
| --- | --- |
| Arrows or `h`, `j`, `k`, `l` | Move the cursor. |
| Space, `b` | Page down or up. |
| `g`, `G` | Go to the first or last line. |
| `/`, then Enter | Find literal text in the file. Escape cancels the search. |
| `n`, `N` | Find the next or previous match, wrapping around. |
| `]`, `[` | Go to the next or previous diagnostic in this file. |
| Tab | Hide or show information about the name or expression. |
| `q` | Close the viewer. |

While open, the viewer checks for saved changes, including changes to
imports. It refreshes the text, highlighting, diagnostics and answers
together, keeping the reader's place where possible. If the new program
fails to check, the viewer shows the current text and errors and
withholds answers from the earlier program. If the file disappears,
the viewer exits with an error.

`-P` prints the entire file once with line numbers and inline diagnostics.
Kio still checks that the given position exists. The viewer uses this mode
automatically outside an interactive terminal. Redirected output is plain
text. The command exits with status 0 for a successful check, the
[analysis error status](exit-codes.md) for a failed check or 2 for bad
arguments. In the interactive viewer the last displayed check determines
the result.

## `kio lsp`

Runs the Kio language server. The server speaks the Language Server Protocol (LSP) as JSON-RPC over stdio (the LSP default that every client supports out of the box); editor integrations spawn it as a subprocess and route LSP messages through its stdin/stdout.

`kio lsp` takes no positional arguments and no flags (only `-h` / `--help`).

**Current surface.** Live diagnostics for type / parse / use / name-resolution / macro / totality / bridge / dependency errors as the user types, plus the same unused-code warnings as `kio check` on clean package snapshots. Hover, goto-definition, find-references, document highlights, document symbols, folding ranges, identifier completion, whole-file formatting, per-token semantic classification, rename, inlay hints, signature help, and quick-fix code actions are implemented. The advertised `serverCapabilities` track what the server actually implements — clients that look for unimplemented capabilities will see them absent and won't issue the requests.

Concretely, the server advertises:

- `textDocumentSync` with `openClose = true`, `change = Incremental`, `save = { includeText: false }`. Incremental sync means the editor sends `textDocument/didChange` with range-keyed edits; the server applies them to its in-memory overlay and reanalyzes the package after a brief debounce. The overlay is authoritative for as long as a document is open — analysis reads from it, not from disk, so out-of-band disk edits don't affect diagnostics until the editor sends a matching `didChange` or the document is closed and reopened.
- `hoverProvider = true`.
- `definitionProvider = true`.
- `referencesProvider = true`.
- `documentHighlightProvider = true`.
- `documentSymbolProvider = true`.
- `foldingRangeProvider = true`.
- ``completionProvider = { triggerCharacters: [":", "[", "(", ",", "`", "@", ".", ">"], resolveProvider: false }``.
- `documentFormattingProvider = true`.
- `semanticTokensProvider = { legend: { tokenTypes: […], tokenModifiers: […] }, full: true, range: false }`. The legend and token/modifier encoding are documented in the `textDocument/semanticTokens/full` entry below.
- `renameProvider = { prepareProvider: true }`. The server supports both `textDocument/prepareRename` and `textDocument/rename`; see entries below.
- `inlayHintProvider = { resolveProvider: false }`. The server supports `textDocument/inlayHint`; see entry below.
- `signatureHelpProvider = { triggerCharacters: ["(", ",", "{"] }`. The server supports `textDocument/signatureHelp`; see entry below.
- `codeActionProvider = { codeActionKinds: ["quickfix", "source.fixAll", "refactor.rewrite"], resolveProvider: true }`. The server supports eager quick fixes for diagnostics that carry materialized edits, compatible diagnostic fix-all edits, lazy quick fixes resolved through `codeAction/resolve`, and the nested-call UFCS refactoring.

And handles:

- `initialize` / `initialized` — handshake.
- `textDocument/didOpen` — seed the overlay with the editor's text and version, schedule reanalysis.
- `textDocument/didChange` — apply each `TextDocumentContentChangeEvent` to the overlay in order, bump the stored version, schedule debounced reanalysis. Successive edits to the same package within the debounce window coalesce to one analysis. Independent packages retain their own pending diagnostics work.
- `textDocument/didSave` — informational (the overlay is already authoritative). Schedules reanalysis so editors that auto-save without sending intermediate `didChange` notifications still see fresh diagnostics.
- `textDocument/didClose` — drop the overlay entry; subsequent reads fall back to disk. Diagnostics for closed files stay published until the editor clears them (LSP convention).
- `shutdown` / `exit` — clean shutdown.

Typed foreground requests (`hover`, `definition`, `references`, completion detail, prepare-rename, and rename) do not wait for the normal diagnostics debounce when the stored typed snapshot is missing or stale for the open document version. They schedule an immediate analysis request, still return from the latest available snapshot for that JSON-RPC response, and let the fresh result arrive asynchronously through later diagnostics / typed requests. Hover, definition, and completion detail may satisfy that fresh request with a focused single-module typed shard for the file under the cursor; references, prepare-rename, and rename require full-package typed analysis because their answers are workspace-wide.

Repeated foreground requests for the same captured editor view may share
pending or running work for the same package and focus. The existing
freshness requirements still govern the results each request can return.

Prepare Rename and Rename withhold results while the full analysis awaits a
refresh after a relevant editor change. Their binder identities and edit
ranges use the captured source identities and text as well as document
versions. An editor can reuse a version number after reopening a document.
A closed file that supplies the queried text or receives an edit must still
match the analyzed bytes when the server answers.

Syntax-backed requests authenticate a concrete `file:` URI and the exact file-path/declaration correspondence before using a parsed or lazy module. Relative or otherwise invalid file identities and path/declaration mismatches are not reinterpreted through the workspace: hover, completion, and signature help return `null`, while code actions retain only self-contained eager fixes from `Diagnostic.data.fixes`. Once that file context is authenticated, completion, signature help, and contextual code actions may retain their lazy-header behavior when a body is incomplete. Hover requires a complete applicable parse of the current document; if that is unavailable, it returns `null` instead of consulting stale typed facts. Closed files enter the same file-context parser directly rather than falling back to context-free parsing. Untitled and other non-file buffers parse their own written import grammars without a provider source root. Provider changes may affect typed semantic answers and import-list suggestions, but never supply the consumer's parse grammar.

Block-macro heads navigate to their ordinarily selected declarations. Continuation labels support hover, definition, references, document highlights, prepare-rename, and rename. A label is identified by its selected macro declaration and descriptor position; equal spellings in another macro or an ordinary value binding are separate. Hover shows the block exposure and declaring macro. Rename changes the descriptor label and its corresponding call-site labels, rejecting a collision with another label of the same macro. These label queries require the captured provider sources to remain current; changing only a provider cannot authorize navigation or edits from an older label snapshot. Parsing, formatting, and source token classification remain independent of provider definitions.

Block-call completion uses the current selected declaration header. A snippet-capable client receives an editable prefix-values region and the ordered trailing-block scaffolds, favoring the trailing-block spelling; the prefix region does not assert an argument count. Continuation completion offers only the next declared label after the already-written matching labels, not labels from unrelated macros. Block signature help displays the public call type, a prefix-values region, and each block's exposure and label, highlighting the current region even in an incomplete body. Prefix arguments follow ordinary public call semantics; descriptor count and private implementation grouping do not determine their arity.

A wrong continuation label can offer a token-local replacement which is fully rechecked before publication. A missing trailing block can instead offer “Add missing trailing block scaffolds.” This explicitly maybe-incorrect action inserts labelled empty bodies for the user to fill; it does not claim to repair type errors or invent a sequence result. Its exact compiler-produced edit is regenerated against the current source and providers, and its resulting syntax is checked. Ordinary eager fixes retain their full semantic recheck.

A reverse block-call splice with an elided final labelled child is a parse
error. Its diagnostic offers a brace-insertion fix around that child,
preserving comments and the reverse receiver's outer-call attachment. The
LSP quick fix uses those source-authenticated edits without guessing another
callee or relocating the receiver. Parentheses around the call do not bypass
the required braces, and formatting retains them after repair.

Named selective aliases carry independent local refactoring identities.
References and highlights on an explicit alias follow its destination token and
uses, not the provider declaration or other aliases. The source selector belongs
to the provider binding instead. Alias rename changes the destination and its
uses while preserving the source selector; where provider rename is supported,
it changes source selectors and unaliased uses while preserving explicit local spellings. This
also applies to `name as name`. Local aliases of host declarations are
renameable without renaming the host declaration. Names retain their identifier
class, and a rename that would capture a lexical binding is refused. Module
alias rename remains excluded. Source-local alias facts must match the current
analyzed source snapshot.

### Request methods

Inspection presents a resolved declaration's kind alongside its signature or
type: ordinary `fn`, `pure fn`, `host fn`, `macro`, or `host type` as applicable.
An ordinary `fn` label does not assert that every call performs effects. A local
value retains its inferred type; a function type alone carries no declaration
purity contract. Macro classification describes compile-time expansion, not the
purity of the generated runtime expression. Metadata follows the selected
declaration through aliases and is omitted when its source facts are stale or
unavailable.

In recursive-group fixes, a **strongly connected component (SCC)** is a set
of declarations in which every member depends transitively on every other
member. This dependency relation determines whether a group is genuinely mutual.

- `textDocument/hover` — returns Markdown content for the token under the cursor, plus a range highlighting that token or expression. Declaration hovers show the declaration signature and its rendered `///` Kiodoc prose. A recursive type-group member shows its complete written `rec { ... }` context with only that member's prose; the group's `rec` keyword shows the complete declaration and its separate outer prose. Nominal entries retain their owning compact declaration and recursive context. These source views follow [Kiodoc's group-aware rendering](kiodoc.md#what-signature-renders). A resolved macro call head shows the declared macro signature, its documentation and the concrete result type. A type application following the call preserves the call head as a navigation target. Builtin names in `__intrinsics__` and `__comptime__` show their builtin documentation. Expression hovers fall back to the synthesized type as a fenced code block `` ```kio … ``` ``. Returns `null` when no hoverable declaration, builtin, or typeable expression is under the cursor or the URI-backed parser context is unavailable.
- `textDocument/definition` — returns a `Location` pointing to the declaration site of the binding under the cursor. Top-level functions, newtypes, host functions, locals, and type parameters resolve to the file and span that declares the item. Explicit selective alias source selectors, destinations and uses follow the original provider declaration, including literal and macro declarations. Intrinsics and module import aliases have no source-file jump target in this response and return `null`.
- `textDocument/references` — returns the list of all use-sites for the binding under the cursor, across the entire package. The response list is sorted by file URI then by position. `includeDeclaration` is honored: when `false`, the binding's semantic declaration span is excluded regardless of whether the request cursor is on that declaration or on a use; the queried use remains in the result. Returns `null` when no resolvable binding is under the cursor, `[]` when a binding is found but no reference spans were recorded.
- `textDocument/documentHighlight` — returns the occurrences of the binding under the cursor within the current file only, as a `DocumentHighlight[]` sorted by position with `kind: Text` on every entry (the analysis does not distinguish read from write sites). This is the single-file restriction of `references`: it never crosses file boundaries, so it answers from a stored snapshot without waiting for full-package analysis. Returns `null` when no resolvable binding is under the cursor.
- `textDocument/documentSymbol` — returns a flat `DocumentSymbol[]` list in source order. Ordinary top-level items contribute one entry; a recursive function or type group contributes one ordinary entry per member in member order. A type group is never one opaque symbol that hides its members. Each entry carries `name`, `kind` (see SymbolKind mapping below), `range` (the full item or recursive-member span), `selectionRange` (the name identifier's span), and no children. The response reads declaration headers directly from the overlay without requiring valid function bodies or a successful typecheck. When an incomplete declaration can be isolated, recovery omits it and retains subsequent complete declaration headers. This editor recovery does not make the incomplete module valid. Returns `null` when the source or module header cannot be recovered, and `[]` when the module header is available but no complete named declaration headers survive.
- `textDocument/foldingRange` — returns one `FoldingRange` per multi-line `{ … }` brace group, with `kind: "region"`. Single-line brace groups are omitted. Recovered (unbalanced) groups still produce a range using the recovered close position. The response depends on source structure, not a successful typecheck. Returns `null` when the source is not available.
- `textDocument/completion` — in an ordinary lexical context, returns a `CompletionList` with `isIncomplete: false` containing the identifiers in lexical scope that are eligible at the cursor. In a value position, the expected type can narrow this set. Each item carries `label` (the offered spelling), `kind` (`Function` / `Variable` / `Module` / `Keyword` / type-shaped kinds), `detail` (an available type or declaration signature, with the authenticated declaration kind and `pure` modifier where applicable), and Markdown documentation when a local `///` doc-comment or builtin surface doc is available. Shadowing is respected: when an inner binding shadows an outer one, only the inner binding appears. Optional detail and documentation are omitted when the selected declaration's identity or source version cannot be authenticated; the same spelling elsewhere does not supply metadata. Completed earlier module-level function and macro declarations, explicitly imported names in the requested namespace, and `import … as alias` qualified-import aliases are included. A nonrecursive function is absent from its own body, and current recursion-group members are not ordinary values. Fn value parameters, destructuring-pattern names, source-ordered neutral-block bindings, and `let`-bound locals are included when the cursor is inside the enclosing scope. In type positions such as after `:`, completion filters to type-shaped names (`_?[A-Z][a-z]*[0-9]*(?:_[a-z]+[0-9]*)*_*`): aliases, newtypes, imported type names, reflected types, and type parameters. Inside `rec type` it includes the declaration's nominal heads and named alias head; inside a bare type `rec` group it includes every member head, including later members. The same self/later heads are absent from an unmarked declaration or ordinary source-ordered position, and binder shadowing still wins. These legal recursive heads come from the parsed scope graph even before a typed snapshot exists. Inside a selective import list, completion offers declarations visible from the selected provider, filtered by the written `fn`, `type`, `lit`, `macro`, `op`, `op_macro`, or `op_var` kind. With no kind written, inserted candidates include their kind; with a kind, candidates replace the selector subject and preserve that kind. Duplicates follow the existing local binding and operator grammar collision checks. Qualified source-expression completion excludes macros and literal aliases; REPL declaration inspection retains qualified queries for both. Import-list entries carry their declaration signature and available provider documentation. A current declaration snapshot does not require a successful typecheck. The list is incomplete when a required provider snapshot or selected identity edge is unavailable. This semantic query does not supply the consumer's parse grammar. Returns `null` when the source is unavailable or a concrete file's URI/declaration identity is invalid.

  Closed contextual positions offer exactly the language-defined named choices that can still complete an accepted construct, across module, package, dependency, lock and signature files. Reserved, removed, duplicate, mutually exclusive and order-invalid choices are excluded. Comments, literals and declaration-name positions do not receive unrelated identifier suggestions. Grammar context selects the namespace and eligible operator spellings; language-name matching respects the type/value naming namespace. Qualified paths follow the explicitly selected module or nominal identity, not unrelated providers. The replacement range covers the complete started identifier or operator run. Responses retain every eligible match without a result-count cap.

  For a call with trailing blocks, the selected macro's public type constrains each prefix argument and each product-block expression. A thunk block's final expression has the thunk's result type. Each earlier expression statement has type `.`.

  Typing the final `>` of either forward UFCS operator (`.>` or `.>>`) requests callee suggestions. When the receiver has a known type, the list excludes values that cannot accept it in the selected call layer. A written argument group fixes the receiver's position in the product. Before the group is written, a function remains eligible if the receiver can be its whole input or can occupy its first or last position, as selected by the operator. Unresolved types preserve plausible choices. An unknown receiver retains the lexical list.

  Scalar configuration field keys describe their accepted source forms in
  completion detail and hover. A field in `naming { … }` has `String`,
  and Rust's `thread_safety` has `local | send_sync`. These are
  configuration value contracts, not inferred Kio types. Optional fields also
  describe their default. In a field-value position, completion offers its
  finite named choices, `()` when admitted, and any concrete default string.
  Authors supply arbitrary strings. Grouped values use the same
  suggestions. The target backend determines whether completion offers the
  `naming` block and which keys it offers inside the block. Configuration hover requires an
  authenticated, complete file parse. Unknown fields, comments and literal
  contents carry no field-key metadata.

  In a call, `f[T]` offers type arguments and `f(x)` offers value arguments.
  This distinction follows the written delimiters, including for a generic or
  unresolved callee. After a qualifier such as `f(Box.`, completion offers
  accessible value members.

  Value-name completion uses the expected type when the surrounding expression
  establishes one. In `f(x)`, the public type of `f` determines the expected
  argument type. In a generic call, the surrounding result and independently
  typed arguments can fix an omitted type argument. For example, if
  `first : [T] (T & T) -> T` and `a : A`, the second argument of
  `first(a, …)` expects `A`. A declared return type constrains the final expression of the
  body, and a concrete binding annotation constrains its initializer. Each
  candidate must be in scope and compatible with the type expected there,
  including any application groups already written after its name. Completing
  a generic callee also checks those arguments and the surrounding result
  against its public type. When the current source leaves compatibility
  undecided, the candidate stays available.
  For an operator operand, completion follows the selected implementation.
  A delayed operand expects the thunk’s result type. In a variadic fold,
  the seed and step can expect different operand types. For a sequence
  binding such as `let v <- source;`, the step function and the uses of
  `v` in its continuation can constrain `source`.
  A position without an expected type offers the values in lexical scope.
  A macro name requires an invocation. A bracket application can produce a
  residual function. When the call already has arguments or trailing blocks,
  choosing its head replaces the name and preserves those groups.

  At the head of a macro capture entry, completion offers bare type and
  value names admitted by the capture grammar. After a dotted qualifier, only
  value members are offered, as required by lexical capture paths.

  Within authenticated module `///` documentation, Kiodoc directive words and
  reference operands offer their own completions. Reference selectors come
  from the surrounding module and its explicit imports; `@type` offers only
  declarations with a bound value type. A selection replaces the whole
  operand, including an operator grammar. Current provider source and overlays
  determine qualified candidates and optional documentation; unavailable or
  ambiguous identities do not supply guessed metadata. Ordinary prose,
  escaped forms, inline code, Markdown links and overridden reference keys
  receive no reference suggestions. A valid `kio {@}` fence uses Kio completion
  in its surrounding-module harness, not the documented function's locals.
  Plain-text edits map back through the original `///` prefixes, indentation
  and line endings. Edits outside the fence body, additional edits and unsafe
  mappings are withheld; snippet candidates insert their plain spelling
  rather than expanding placeholders into documentation framing.
- `textDocument/formatting` — formats the entire document to the canonical style produced by `kio fmt`. The target document comes from the editor's in-memory overlay when open, otherwise from the latest analysis snapshot. A concrete absolute `file:` URI authenticates its decoded lexical path against the document's declared module path, never through workspace/package discovery. The document's written import grammars are parsed without reading provider modules or their overlays; non-file buffers likewise need no provider source context. Parse errors remain silent no-ops because the diagnostics channel already reports them. A relative, query-bearing, fragment-bearing, or otherwise invalid `file:` URI is not reinterpreted as an untitled workspace buffer and returns no formatting result. Returns a list of zero or one `TextEdit`s: an empty list when the text is already canonical or an ordinary parse error prevents formatting; one full-file replacement edit otherwise. The Kio-family file kind (`*.kio`, `*.pkg.kio`, `*.sig.kio`, `*.dep.kio`, or `*.lock.kio`) is inferred from the URI's filename; `untitled:` and other scheme-only URIs fall back to plain `.kio` treatment. Formatting options (`tabSize`, `insertSpaces`, etc.) are accepted but ignored — Kio's canonical style is non-configurable.
- `textDocument/semanticTokens/full` — returns a `SemanticTokens` object with a delta-encoded token array classifying every token in the document. Reads the editor overlay (if the document is open) or the latest analysis snapshot. Concrete absolute `file:` URIs retain the same path/declaration validation as other syntax-backed requests. AST-derived classification parses the document's written operator grammars without consulting provider sources or overlays, including for untitled buffers. A syntactically incomplete buffer retains lexical classification and roles established by successfully parsed source prefixes; an invalid `file:` identity returns `null` rather than being reinterpreted through the workspace. Returns `null` when no source text is available. Token classification combines lexical/parser roles with source-local binding ownership: keywords, comments, strings, numbers, operators, function definition names, macro call heads, type names (including the optional leading underscore), module path segments, nominal entry names and parameter binders are each classified from the source token stream. The `data` field is a flat array of `u32`s, five per token (`deltaLine, deltaStart, length, tokenType, tokenModifiers`), relative to the start of the previous token. Token type indices are fixed by the legend advertised at `initialize`; see the table below.
- `textDocument/prepareRename` — returns a `RangeWithPlaceholder` (the identifier span at the cursor and its text as the placeholder) when the cursor is on a renameable identifier. Returns `null` when the position is on whitespace, a literal, an intrinsic, a `host fn`, a qualified import alias, a fixed `mk` or `get` member role, a bridge glob, or any other non-renameable position — the editor disables the rename popup for those positions. For a placeholder-lambda or numbered-binding family, the intro stem or an owned numbered reference prepares only the stem portion (`x` in `.x.` or `x2`). Requires a recent analysis snapshot; returns `null` when none is available.
- `textDocument/rename` — renames the identifier at the cursor to `newName` across the entire package. Returns a `WorkspaceEdit` on success. For editor-facing requests, the edit uses versioned `documentChanges` so open-document edits are tied to the analysis snapshot's document versions; clients can reject the edit if the buffer has moved on. Renaming a nominal type includes its written type occurrences, including explicit call type arguments; same-spelled lexical type parameters retain their separate identities. Within a mutually recursive function group, renaming a member's type parameter updates the corresponding parameter at the same type-parameter position in every member, including each parameter's own uses. A conflict in any member rejects the whole edit. Definition and reference requests still follow the individual binding. A placeholder-family rename changes the intro stem and exactly its owned references, preserving each numeric index: renaming `x` to `arg` changes `.x.` / `x2` to `.arg.` / `arg2`. Nested owners, shadowed references, and qualified paths stay unchanged. The new stem must be valid and end in a letter; a rename that changes ownership or arity is refused. Returns a JSON-RPC error (`RequestFailed`, code `−32803`) when: (1) the cursor is not on a renameable identifier; (2) `newName` is not a valid spelling for the resolved binder's namespace — type binders require `_?[A-Z][a-z]*[0-9]*(?:_[a-z]+[0-9]*)*_*`, value binders require `_?[a-z]+[0-9]*(?:_[a-z]+[0-9]*)*_*`, and reserved or letterless spellings remain invalid; (3) `newName` would shadow or collide with an existing binding at any reference site (conservative conflict check — refuses rather than silently altering semantics). The fixed `mk` and `get` member roles are not renameable. **Scope:** cross-file within the current package; package-external rename is not attempted. `pub op` bindings are refused because renaming a `pub op` affects parser behavior in all importers. Doc comments that mention the old name by hand are not rewritten — the user fixes those manually. Returns `null` when no analysis snapshot is available.
- `textDocument/inlayHint` — returns range-filtered `InlayHint[]` entries from the latest typed snapshot. Unannotated `let` binders get a type hint at the binder-name end (`: <type>` in canonical type syntax). Calls with inferred type arguments get a type-argument hint at the callee end (`[T0][T1]…`, with one type per bracket in canonical syntax). The provider does not resolve hints lazily; `resolveProvider` is `false`. Returns `null` when no analysis snapshot or source text is available.
- `textDocument/signatureHelp` — when the cursor is inside a direct-path call, returns a `SignatureHelp` whose signature label is rendered from the resolved top-level Kio `fn` or host `fn` declaration. Ordinary calls highlight value arguments only: written or inferred type-argument slots do not increment `activeParameter`; a cursor inside a type-argument slot reports the current value slot. Trailing-block calls use the current-header region display described above. A blockless macro call, including one written with UFCS, shows the macro’s public type and documentation. A subsequent call on a function returned by that macro has a complex callee and returns `null`. Returns `null` for other unsupported callee shapes (locals, newtype constructors, operators, complex callee expressions), when the required current metadata/source is unavailable, or when a concrete file's syntax context is invalid.
- `textDocument/codeAction` — returns quick-fix `CodeAction`s for diagnostics. Eager actions materialize directly from `Diagnostic.data.fixes` and carry their `WorkspaceEdit` in the response, including when a concrete file URI or path/declaration context is invalid because those edits are already self-contained in the diagnostic. Recursive-data fixes are compiler-produced from the resolved declaration/SCC graph, never inferred from diagnostic prose. A provably valid missing singleton offers a `rec` insertion; a redundant singleton offers “Remove unnecessary `rec`”; and a safely transformable mutual or malformed group offers “Fix recursive type groups.” A fix preserves declaration text, docs, comments, visibility, and stable order, is reparsed and rechecked before publication, and is withheld during recovery, overlapping/ambiguous edits, unsafe moves, or any case where it cannot prove a valid result. The group action may wrap one genuine missing SCC, split independent SCCs, unwrap/topologically order an acyclic group, move acyclic helpers outside, or rewrite a singleton component to its modifier form. It never nominally wraps an alias-only cycle. Lazy actions carry enough `CodeAction.data` to be resolved by `codeAction/resolve`; these include auto-imports for unresolved names visible from another module in the current package. When no such import is available, an unqualified call with only value arguments can offer to create a missing function. The callee must be a valid value name with no conflicting binding or later declaration. Both actions require the diagnostic to identify the same source text and name at the reported range. Context-dependent lazy actions are omitted when the file syntax context cannot be authenticated. Auto-import is a client-driven edit oracle, not a resolution rule: accepting the action inserts an explicit import in the current file (qualified `import path as alias;` plus a use-site rewrite, or selective `import path {fn name}` when a declaration or import already binds the alias and the selected name is free). Adding declarations elsewhere may change the suggestion list, but it never changes how existing source resolves unless the user applies the edit.
- When members of a recursive function group use different type parameter names, a Quick Fix can align the later members with the first. Match parameters by position and change only their declarations and bound uses. Preserve nominal member paths. Withhold the edit for differing arities, ambiguous bindings, capture or a failed recheck. This is a choice for the author and is excluded from Fix All.
- Missing term-recursive call markers carry compiler-produced insertion candidates for `recur`, `recur(poly)`, `recur(cont)`, `recur(poly, cont)`, `recur(escape)`, and `recur(poly, escape)`. The existing source/version authentication and edited-document recheck select valid actions; these candidates are non-preferred and do not grant recursive binding or guess a declaration's loop capability. A candidate that merely exposes a new error is withheld.
- An ordinary name misspelled in a selective import carries the compiler's uniquely nearest visible name as a token-local fix. Equally near alternatives retain prose guidance without selecting an edit. Comments and other import selections retain their source text. The current provider must still authorize the exact import fix; the current-source recheck withholds an action that introduces a collision or exposes another error.
- Unbound value/type names carry replacement fixes only for a uniquely nearest in-scope spelling. A misspelled qualifier head replaces only its identifier, preserving the remaining member path. These typo fixes must still match the current compiler candidate set; an equally near or nearer provider name retracts an old edit even if that edit would typecheck. Lazy auto-import and add-stub actions remain separate explicit choices.
- An unknown ordinary import-module path can carry a fix for its uniquely nearest module path. Equal-length segment lists replace only changed identifier tokens, preserving separators and comments. A correction that changes the segment count replaces the whole path only when its written segments have no intervening whitespace or comments. Ties, protected names, and unauthenticated spans retain prose guidance without an edit. The current module set must still authorize the exact fix, and the edited program must pass the same current-source recheck.
- Missing or redundant `poly`, `cont`, and `escape` annotations on marked recursive calls offer token-local repairs that preserve intervening comments and whitespace. A combined annotation repair is offered when changing one annotation alone would expose another annotation error; canonical combined modes omit `cont` when `escape` entails it. These actions use the same source/version authentication and edited-document recheck; they do not choose a loop capability or relax recursive-call checking.
- `codeAction/resolve` — fills in the edit for lazy quick fixes. Auto-import resolution checks the consumer source, the selected provider's visible export and its import dependencies under the overlay or disk view. The server withholds an edit that would introduce a duplicate binding or an import cycle. When those checks pass, it emits the import edit and, when using a qualified alias, the use-site rewrite. A stale auto-import action returns without an edit. Function creation rechecks the call site and inserts a private `pure fn name(_arg0: ., ...) { () }` before the enclosing declaration, leaving the caller’s documentation with the caller. The action identifies the types as placeholders. The user supplies the intended signature and body.
- `textDocument/codeAction` also offers **Convert nested calls to UFCS** as an optional `refactor.rewrite` action without diagnostics. A caret selects the maximal unambiguous spine of at least two ordinary path calls to the same resolved callable; an exact expression selection selects that spine within the expression. There is no fixed chain-length limit. Each edge uses `.>` or `.>>` only when receiver insertion from the callable's public type reconstructs the original ordered type and value arguments. Explicit type arguments, call stages, operand evaluation, and retained expression text are preserved. Both continuing boundary arguments are ambiguous; an explicitly selected inner branch may be converted independently. Computed callees, explicit nested application stages, recursive markers, macro calls, and existing UFCS are not chain links. Comments within retained expressions and grouping move with that text; ambiguous delimiter-gap comments withhold the action. Missing or inconsistent type/binder evidence, source recovery, and stale document or provider snapshots also withhold it. The eager edit targets one currently open document with its version, obeys `context.only`, and is not a diagnostic fix or `source.fixAll` member. It neither adds a lint nor changes formatting or language semantics.

  **Token-type legend.** The legend positions (by index) are:

  | Index | Type name        | Kio tokens classified here                                        |
  |-------|------------------|-------------------------------------------------------------------|
  |  0    | `namespace`      | Module path segments (`mod a/b;`, `import a/b {…}`)          |
  |  1    | `type`           | Type-definition names (`type { Box: T; }`, `type List = T;`)               |
  |  2    | `typeParameter`  | Reserved for type-parameter binders (currently mapped to `parameter`) |
  |  3    | `parameter`      | Value-parameter binders (`x` in `fn f(x: T)`) and type-parameter binders (`[A]`) |
  |  4    | `variable`       | Plain identifier references (uses of let-bound and other names)   |
  |  5    | `function`       | Function definition names and ordinary call-site callee names |
  |  6    | `enumMember`     | Reserved for enum members            |
  |  7    | `keyword`        | Keywords (`fn`, `let`, `mod`, …) and boolean literals  |
  |  8    | `comment`        | Line comments                                                     |
  |  9    | `string`         | String literals                                                   |
  | 10    | `number`         | Numeric literals                                                  |
  | 11    | `operator`       | Operators (both builtin and user-defined)                         |
  | 12    | `macro`          | Macro declarations, import selections and resolved direct call heads |

  **Macro classification.** The LSP, official desktop and browser highlighters,
  terminal REPL and Kiodoc refine known macro bindings to `macro`. Classification
  follows the actual assembled scope, source order, explicit selectors, aliases,
  local shadowing and numbered placeholder ownership. Transparent grouping does
  not change a direct head's owner. Incomplete input retains only roles justified
  by its valid prefix; provider discovery never decides parse grammar.
  Standalone TextMate and Tree-sitter consumers may conservatively classify a
  call head as a generic function when binding-aware refinement is unavailable.
  Macro is a more specific callable highlighting category, without implying a
  first-class runtime function or a language subtype.

  **Token-modifier legend.** The modifier bit positions are:

  | Bit | Modifier name    | Applied to                                                        |
  |-----|------------------|-------------------------------------------------------------------|
  | 0   | `declaration`    | The definition site of a binding (fn names, type names, label names, parameter binders) |
  | 1   | `defaultLibrary` | Reserved for host-provided items                                  |
  | 2   | `readonly`       | All Kio binders (every binding in Kio is immutable; applied to function names, type names, and parameter binders) |
  | 3   | `documentation`  | Documentation-comment prose and its structured lexical contents |

  Within lexer-authenticated `///` comments, prose remains `comment`, Kiodoc
  reference operands and Markdown links use `variable`, and directive words,
  headings, structural markers and fence attributes use `keyword`. Emphasis
  retains the `comment` category; display highlighters can distinguish strong
  and emphasized spans. All carry `documentation`.
  Compiler-derived highlighting applies the ordinary Kio token classifier to
  `kio` fence bodies, including module and expression fragments, without
  recursively expanding documentation inside the example. Other fenced bodies
  use `string`. Highlighting does not validate a snippet's harness attributes
  or change its eligibility for checking or completion.
  These roles describe the written form, not successful name resolution.
  Literal inline code, escaped delimiters, and ordinary Markdown link
  destinations do not acquire Kiodoc reference roles. Source positions retain
  the original comment prefixes and use the same UTF-16 coordinates as other
  semantic tokens. Unsaved edits determine the current fence boundaries.
  TextMate conservatively retains neutral documentation coloring after an
  ambiguous unfinished hidden fence. TextMate and standalone Tree-sitter
  recognize same-line inline-code pairs, and retain neutral documentation
  coloring for the rest of a contiguous doc run after an unmatched inline-code
  opener, including text after a later-line closer. Compiler-derived
  classification and Kiodoc completion use the complete source and actual
  closing delimiters.
  TextMate emphasis and strong styling require a same-line closer; multiline
  emphasis remains ordinary documentation without suppressing Kiodoc operands.
  TextMate applies the ordinary Kio grammar independently to each physical
  example line; it does not carry multiline Kio lexeme or syntactic context
  between those lines. An unfinished lexeme cannot consume the closing doc
  fence or the following program. Standalone Tree-sitter queries expose Kio
  bodies as documented code; the VS Code consumer applies its existing Kio
  classifier separately to each authenticated fence body.

  Structural punctuation (`( ) { } [ ] , ;`) and slot tokens (`_`) are covered by the grammar-level highlighter rather than emitted as semantic tokens. Placeholder-lambda and numbered-binding stems use the ordinary parameter category; their numbered references use the identifier category. The stem introduces a family, so it has no individual member's type or reference set. `#` is an ordinary operator character. Contextual keyword roles come from the parser rather than a flat word list. A line-local regex highlighter may leave a genuinely later-line-dependent role unclassified; compiler-derived highlighting uses the complete source context.

**SymbolKind mapping.** The mapping from Kio item variants to LSP `SymbolKind` values is:

| Kio item  | LSP `SymbolKind`  | Rationale                                                 |
|-----------|-------------------|-----------------------------------------------------------|
| `fn`      | `Function` (12)   | Direct equivalent.                                        |
| `type`    | `Interface` (11)  | A type alias is an abstract shape, not a value.           |
| `lit` | `Constant` (14)   | A named literal is value-like at use sites.               |
| nominal entry | `Struct` (23) | A nominal wrapper with constructor and projector. |
| `equiv`   | `Operator` (25)   | An equivalence claim; no closer LSP analogue.             |
| `macro` | `Function` (12) | It introduces a compile-time callable.                         |
| `op`      | `Operator` (25)   | Direct equivalent.                                        |

Compact declarations contribute each nominal entry as a `Struct`; a named compact alias is an `Interface`.

Other requests return an LSP `MethodNotFound` error so the client can recover.

**Package discovery.** The nearest ancestor directory with a
`*.pkg.kio` file is the package root. Typed analysis uses the
[package's modules](package.md#module-name-rules). Outside packages
the server can analyse a file on its own without resolving ordinary
imports. File-backed formatting, hover and semantic classification
use the file-path and declaration rules above.

### Diagnostic mapping

An error or source warning carries the original message and its source span converted to an LSP `Range`. The server sets `source` to `"kio"`, `severity` to `Error` or `Warning`, and `code` to the same string keyword the CLI prints. For example, an undetermined literal carrier has code `"literal-type-needed"`. An unused import has code `"unused-import"`. When the client supports code descriptions, `codeDescription.href` links to the corresponding article for the installed compiler release. Command exit statuses and JSON-RPC errors retain their own numeric conventions.

Secondary labels use standard `relatedInformation`, without a protocol
extension. A same-file label uses the primary URI and line index; a
file-qualified label uses that exact file's URI and source index. If the exact
source, URI, or range is unavailable, only that related entry is omitted. Its
span is never clamped into or reassigned to the primary document.

Help and notes are preserved in `data`. Structured fixes use `data.fixes[]`,
each with `title`, `applicability` (`machineApplicable` or `maybeIncorrect`),
and same-file text edits. A compiler-validated recursive-scope fix also carries
`followOnReanalysisOutside`: the exact source range whose semantics the edit
may change. Its action remains available when rechecking exposes a different
first error only if that error's unchanged source span maps wholly outside this
range. Unresolved-name diagnostics additionally carry `data.unresolvedName`
for lazy code actions.

Literal diagnostics distinguish an unresolved carrier from category or range
mismatch. If concrete local inference cannot determine a carrier, the error
requests an explicit literal annotation. It does not choose a visible
role-bearing declaration. Concrete
expected types and explicit annotations still obey lexical category admission.

A point-free exponent, including `42e0`, `42E+3` or `42e-0`, is a lexical
error explaining that integer exponent notation is not admitted. If a float
was intended, a native fix inserts `.0` immediately before the written
`e`/`E`. A corresponding spelling repair is offered when an integer literal
such as `42` is explicitly or contextually required to have a float role.
These maybe-incorrect actions preserve the sign, digits,
separators, exponent, annotation and comments. A valid intended integer is not
rewritten merely because a floating-role type is visible. For literal aliases,
diagnostics relate the authenticated definition and use. An alias-use repair
replaces the complete use's name with the definition's literal spelling with
`.0` inserted, preserving its annotation and surrounding trivia. It does
not modify the shared definition or provider, so other integer uses remain
unchanged. A numeric-token offset is never applied inside an alias name. Published fixes
remain tied to current source and providers and are checked after application.
These repairs do not establish host representability or add numeric range
validation.

An analysis pass may publish several independent diagnostics from one coherent
snapshot. Cascades from a failed prerequisite are suppressed; independent
errors have no promised cross-category selection order. On a clean full-package
typed snapshot, unused `let` and value-parameter binders not starting with `_`
publish `Warning` diagnostics with underscore-prefix fixes. Local
`let` warnings may also carry a maybe-incorrect remove-let fix.

Each `publishDiagnostics` notification's `version` is the overlay version
analysed, allowing clients to correlate diagnostics with their document state.
LSP replaces published diagnostics wholesale per URI: a URI whose prior
diagnostics have cleared receives an empty diagnostic list.

**Recursive-data diagnostics.** A missing singleton marker reports `` recursive data declaration requires `rec` `` on the recursive reference, relates the declaration head, and names the complete required spelling; diagnostic lookup does not bind the invalid reference for navigation or rename. A redundant singleton marker reports `` this `rec` marker is unnecessary `` on the keyword. A later ordinary declaration reports that it is declared later and relates that declaration's head. Bare type-group diagnostics distinguish no cycle, multiple independent components or helpers, one-member/group-modifier misuse, wrong-kind members, and an alias-only component with no nominal boundary. Exact category assignment follows [`exit-codes.md`](exit-codes.md). Recursive-scope compile errors follow the compiler's ordinary deterministic first-error flow: when one document has independent group and singleton defects, applying the currently published repair and reanalysing may expose the next repair. `source.fixAll` combines only the diagnostics in its current coherent snapshot; it does not speculate about errors hidden behind a failed prerequisite. Once a complete edited document forms a valid singleton or group, publication for that exact document version retracts all stale recursive-scope diagnostics.

**Unused declarations and imports.** The checker follows resolved references from
public declarations, host contracts and `equiv` bodies. For private declarations,
it reports unreachable ordinary functions and type aliases outside recursive groups.
For scoped-public declarations, it checks every kind, including recursive group
members and each nominal constructor and projector under its effective visibility. A cycle of references within an unreachable
group leaves every declaration in that group unreachable. Both the CLI and the language server use the
same package analysis.

An import is used when a resolved source construct refers through that exact binding, including types, operators, qualified aliases, compile-time helpers, and implicit role selections. References in an otherwise unused declaration still count. Same-spelled local binders and ordinary comments do not count. Repeated intrinsic or compile-time block imports form one enabling set: a use keeps each occurrence of that block import; without a use, each occurrence is unused.

Selective-import warnings cover the unused selection; “Remove unused import” removes it and an adjacent semicolon, or the whole statement when it is the only selection. Other unused imports receive whole-statement removals. Private-declaration warnings cover the source name. “Remove transitively unused private function/type” removes only that declaration and its attached documentation, preserving unrelated comments. Removal is withheld when another surviving declaration still refers to it or source ownership cannot be preserved. Every removal action authenticates the exact compiler-produced edits against the current snapshot and fully rechecks the edited package. A successful removal may expose new unused warnings; it never removes additional declarations on that basis.

Unused-code warnings describe references from package code. A declaration used only in a documentation link, embedding directive or checked example still receives the applicable unused warning. If a surviving local documentation link resolves to the warned declaration or import, the warning points to the first such link in source path and position order. The CLI shows its source location and the editor exposes it as related information. `kio doc check` validates references and examples separately. Before offering an import or declaration removal, the editor also checks that the edit preserves surviving documentation references and checked examples in the edited module. Documentation attached to a removed declaration is removed with it.

**Position encoding.** UTF-16 only, the LSP default for `Position.character`.

**Exit codes.**

- `0` — clean shutdown (the client sent `shutdown` then `exit`).
- `1` (internal-error category) — the server hit an unrecoverable error before or during the handshake (cannot read stdin, malformed initial message, etc.). Analysis errors do *not* exit non-zero; they flow through `publishDiagnostics`.
- `2` (usage category) — `kio lsp` was invoked with positional arguments or an unknown flag.

**VS Code integration.** The Kio extension starts `kio lsp` in local and remote
Node extension hosts, including browser-based Codespaces with a remote Node
host. A browser-only extension host supplies highlighting and identifies that
mode without a missing-compiler notification. Executable selection uses a
nonempty `kio.server.path`, then nonempty `KIO_BIN`, then `kio` on `PATH`;
an invalid explicit selection is reported rather than replaced with a fallback.

Language status distinguishes startup, a connected server, automatic recovery,
and unavailable language services. Compiler probing and server initialization
are bounded. Unexpected exits after successful initialization receive bounded
automatic recovery; a failed initialization or exhausted recovery budget leaves
an actionable notification and a manual retry. **Kio: Restart Language Server**
re-resolves the current configuration, and a `kio.server.path` change requests
a controlled restart. **Kio: Show Language Server Output** opens lifecycle and
failure details. Repeated failures in one recovery episode do not repeat the
same notification. Ordinary source diagnostics, expected request rejection, and
compiler version differences do not make language services unavailable; an
unexpected protocol/request failure can instead mark the connected status as
unhealthy. Protocol tracing remains opt-in through `kio.trace.server`.

On an actual startup, communication or protocol failure, detected differences
between the selected compiler version and installed extension version may be
reported as a possible cause. The original failure and recovery actions remain
available; version differences alone do not diagnose incompatibility. Version
detection uses initialization `serverInfo.version` when available, otherwise a
bounded `--version` probe of the exact selected executable in the extension
host. Unsupported, failed or unrecognized version probes add no failure.

A connected released extension `0.M.x` with released compiler `0.N.x`, where
`M >= N + 2`, receives a dismissible advisory once per version pair in an
extension-host session. Connection and source diagnostics continue normally.
Only plain numeric `major.minor.patch` releases participate in comparisons;
prerelease, development and unrecognized strings establish no version skew
policy. The comparison uses the installed extension, without checking online
for a newer release. Guidance offers compiler installation instructions,
compiler-path settings and output, or selecting a matching extension through
VS Code **Install Another Version** and disabling that extension's **Auto
Update**. The extension neither installs nor switches versions automatically.

## `kio repl [<selector>...]`

Use [`--linger`](#saved-file-sessions) to share saved-file analysis with
other prompts and checks. Each prompt keeps its own scratch module,
inspection scope and query state.

The prompt checks and simplifies Kio expressions without running a host.
Loading or refreshing a module checks the directory snapshot through parsing,
operator folding, surface lowering, name resolution and Lowered typechecking.
Expression queries additionally substitute the recorded completions and
validate the resulting Prime artifact. Normalization uses the host-independent
reduction relation.

Without a selector, the initial scope is an empty scratch module. The terminal
shows `kio>` in scratch. While inspecting a saved module it also shows the
module path above that prompt.

`kio repl` accepts an optional positional `<selector>...` list to load specific modules at startup instead; each selector matches a module by its module path (`op/main`), by the filename of its `.kio` file (with or without the `.kio` extension), or by the file's stem. A selector that matches nothing aborts startup with a usage error. The last selected module supplies the current scope.

At a package root, the REPL uses the [package's modules](package.md#module-name-rules).
Without a package file the REPL can also load a tree of loose modules
relative to the current directory.

**Input.** A leading `:` selects a command even when the module has a
prefix operator with that spelling. Use `:normalize` or `:t` to submit such
an expression. Otherwise the prompt accepts one import, declaration, complete
`let` statement or query at a time. This includes literal declarations such
as `lit fee = 3;`. A named `let` entered at the prompt
persists in the current module for this session. Its final semicolon is optional, including for a
pattern binding. Enter submits complete input. Ctrl+J and Shift+Enter
insert a newline without submitting, provided the terminal distinguishes
the keystroke from Enter.

**Feedback before Enter.** The interactive prompt can show the type of
a complete expression or a short diagnostic while the user is typing.
An unfinished call can already contain a spelling error if none of the
roles still available to a name permits its spelling.
The prompt can underline the offending token. An open delimiter alone
requests continuation when the user presses Enter.
A preview uses the current session scope. It cannot submit the input,
modify the session or evaluate the expression. Editing the input or
changing scope invalidates the displayed result. Submission still
checks the expression against the program selected for that request.

A pattern such as `let .(a, b) = pair;` introduces
both names in one declaration. Within one expression, uses of either name
share the result of the initializer. A block-local binding has its ordinary
lexical scope.
A call such as `let(())` remains an expression.

**Prompt definitions.** Scratch and each module entered from a file retain
their own prompt definitions and imports until reset or exit. A prompt
definition may use the current module's private names and operators. It
cannot override a binding from the file or change the meaning of saved code.
Other modules cannot see these additions. An explicit import of scratch
makes its definitions available in the importing prompt.

A replacement is checked together with the other
definitions, ordered by their dependencies. Later helpers are available to a
revised definition. A recursive declaration group remains a unit. A cycle
between separate declarations, a partial replacement of a group or a failed
check rejects the proposed input and preserves the prior definitions.
Queries use the current scope, including aliases and selected imports.
Declaration commands also accept a qualified path such as `a/b.name`.

**Prompt grammar — expression vs. name/path.** The expression category uses the same grammar as module code: a value path is a local or imported name, and `m.f` reaches an item through a module alias. A slash-qualified FQN such as `a/b.item` is not a value path; source expressions import the item selectively or import `a/b` under an alias first. In an expression position, `/` has only its explicitly imported operator meaning, so `a / b.item` remains an operator expression when that binding is in scope. The REPL separately recognizes `a/b.item` as a name/FQN argument, and a bare module path as a loaded-module reference. Module references otherwise occur only in path-taking command arguments (`:ls a/b/c`) and `import` clauses.

**Command input categories.** `:t` and `:pure` deliberately accept either a name/FQN or an expression as two distinct categories. A spelling that resolves as a declared name or exact item FQN, or names a loaded module, stays in the name category. Otherwise, a path-shaped bare-name token sequence is tried as an expression in the current module's grammar: this admits an alias-qualified value path such as `value.item`, and admits a slash-operator expression with either a bare or dotted right operand when `/` is in scope, without making an FQN part of the Kio expression grammar. A successful expression parse commits that category, including when typechecking then reports an expression diagnostic; if that parse also fails, the name-resolution diagnostic wins. Other expression shapes are type-checked directly. `:normalize` takes only an expression. `:signature`, `:source`, `:view`, `:doc`, `:which`, and `:refs` take a name or fully-qualified item path. `:doc` also accepts a loaded module path or an imported module alias. `:enter` takes a saved module path. `:ls` takes an optional module path or imported module alias. `:undef` takes the name of a prompt definition in the current module.

**Fallible sibling-command correction.** On a mismatch, a single-category command offers the same correction in a fixed order: (1) run the argument in the command's own category; (2) only if that *fails*, and (3) only if the argument *syntactically looks like the other category* — a name-only argument that is a compound expression (`:signature 1 + 2`), or an expression-only argument that is a slash-qualified FQN (`:normalize a/b.item`) — append a one-line suggestion of the sibling view. The shape test is a cheap syntactic guess that only gates the hint: it never overrides a command that succeeds, and the REPL never silently re-dispatches. Because `:t` and `:pure` accept both categories, neither a name/FQN nor an expression is a mode mismatch for them.

An input may span multiple lines. An unclosed parenthesis, brace, square bracket, or unterminated string makes the input *incomplete*: the prompt shows the `...` continuation indicator and gathers lines until every structural delimiter is closed and every literal terminated. Bare and marked collection frames and native forall binders share square-bracket balancing, independent of imported bindings; `[` and `[* value` therefore continue just as `.[A` does. Brackets inside strings and comments do not participate. Input the lexer rejects outright is submitted so the parser can report the error. Piped transcripts use the same gathering and join continuation lines into one input.

- `:enter <module-path>` enters a saved module and loads its local import closure. A missing module or failed check leaves the session unchanged. When entering from scratch with definitions available, suggest a usable alias for `import __scratch__ as s;` unless scratch is already imported. This spelling is confined to the REPL. Reject conflicting aliases even when unused.
- `:leave` returns directly to scratch. Reentering a module restores its prompt definitions and imports against the current checked files.
- `:undef <name>` removes the prompt declaration containing the name in the current module. If this would remove other names from the same declaration or break dependent declarations, list them and leave the declaration intact. `:undef -r <name>` removes the entire declaration and its transitive dependants. Neither form removes prerequisites solely because the removed declaration used them.
- `:signature <name>` — print a named item's declaration header: the declaration line with no body, the same artifact Kiodoc's `` [`@signature term`] `` directive embeds. Resolves any named declaration — `fn`, `op`, `type`, `lit`.
- `:source <name>` — print the canonical (`kio fmt`) form of a named item — the declaration with its body — prefixed by the contiguous run of `//` and `///` comment lines immediately above the declaration on disk. The run stops at the first blank line above the comment block (or at the previous declaration's end).
- `:view <name>` opens the [terminal viewer](#kio-view) at the declaration in its original source. It uses the prompt's checked version, including definitions entered at the prompt. After a failed reload the viewer still shows the last version that checked. It stays on that version until closed. Press `q` to return to the same prompt. Outside an interactive terminal it prints the numbered source once.
- `:t <name-or-expression>` — print the synthesized type. A name on its own reports a function's type. A name denoting a nominal type or type alias is a kind-aware error: a type-level name binds no value (use `:signature` for its declaration header). A `lit` alias has no standalone type; `:t name` tells the user to ask about an annotated expression such as `name[Type]`. A *module path* (`a/b`) is not a value either; the error points at `:ls a/b`, which lists the module's items. A resolvable name, item FQN, or loaded module path uses this name branch. Otherwise, a path-shaped spelling falls through to the expression branch when the current module grammar parses it, including an alias-qualified path such as `value.item` and an imported `/` expression with a bare or dotted right operand; if parsing also fails, `:t` reports the name-resolution failure. Any other expression — a literal, an application, an operator expression — is type-checked and its synthesized type is printed. A compound argument that is neither a name nor a parseable expression gives the same kind-classified invalid-input guidance and syntax explanation a bare line gives.
- `:pure <name-or-expression>` — print `pure` or `impure` using the compiler's function-purity contract, without evaluating the value. On the name/FQN branch, an ordinary `pure fn` is pure; an unmarked `fn` or any `host fn` is impure. A declaration that is not an executable value binding receives a kind-aware diagnostic. On the expression branch, `pure` means that the same expression is admitted in an ordinary `pure fn` body; if it is admitted only in an unrestricted function body, the result is `impure`, while an expression rejected in both contexts reports its syntax, type, package, or no-current-module diagnostic. The pure context applies through nested lambda bodies, so merely constructing a lambda whose body refers to an impure value is reported as impure. Resolution and category commitment are identical to `:t`: exact declaration names and FQNs use declaration metadata, while calls and module-alias-qualified value paths use ordinary Kio expression resolution.
- `:normalize <expression>` — print the expression's **residual normal form**: the value left after applying every reduction the host-independent partial evaluator admits — β-reduction, `let`-unfolding, `fn`-call inlining, intrinsic reduction over expanded macro code, the same reduction relation `equiv`-discharge uses ([`formal/equiv.md`](formal/equiv.md)). An executed structural-recursion Totality fault is reported in the Totality category rather than printed as a residual normal form. Closed pure expressions collapse to ground values (`()`, `42`, `"hi"`, a closure); host items remain as opaque atoms; applications that can't be reduced print as `callee(arg, …)`. An opaque callee's unreduced type applications retain bracketed stages, as in `callee[T](arg)[U]`, in their original order. A residual closure prints as an informational marker such as `<closure provider.wrap(x)(y)>`; an anonymous closure also names its source span and, when present, its enclosing item. The marker is not Kio syntax and deliberately omits the body and captured values, so matching closure markers do not establish equivalence. When an inlined dependency leaves a newtype constructor or projector in a non-closure residual that the current module's scope cannot identify unambiguously, the result begins with the minimum ordinary qualified `import <module> as <alias>;` clauses needed to distinguish those exact declarations, followed by a blank line and the residual expression. These clauses provide identity context for the displayed result; they do not mutate the REPL scope or assert that the output is a standalone program that would type-check if pasted elsewhere. In particular, the residual may still refer to private declarations or depend on surrounding type context. No clause is added when the current scope already supplies an unshadowed spelling. Accepts a single name too, forcing reduction where a name typed on its own would otherwise take the kind-aware shortcut below.
- `:doc <name-or-module>` — render a name's `///` doc-comment plus its signature, through the same Kiodoc rewriter `kio doc build` uses (`` [`@signature term`] `` / `` [`@source term`] `` / `` [`@type term`] `` directives expand, `` [`name`] `` references render as code spans). A name with no doc-comment shows the signature alone. When the argument is a loaded module's path, renders the module's summary instead: its leading `///` doc-comment (when present) plus a one-line count of declared items and `import`-clause imports.
- `:ls [-v] [<module-path>]` lists a saved module or an imported alias without changing scope. Without an argument it lists the current module, including scratch. By default each item renders as its keyword + name (`fn view`); `-v` renders each through its full signature (`fn view[S][A](…) -> A`), the form an `op` already shows. Compact declarations contribute their named owner, when present, followed by each declared nominal entry as `type Name` in source order. Verbose output retains the complete compact declaration once. A terse listing that elided a signature appends a dim trailer advertising `-v`.
- `:mods` — list loaded modules in load order. The current module is marked `*`; an implicitly-loaded module shows the explicit module that pulled it in (`x/dep (via x/a/b)`).
- `:packages [<package-name>]` — a read-only view of the directory tree's `*.pkg.kio` package files, the package counterpart to `:mods`. Packages depend on modules, not the reverse, and a package file is optional, so this command never touches the loaded-module set. With no argument, lists every `*.pkg.kio` file under the directory root by its package name (the `.pkg.kio` stem) and the relative directory it lives in. With a package name, parses that package file and renders its contract: the package name and the `bridge { … }` glob list selecting the modules whose `pub` items form the host contract surface.
- `:scope [-v]` — list everything in the current module's scope: declared items (`fn` / `type` / `lit` / `op` / `equiv`), names brought in by `import` clauses grouped by source module, module-local operator bindings, module aliases bound by `import … as …;`, and whether `import __intrinsics__;` is in scope. `-v` renders the declared items through their full signatures, the same flag `:ls` honors; a terse listing that elided a signature appends the same `-v` trailer. Label imports by origin (file or REPL). Show unavailable scratch definitions and how to repair them.
- `:which <name>` — report which loaded module declares a name, as a fully-qualified path. Includes private (non-`pub`) declarations.
- `:refs <name>` — list every reference to a name across the loaded modules (call sites, type-position uses, `import`-clause names), each as `module-path:line:col  in <kind> <name>` where `<kind> <name>` is the enclosing top-level item's spelling (`in fn foo`, `in op _ + _`, `in equiv e`, `in type A`). A reference inside a compact nominal entry is labeled with that entry's type name. A reference outside every item — an `import` clause's name, the `mod ...;` header — is labeled `in module <module/path>`.
- `:help` — list the commands.
- `:reset` clears all prompt definitions and imports and returns to scratch. It keeps the history file.
- `:quit` — leave the REPL. End-of-input (Ctrl-D) is equivalent.

**Bare input.** A prompt binding entered by name displays its type and normal form. Other input that is neither a command nor a declaration, import or binding is classified into the kinds it matches — an input can match more than one (a bare identifier is both a *name* and an *expression*): **name** (lexes as an identifier, operator, dotted path, fully-qualified `mod/path.item`, or module path — name-*kind* even if it does not resolve), **expression** (parses as a Kio expression in the current module's scope), and **module path** (a `/`-joined path or a single identifier naming a loaded module). A mixed `mod/path.item` spelling is a name, not a direct expression FQN; it also matches the expression category only when the current module explicitly imports `/` as an operator and the same tokens form a valid operator expression. The classification drives both the default action and a footer:

1. **`:doc`** — the default action for a bare name (a single identifier, a module-qualified item path `a/b.f`, an operator symbol, a parenthesized operator, or a loaded module's path `a/b`). The doc-comment + signature renders, or — for a module — the module summary. Resolution failures inside `:doc` print `:doc`'s own diagnostic.
2. **The expression views** — the default action for input that parses as a Kio expression (a literal, an application, an operator expression). The synthesized type prints first (the `:t` view, rendered `expr : Type`), then the residual normal form (the `:normalize` view): expressions that touch host items commonly stay stuck as residual trees, and the type line is the reliable summary when they do. Type-check failures print the expression query's own diagnostic.

After the default action, a dim footer lists every command applicable to the matched kind(s), deduped across kinds — `(also: …)` — so the user discovers the other views of the same input. The footer presents each command under its full spelling (`:type`, `:references` — never a short form), in the order `:help` lists the commands, so the two surfaces present the command set identically. A name that violates the spelling rules for every possible role receives a diagnostic at that name. The same rule applies to commands that look up a declaration. For other input that matches **no** kind, the default action is dropped and the diagnostic begins: `` `<input>` is not a name or a Kio expression — type :help for the command list ``. The retained syntax failure follows with its cause and a source marker relative to the submitted expression, labeled `<repl>`; synthetic module text and locations are not shown. A failure at the expression's end marks that end and explains that the input is incomplete. A structural rejection of multiple expressions explains the single-expression requirement without inventing a parser location. The same explanation accompanies invalid expression input to `:t`, `:pure`, and `:normalize`; the separate name/FQN corrections above retain priority.

The disambiguation rule is "shortest parse wins for the name kind": `foo` typed on its own is taken as a name (routed to `:doc`), not a zero-argument call. Use `:normalize foo` to force-reduce a name. Expression input resolves local declarations and explicit imports through the current scope; with no current module, a query has no expression scope and reports so.

**Argument-missing diagnostics.** Every argument-taking command (`:doc`, `:t`, `:pure`, `:source`, `:signature`, `:normalize`, `:enter`, `:undef`, `:which`, `:refs`) invoked with no argument prints a per-command usage hint inline — the shape of the expected argument — rather than a generic "see `:help`" pointer.

**Named-item query trio.** `:signature`, `:source`, and `:t` are three fixed views of a single named item — its declaration header, its full source, and the type of the value it binds. Kiodoc exposes the same three as the `@signature` / `@source` / `@type` directives ([`kiodoc.md`](kiodoc.md) § Code-embedding directives), sharing the keyword vocabulary and renderer per view. Kiodoc's directive argument resolution is separate from the REPL's declaration selectors and expression categories.

**Synonyms.** Several commands have a short and a long spelling, both first-class: `:q` / `:quit`, `:h` / `:help` (and `:?`, a second short form for help), `:sig` / `:signature`, `:src` / `:source`, `:t` / `:type`, `:norm` / `:normalize`, `:ls` / `:list`, `:mods` / `:modules`, `:pkgs` / `:packages`, `:refs` / `:references`.

**Declaration selectors.** `:doc`, `:signature`, `:source`, `:view`, `:which`, and `:refs`
accept exactly one declaration selector: an ordinary identifier or a complete
tagged `op` / `op_macro` / `op_var` grammar. Nominal entries and compact owner aliases use ordinary names, such as `Color` or `pkg/main.Red`. An unqualified selector uses the
current module's declarations and selective imports. Qualification is a loaded
module path or current-module alias, a dot, and the selector; a qualified
operator requires outer parentheses, as in `math/arith.(op _ + _)` or
`collections.(op_var [* *])`. Ordinary names remain `math/arith.add`; wrapping them in parentheses is rejected. The selector retains each slot's extent and delay marker, for example
`control.(op_macro _ && .__)`. Inner
operator-pattern parentheses retain token quotation such as `(=)`; they cannot
contain slots. Unparenthesized qualified operators, selector lists, import
statements, renaming clauses and `macro name` tags are rejected. Macro declarations remain inspectable by their ordinary local
name, explicit alias or fully qualified identity, such as `:doc local_macro`
or `:doc module.build`; qualification here does not admit qualified invocation.
A bare symbol is not a complete
operator selector. These command selectors do not extend the expression grammar
or change bare-input classification or the `:t` / `:pure` categories.

`:which` searches all loaded declarations for an unqualified selector, reporting
each provider when several match; a qualified selector fixes one provider.
Operator identity is its provider and complete tagged grammar, not its callable
implementation. `:refs` includes the selected operator's declaration, selective
imports, and applications in loaded modules; an identical grammar supplied by
another module is distinct. A selective alias query selects the original
declaration, so `:refs` includes uses through all its local aliases. Unlike a
cursor-based LSP alias query, it is a declaration query, not a local-binding
query. Completion and terminal hints insert the
same canonical selectors, including aliases and required outer parentheses,
and replace the complete started selector, not only its last whitespace-delimited
word. Bare operator suggestions come from the current scope (`:which` also
offers operators declared by other loaded modules); qualified suggestions browse
loaded providers.

**Behaviors.**

- *Tab completion* offers `:command` spellings (including synonyms) at the start of a line, and the names the session knows — package module paths, loaded modules' item names, and item fully-qualified paths — in argument position. Command and declared-name discovery match *fuzzily*: candidates are ranked by match quality (an exact prefix outranks a case-insensitive prefix, which outranks a substring, which outranks a scattered subsequence), so `fac` finds `factorial`, `i32` finds every `*_i32` function, and `MAIN` finds `demo/main`. The candidate *set* is still the context-appropriate slice — an `:enter` argument offers only module paths, never item names — fuzzy matching only ranks within that slice. Expression completion instead respects the language's type/value naming namespaces, lexical scope and parser-established context. Tab can insert a suggested continuation directly. If a choice remains, Tab opens the menu. A single match identical to the text it would replace needs no menu. Menus bound the displayed portion without discarding later matches. In the terminal, Tab cycles through candidates, Enter accepts a selection and Escape dismisses the menu. Editing the line dismisses the previous choices.
- *Argument hints* in the terminal show the signature of a function in scope and highlight the current parameter when the unfinished call makes it clear. Follow the current module, scratch declarations, prompt imports and local shadowing. Leave ambiguous groupings unhighlighted. Hints do not change the input, evaluate expressions or affect the result of checking the call.
- *Auto-reload*: adding, removing or changing a file in the [package inputs](package.md#module-name-rules) or the selected loose module tree triggers a re-typecheck. The check runs when the next command is submitted, so that command sees the current file contents; on success a `reloaded …` line prints, on failure a diagnostic prints and the session keeps the previous successful analysis. Auto-reload is always on. A valid saved tree takes effect even when it invalidates experiments. If a file takes a prompt definition's name, remove its entire declaration and report the removal. If a file takes a prompt import alias, rename the alias and its uses together and report the replacement. Retain other invalidated inputs for inspection and repair, suspend their dependants and keep independent definitions usable. Recheck suspended inputs against changes to the file and prompt declarations.
- *History* persists across sessions at `kio/history` under the [local data directory](#user-settings).
- When a check at the prompt produces a diagnostic code, include it in the error label, for example `error[type-error]`. A short answer can give the label and message on one line. Keep the location and source excerpt when displaying a full diagnostic.
- Output is highlighted for the terminal — types, signatures, source — when standard output is an interactive terminal; it falls back to plain text on a pipe, a redirect, or a `dumb` terminal, and honors the `NO_COLOR` convention.

**Exit codes.**

- `0` — a clean exit (`:quit` or end-of-input).
- `1` (internal-error category) — the interactive terminal could not be opened, or the current directory could not be read.
- `2` (usage category) — `kio repl` was invoked with an unknown flag, or a startup selector that matches no module.

## Saved-file sessions

`kio check`, `kio query`, `kio view` and `kio repl` accept `--linger` or `--linger=DURATION` once.
The flag connects to a local process for this project directory and this
installation of Kio, starting one if necessary. Paths to the same project
directory resolve to the same project. Separate installations run
independently. Replacing a compiler starts a new session on the next
request, even when the version number stays the same. The old process
can finish its work and expire normally.

Each request for analysis reads the saved sources, including materialized
dependencies. Reuse must preserve the independent command's results,
diagnostic locations and order, exit status, prompt state and viewer contents and navigation.
The process keeps reusable analysis in memory. It never receives
unsaved editor text or commands typed at a prompt. A command without
`--linger` leaves the process and its timer alone.

The idle countdown starts when the last active request finishes. Waiting
at a REPL prompt does not count as activity. The REPL can rejoin or start
a session on its next refresh without losing the user's place. A bare
`--linger` keeps a running session's timeout. When starting one, it uses
[the configured timeout](#user-settings) or ten minutes by default.
An explicit duration uses the same syntax as the setting and overrides
the timeout for the new or running session. It does not edit the file.
Invalid durations and repeated flags are usage errors (status 2).

## `kio config`

`kio config path` prints the absolute path of the per-user settings file
followed by a newline, without opening it. `kio config show` prints the
effective settings for a new session as TOML, including defaults. Neither
command creates files or requires a package. The current timeout of a
running session does not affect the result.

Both commands exit with status 0 on success, 1 if Kio cannot locate the
settings directory and 2 for invalid arguments. `kio config show` also
returns 2 if the file exists but is unreadable or invalid.

### User settings

Kio uses these per-user directories. On Linux an absolute
`XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `XDG_CACHE_HOME` replaces the
corresponding base directory. Relative overrides are ignored.

| Platform | Configuration | Persistent local data | Disposable cache |
| --- | --- | --- | --- |
| Linux | `~/.config` | `~/.local/share` | `~/.cache` |
| macOS | `~/Library/Application Support` | `~/Library/Application Support` | `~/Library/Caches` |
| Windows | Roaming AppData | Local AppData | Local AppData |

The file is `kio/settings.toml` under the configuration directory.
A missing file or setting selects its default. Invalid TOML, an unknown
key, an invalid value or an unreadable file fails a command that reads
the settings with status 2. Kio reports the path on standard error.
Commands that do not use these settings do not read the file.

`linger.idle_timeout` is a string. It defaults to `"10m"`. Use a positive
whole number of seconds (`s`), minutes (`m`) or hours (`h`) with no spaces
or sign. The duration in seconds must fit an unsigned 64-bit integer.
`kio config show` uses the largest of these units that represents the
duration exactly. This setting never activates a session by itself.

See [Kio settings](../docs/guides/settings.md) for an example.

## `kio cache <subcommand>`

Run `kio cache` for an overview of disk use, cleanup estimates and useful
commands. The package cache can be disabled or unavailable outside a
package. Shared downloads are still available there.

| Command | Effect |
| --- | --- |
| `kio cache info NAME...` | Show each selected cache, its size and last use, and the amount eligible for collection. |
| `kio cache path NAME...` | Print absolute paths in the requested order. |
| `kio cache gc NAME... [--max-age AGE] [--max-size SIZE] [--dry-run]` | Collect stale entries and optionally reduce total size. |
| `kio cache clear NAME... [--dry-run]` | Remove selected disposable data regardless of age. |

Each operation requires one or more names. Kio validates the full selection
before removing anything. Repeated, overlapping, unknown or ambiguous
names are usage errors. For example, `pkg/typed dep` is valid and
`pkg pkg/typed` overlaps. Run `kio cache info pkg dep` to see exact names.

| Name | Contents |
| --- | --- |
| `pkg` | The directory configured by `build { cache "<path>"; }` in the current package. Several packages can share it. |
| `pkg/<directory>` | One cache, such as `pkg/typed`, `pkg/emit` or `pkg/artifacts`. Other compiler caches include `package-check`, `enriched-ir`, `equiv` and `doc`. |
| `dep` | Shared Git downloads, including the license catalog. |
| `dep/repo`, `dep/repo/<id>` | All local Git repositories or one repository. |
| `dep/checkout`, `dep/checkout/<id>`, `dep/checkout/<id>/<commit>` | All extracted revisions, those of one repository, or one revision. |

Repository names include a readable prefix and a digest of the URL.
Kio lengthens the displayed digest and commit prefixes to disambiguate
them. Longer matching prefixes are also valid. Deleting a repository or
checkout may require network access later, even in another project.
Neither operation removes the package's materialized dependencies or
lock files. See [`kio clean dep`](#kio-clean-dep).

### `kio cache info`

Sizes count file bytes. Collection estimates use the default retention
rules. The report lists unrelated data separately under **Other** and
warns when it totals at least 1 MiB in a store. Cache commands leave
those files alone. The overview shows when automatic collection can
next run. `info pkg` also shows the last successful collection, if recorded.
Only a full package collection resets that interval. The global `--no-cache` flag bypasses compiler results and
leaves Git downloads available for offline use.

### `kio cache path`

Each selected directory occupies one line of standard output, with no
styling or explanatory text. `pkg` and `dep` work before the first
build or download. Relative package cache paths resolve from the package
root. `dep` uses `kio/git-deps` under the [platform cache directory](#user-settings).
An absolute `KIO_CACHE_HOME` overrides the Kio directory itself, giving
`$KIO_CACHE_HOME/git-deps`. A relative override is ignored.

### `kio cache gc`

Package caches keep entries used in the three days leading up to each
cache's most recent successful use. Explicit collection uses the present
time if that history is missing. Kio records use under `.gc/` and falls
back to modification times for entries with no access record. Successful
commands that use a package cache can trigger automatic collection at
most once per day. Failed commands do not trigger it.

Shared downloads have a 30-day retention period since last use by any
project. Using a checkout also counts as using its repository. There is
no automatic collection of shared downloads. Selecting both stores keeps
each store's policy. The report gives the age used for each.

- `--max-age 12h` overrides both policies for this invocation, measured
  from now. Use a whole number followed by `s`, `m`, `h` or `d`.
- `--max-size 100MiB` sets one budget across **all** selected entries.
  Kio collects stale entries first, even when already below the budget.
  It then removes whole eligible entries in order of least recent use
  until the total is at or below the limit. It reports an unmet limit
  and exits unsuccessfully. Use `B`, `KiB`, `MiB`, `GiB` or `TiB`.
- `--dry-run` shows the same plan without removing data or recording
  a collection. Neither limit changes automatic collection.

### `kio cache clear`

When creating a package cache root Kio writes `*\n` to its internal
`.gitignore`. Reopening the root leaves that file alone, even if removed.
Files generated outside the cache remain visible to Git.

New disposable directories carry a `.kio-cache.json` marker with their
description and layout. Explicit clearing includes marked directories
even when this compiler cannot collect individual entries in their layout.
For older, unmarked directories Kio requires evidence of cache ownership.
Both collection and clearing remove recognized retired caches.
`--dry-run` previews removal. Filesystem errors may interrupt removal
after some entries have already been deleted.

The commands return `0` on success, `2` for invalid usage and `1` for
I/O failures or an unmet size budget. An explicit `pkg` request requires
a package root. An unavailable package path gives `path` status `40`.
Other operations report disabled caching as a successful no-op. Package
syntax errors retain status `11` and leave the cache unchanged.

## `kio clean`

Without a subcommand, print help and return status 0. Only a named
operation can remove files. Use `--dry-run` on that operation to preview
the selection without creating or removing files.

### `kio clean build`

`kio clean build [--dry-run] [--package NAME]... [TARGET]...` removes
generated code. Use the [build selectors](#kio-build), including `--pkg`
and `--`. With no selectors the command selects every target in every
discovered package. It reads the manifests and inventories inputs without
requiring the module bodies to typecheck.

### `kio clean doc`

`kio clean doc [--dry-run] [--format=html|md]...` removes generated sites.
Use the [documentation build selectors](#kio-doc-build). With no selectors,
clean every enabled format. An explicit format must be enabled in at least
one discovered package. Cleanup does not render or validate source pages.
Only full Kio has this command.

Both commands follow the [generated directory rules](package.md#generated-directories).
A missing directory is already clean. Check all requested names and ownership
before removing any selected directory. Report each removed or absent directory.
A preview shows the selection without creating directories or writing probes.
Actual removal repeats the safety checks, including native directory claims.
Return 0 for success, 2 for invalid usage, 40 for a selection, ownership or
output error and 1 for an internal error. Input errors retain their usual codes.

### `kio clean dep`

Run `kio clean dep [--dry-run] [<name>...]` at the package root.
Each name selects both `deps/orig/<name>/` and `deps/remapped/<name>/`.
Omit the names to select all declared dependencies. Check the entire
selection before removing any directory. Protect [local dependency
sources](package.md#dependency-files) during both preview and removal.
A preview reports any native path comparison that requires a write
and must therefore wait until removal.

Removal includes tracked files and local edits. Keep the declarations,
lock files and shared Git downloads. Recover the modules with
`kio dep fetch` or restore the committed files with Git.
Report each selected directory and whether it exists. A missing tree
is already clean. With no names and no dependencies, report that the
package declares none.

Return 0 on success, 1 for an I/O failure, 2 for invalid options, 11 for
a parse error, 12 for an import error and 30 for dependency errors
including an unknown name or source conflict.

## `kio dep <subcommand>`

Run dependency commands in the directory containing the package file.
Each `<local>.dep.kio` declares a [dependency](package.md#dependency-files).
Fetch and update save its modules in `deps/orig/<local>/` and write
the consumer's version to `deps/remapped/<local>/`. Commit both trees,
the declaration and any Git lock. A fresh checkout can build and
[remap](#kio-dep-remap---dry-run---prune-name) offline.
Use [`kio clean dep`](#kio-clean-dep) to remove both copies.

`fetch`, `update` and `remap` treat the names on the command line as a set.
Kio applies the selected dependencies' rules together, regardless of argument
order. It uses the installed modules of any other dependency. Editing
`money.dep.kio` alone does not change the type that another dependency
gets from `money`.

If the rules of several dependencies refer back to one another, selecting
only some of them produces a
[`partial-dependency-selection`](../docs/codes/entries/partial-dependency-selection.md)
warning, even if the modules still agree. Kio also warns when a selected
rule uses a type that an unselected dependency still defines despite a
`retype` rule for it. The warning uses local files only. It does not
prevent the command from succeeding. An import cycle created by a rule
is a [dependency error](package.md#disjoint-selectors-and-visibility).

Each dependency command checks whether a selected output would damage a
declared local source. It identifies both paths on a conflict. A portability
warning can be suppressed with `--ignore-warning nonportable-output-path`.
A fetch preview reports when a physical path comparison must wait for the real
fetch. See the [package path rules](package.md#filesystem-path-conflicts).

### `kio dep fetch [--dry-run] [<name>...]`

Materializes the package's dependencies on their own, **without a build**. For each dependency:

- A remote **`git`** dependency is fetched/cloned into the [per-user Git cache](#kio-cache-path), its commit is resolved and recorded in a committed `<local>.lock.kio` (on the first, unlocked resolve), the commit is checked out, and its modules are re-rooted under the `<local>/…` prefix. **An existing lockfile is honored** — a locked git dependency uses its locked commit, with **no re-resolution** — so `kio dep fetch` is reproducible (re-pinning a locked dependency is `kio dep update`'s job, not `fetch`'s).
- A local **`path`** dependency is materialized as usual (re-rooted under `<local>/…`); it carries no lock.

A Git source's optional `path` selects an exact `*.pkg.kio` manifest relative
to that checkout, with resolved containment inside it. Missing, wrong-kind,
or escaped targets fail at the selector before its first lock or materialized
tree is written; they never trigger fallback discovery. Without a selector,
the existing unique-manifest discovery at the root and one directory below
applies. The lock must match the URL, ref, and optional exact declared path;
adding, changing, or removing a selector requires `kio dep update` or restoring
the declaration, even when it would select the same package.

A `retype` counterpart's ordinary visibility must cover the source's export
surface and every import introduced or redirected by that remap. A visibility
failure is reported before writing or pruning that affected dependency's
module tree, including during a preview or when its output is already current.
This is the [retype visibility guarantee](package.md#dependency-files), not
transactionality for other dependency errors or lockfile changes.

Fetch compares both trees with the modules from the selected source
before and after remapping. It preserves unchanged regular files,
replaces links at generated filenames, restores missing or changed
modules and removes stale modules. Each dependency's
status reports whether its files were materialized or were already up to
date. For Git the status identifies the commit and whether fetch used the
cache without checking the origin, checked the origin, or resolved from
the mirror after the origin check failed. A successful Git operation can
reuse objects already on disk.

`--dry-run` performs the same resolution and validation and lists the proposed
writes, removals and first Git lock for each selected dependency. Paths are
relative to the project root. Preview leaves the project's modules and locks
untouched. Resolving the source can contact the origin and populate the
per-user Git cache. A preview is successful when it finds changes that an
ordinary fetch could apply.

With no name, fetch selects every declared dependency. Each supplied name
selects a `<local>.dep.kio` by its local name. An unknown name is a
dependency error. A package without dependencies prints `no dependencies
declared` and exits successfully.

**Exit codes.** Per [`exit-codes.md`](exit-codes.md):

- `0` — the selected dependencies were materialized, already current or successfully previewed, or the package declares no dependency.
- `11`, `12` or `13` — a parse, import or name resolution error while checking the package inputs.
- `30` — a dependency error: a fetch / clone / ref-resolution or manifest-selection failure, a stale lockfile (its recorded `git` URL, `ref`, or optional `path` no longer matches the `.dep.kio`), a local-name collision, or an unknown named dependency.
- `2` — CLI usage error (unknown flag).
- `1` — internal error (e.g. the current directory cannot be read).

### `kio dep remap [--dry-run] [--prune] [<name>...]`

Reapply the current `rehost` and `retype` rules to the modules saved
in `deps/orig/<name>/`. Write the result under `deps/remapped/<name>/`.
For example, after changing the provider of a Boolean type in
`money.dep.kio`, run `kio dep remap money`. Kio uses the same saved
version of `money` even if its upstream source has changed.

Omit the names to select every declared dependency. The command leaves
the originals and Git pins unchanged. It does not contact a remote,
fetch a local package or require a cached Git checkout. `--dry-run`
previews changes without writing them.

Without `--prune`, if a remapped module lacks an original, list all
such paths across the selection before writing anything. Restoring the originals lets Kio
remap the whole selection. With `--prune`, remove the unmatched modules
and remap the rest. This includes dangling links at module paths, since
a write can make their targets appear. A missing remapped file is rebuilt from its original
without confirmation. If both trees are empty, report that there are no
saved modules to remap.

When standard input, output and error are terminals, ask once before
removing any unmatched modules. Only an affirmative answer permits
removal. Declining, closing input or running noninteractively leaves the
selection unchanged and returns `30` unless `--prune` was supplied.
A preview never prompts. Without `--prune` it reports where remapping
would stop and returns `0`. With `--prune` it lists the proposed writes and removals.

The exit codes for
[`kio dep fetch`](#kio-dep-fetch---dry-run-name) apply.

<!-- markdownlint-disable-next-line MD033 -->
<a id="kio-dep-update"></a>

### `kio dep update [--allow-breaking] [<name>...]`

Re-pins git dependencies and re-materializes every dependency's tree. For each **`git`** dependency, re-resolves its `ref` to the commit it designates **now** and rewrites the `<local>.lock.kio` to that commit (and its fresh contract-surface digest), **ignoring** the commit the lockfile pinned before — the operation that advances a floating `ref` (a branch or tag) to its current commit. A **`path`** dependency has no lock to re-pin, but is re-materialized from its current on-disk modules like any other.

**The contract honesty gate.** Before rewriting an `A -> B` move, the dependency's contract surface at the old commit is compared against the new commit's, via the same compatibility relation [`versioning.md`](versioning.md) defines (the surfaces are recovered by checking out each commit and projecting its sealed `<pkg>.sig.kio` interface, or its bridge-reachable live surface when the dependency ships no sealed changelog). The verdict gates the re-pin:

- **compatible** → the lock is rewritten (commit + digest); the re-pin succeeds.
- **breaking** on a **sealed** dependency contract → a dependency error; the lock is left **unchanged** (the consumer stays pinned to the reproducible old commit), unless `--allow-breaking` downgrades the error to a warning and proceeds.
- **breaking** on an **unsealed** dependency contract (the dependency ships no `<pkg>.sig.kio`, or one still on its uncommitted first draft) → a warning, and the re-pin proceeds.

`--allow-breaking` only affects the sealed-break case; on a compatible or unsealed move it is inert. The breaking-change details (each dropped / narrowed export or added host requirement) are printed alongside the error or warning.

The comparison uses the same declared selector at both commits, or the existing
discovery rule when no selector is declared. A missing selected manifest aborts
the update without falling back to another package. A changed URL, ref, or
optional exact path is a fresh source pin, not an old/new comparison between
different sources. This includes selector changes at the same commit: they are
reported as a first lock, not as `unchanged`.

With no positional argument, every git dependency is re-pinned. With one or more `<name>` arguments, only the named dependencies (by their `<local>.dep.kio` stem); a name that matches no declared dependency is a dependency error. The command reports each dependency's outcome: `` `<name>` (git): <old> -> <new> `` for a moved pin (commits abbreviated to 12 hex chars), `` `<name>` (git): unchanged (<commit>) `` when the resolved commit equals the lock's existing pin, `` `<name>` (git): pinned <commit> (first lock) `` when no lockfile existed yet, or `` `<name>` (path): materialized `` for a path dependency. A package that declares no dependency prints `no dependencies declared` and exits `0`. `kio dep update` re-pins the lock **and** re-materializes every selected dependency's tree — the git half at the re-pinned commit, the path half from its current modules — so the consumer build reflects the move immediately. (It also checks out the old and new commits into the per-user cache to compute their contract surfaces for the gate.)

**The re-pin is atomic.** When several dependencies are re-pinned in one run, every re-pin is staged and the lockfiles are committed (and the trees re-materialized) only after **all** selected dependencies have passed their honesty gate. So a blocked sealed break (exit `30`) leaves **no** lockfile advanced — not even a compatible dependency processed earlier in the run — and therefore no committed tree stale against an advanced lock: the whole command leaves every dependency on its old commit, exactly as the single-dependency block already promised ("the lock was left unchanged"). Re-run with the break resolved, or with `--allow-breaking`, to advance.

**Exit codes.** Per [`exit-codes.md`](exit-codes.md):

- `0` — the named (or all) git dependencies were re-pinned (whether moved, unchanged, or first-locked, and including an unsealed or `--allow-breaking`-overridden breaking move), or the package declares no dependency.
- `11`, `12` or `13` — a parse, import or name resolution error while checking the package inputs.
- `30` — a dependency error: a fetch / clone / ref-resolution or manifest-selection failure, an unknown named dependency, or a breaking change to a **sealed** dependency contract that was not overridden with `--allow-breaking`.
- `2` — CLI usage error (unknown flag).
- `1` — internal error (e.g. the current directory cannot be read).

### Dependency-file tooling

Git sources and pins admit an optional manifest `path`. Formatting, Kiodoc
file-kind snippets, parser-backed completion, semantic tokens, and editor
grammars recognize these files. Completion offers each unoccupied source field,
including `git` and `ref` after `path`, and suppresses occupied resolved fields.
Strings and comments do not offer field completions. Terminal and browser REPL
completion concerns expressions, not dependency files.

The update gate compares the dependency's contract, not the consuming package's
own signature changelog. Materialized modules obey ordinary module semantics;
a Git manifest selector changes neither language rules nor host APIs.

Static shell completions offer the `dep` operations and their flags.
For example, `fetch` offers `--dry-run` and `update` offers `--allow-breaking`.

## `kio completions <shell>`

Prints a shell completion script for `kio` to stdout. The user installs the output per their shell's convention; the [shell-completions guide](../docs/guides/shell-completions.md) gives copy-paste install snippets for each shell.

`<shell>` is a required positional argument, one of:

- `bash` — emits a script registering `_kio` with `complete -o default -o nospace -F _kio kio`. Readline handles paths, including directory continuation.
- `zsh` — emits an autoloadable `#compdef kio` function script.
- `fish` — emits `complete -c kio` directives and helper functions that identify the command and the argument being completed.

`kio completions` accepts exactly one `<shell>` argument and no flags (only `-h` / `--help`). A missing shell argument, an unrecognized shell, or extra arguments are a usage error.

**Completion behavior.** The generated scripts are **static**: they complete the fixed CLI grammar — command and subcommand names (including `config path`, `clean dep` and `sig uncommit`), the `completions` `<shell>` names (`bash` / `zsh` / `fish`), and each subcommand's flags. Source path, source selector, and module selector slots fall back to the shell's default filename completion. Build package and target name slots do not suggest filenames. The scripts do **not** introspect the package on disk to offer module, package, or target names; completion is purely lexical. Build package options consume one name, and `--` ends build-option suggestions. After upgrading `kio` — which may add a subcommand — the user re-runs `kio completions <shell>` to regenerate the script.

The completed subcommand set reflects the running binary's surface: a `kio` built without the `lsp` / `repl` features (see [`package.md`](package.md)) emits a script that omits those subcommands, the same way they are absent from `kio --help`.

**Exit codes.** Per [`exit-codes.md`](exit-codes.md):

- `0` — the completion script was printed.
- `2` — CLI usage error (no shell argument, unknown shell, unknown flag, extra arguments).
