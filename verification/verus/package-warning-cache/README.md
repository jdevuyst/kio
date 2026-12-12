# Package-check cache and unused-code warnings

A successful check reports the selected package's unused-code diagnostics. For
fixed inputs, a package-check hit must reproduce the fresh vector in the same
order, including an empty vector. Each element includes its relative path,
byte span, line, Unicode-scalar column, category, declaration, message, hint
and optional documentation-link location. The command applies the invocation's warning policy after selecting that
vector. A strict check returns exit 90 when an otherwise successful check has
at least one visible advisory.
[CLI contract](../../../specs/cli.md#kio-check) · [Warning payload](../../../kio-rs/src/unused_code.rs)

## Why a hit may stand in for fresh collection

1. The source walk collects the package's actual files, including its manifest,
   dependency declarations and materialized dependency modules. A dependency
   author editing their original checkout has not yet changed this program.
   The materialized files change the consumer's inputs when `kio dep fetch`
   refreshes them. The walker fixes the source text before cache lookup.
   `source_hash` frames each path and complete source in sorted order. Module
   body edits, positional edits such as comments, and manifest changes
   therefore change the framed input. The manifest also determines cache
   eligibility and location. [Source walk](../../../kio-rs/src/package_collection.rs) · [Cache roots](../../../kio-rs/src/cache/roots.rs)
2. The key frames the cache namespace and source warning schema, package name,
   phase, compiler identity and source fingerprint. The build script derives
   compiler cache identity from the implementation, crate version, selected
   feature flags, Cargo manifest, lockfile, build script and Rust source files. The
   human-readable header version and feature fields are descriptive. The
   checked compiler identity incorporates both. The reader checks the key and
   identity fields, verifies the digest of the bytes it read, and only then
   decodes the phase-specific Postcard entry. Missing or invalid entries are
   misses. [Key, codec and integrity checks](../../../kio-rs/src/cache/package_check.rs) · [Compiler identity](../../../kio-rs/build.rs)
3. The fresh pass collects warning facts from the surface, resolved operator
   uses and the current package declarations. It orders the warnings and
   materializes positions from that same source snapshot. The root and other
   package entries are kept distinct. The producer reaches cache publication
   only after successful package analysis and Prime validation. A valid
   existing vector may be republished after a check that still needs a typed
   package. Its provenance traces back to fresh collection for the same key.
   [Producer, scheduler and reader](../../../kio-rs/src/cmd/check.rs) · [Warning ordering](../../../kio-rs/src/unused_code/reachability.rs)
4. A cache entry contains an explicit vector. Absence of an entry schedules
   package warning analysis. A typed-module entry can supply the facts for
   its module under the matching cache key. The reader decodes the optional
   facts and checks their module identity, edge indices and source spans.
   When requested facts are missing or fail those checks, the scheduler
   forces that module and collects its facts again. A present package entry authorizes
   replay. With `skip_ok` the package may skip typing altogether. Without
   `skip_ok` the scheduler still supplies the typed package and the caller
   receives the cached warnings. A cached empty vector follows the same path
   as a nonempty one. [Warning selection](../../../kio-rs/src/cmd/check.rs)
5. The common CLI reporter consumes the selected package's vector and today's
   warning flags. The structured report also holds the command arguments and
   operational warnings. Cache-write failures, signature staleness and build
   warnings such as selected-output portability belong to the invocation
   that observes them. They can differ independently of the unused-code
   warning vector. `finish` passes the full source vector and all operational
   fields to the structured report before it decides the strict exit status.
   Human diagnostics and that verdict use the invocation's ignored-code set.
   Source and native naming records carry a code per entry. Each other
   operational field carries one code for the whole category. A visible
   advisory can therefore trigger strict failure independently of suppressed
   advisories in the same report. An all-suppressed report retains every raw
   record and the check succeeds. Frontend errors return before successful
   warning reporting. [Warning policy](../../../kio-rs/src/cmd/compilation_warnings.rs)

For a fixed host and toolchain, the key hashes each native `OsStr` byte
sequence in its own length-framed field. Two names can have the same display
text and still contribute distinct frames. The source-warning schema in the
key separates entries written with the native-path codec from earlier entries.
On Unix and Windows the cached warning and manifest paths use Serde’s native
`OsString` representation. The JSON report writes a Unicode path as a string.
For other paths it records tagged Unix bytes or Windows UTF-16 code units.
The corpus checker reconstructs paths with the host's filesystem encoding.
[Key and cache round-trip tests](../../../kio-rs/src/cache/package_check.rs) ·
[Path codec](../../../kio-rs/src/native_path.rs) ·
[Report consumer](../../../ci/infra/corpus-warnings.py)

The argument assumes honest cache writers, unchanged inputs throughout each
check, no collision for the compared digests, and a complete source map and
compiler identity. It also assumes the host path codec and warning producer
faithfully preserve the contents of the diagnostic vector. For example, the
Unix CLI regression checks that a warning-free package under a non-UTF-8
directory writes a cache entry and then hits it, and that an actual warning
has the same strict outcome across uncached, first-write and hit checks.
It also reads the report root back as the original native path. Host
round-trip tests and the corpus harness exercise that transport boundary.
Verus begins with the fingerprint and the decoded diagnostic vector. Its
claim excludes file I/O, concurrent directory mutation, correctness of warning
analysis and editor diagnostics.
[Unix CLI control](../../../kio-rs/tests/package_check_cache_skip.rs) ·
[Harness path controls](../../../ci/checks/repo-lint/kio-prime-roundtrip-batching-selftest.sh)

## Source eligibility and documentation locations

Package code supplies declaration reachability. A documentation link can
supply a secondary location on an eligible unused declaration or import.
The declaration check projects the Rust visibility and underscore exclusions
and its use of the computed source-graph liveness bit. A source guard checks
that the walk over documentation links cannot add graph roots or edges.
The proof takes the source graph and resolved documentation targets as inputs.
It does not prove graph construction, name resolution or Markdown parsing.

For successive links to a declaration, the proof checks the selected whole
location against path order and then byte offset. The location carries the
package-relative file, byte span, line and Unicode-scalar column. An import
has its own reference location. Native comparisons exercise two occurrences
in one client, an earlier provider path, non-ASCII text, a moved link, a
removed link and a genuine source call. Both compilers compare the complete
records and human output across disabled, first-write and hit paths.
[Declaration and link selection](../../../kio-rs/src/unused_code/reachability.rs) · [Native checks](native.py)

## Checked correspondence

The Verus program reads decisions from the current `validate_header`,
workspace warning selection and warning exit policy. The projection models
parsed header fields as optional opaque identities. It models decoded warning
vectors as sequences whose elements stand for complete diagnostic records.
This preserves order, duplicates and the distinction between an empty vector
and a miss. The package decision reads the Boolean arguments passed to
summary construction and to the scheduler. The module decision checks which
modules the scheduler forces and when it requests fresh facts. It assumes
admitted facts describe the current module and trusts fresh fact production.
The native comparisons exercise both sources of facts. Verus establishes that
the header accepts exactly the declared identities, that disabled or missing
entries request fresh analysis, and that accepted vectors are returned
unchanged through both skip and typed-package paths. The combined theorem
assumes the admitted decoded vector agrees with the fresh vector. The separate
exit-policy proof takes the invocation's ignored codes and begins after
successful report handling and valid frontend results. It abstracts the code
of each source or native naming record as an input. It derives the expected
operational conditions from every field declared in `OperationalWarnings`
and its expected code source. A fixed-code vector contributes when nonempty
and visible, and a Boolean contributes when true and visible. A per-record
vector contributes when any record has an unignored code. The projection
reads the membership and verdict separately from that inventory. Its raw
report source check guards the handoff of the full vector and operational
record to serialization. CLI comparisons below check actual serialized
records and diagnostics. Keyword parsing, record-to-code mapping, rendering
and encoding are outside the Verus exit theorem.
[Production projection](check.py) · [Verification statements](guard.rs)

The mutation checks remove the source guard or body guard, convert a cached
empty vector to a miss, discard a replayed warning vector, disable lookup of
module facts, omit forcing or collecting required module facts, disable strict
behavior for a requested report, or omit selected-output portability
warnings. Counting a suppressed source, native naming or cache-write
advisory also falsifies the exit theorem. The source check rejects losing
either raw inventory during report construction. A new field first requires
an explicit policy entry; giving it a policy without handling it in `finish`
fails the theorem. Handling that same new field restores verification.

The compiler comparison separately checks complete structured warning records,
human diagnostics and exit status on cache-disabled, first-write and hit
paths. It checks warning removal and addition, byte/line/column motion,
materialized dependency changes, manifest changes, cache disablement, header
mismatches and a spliced body from a real earlier entry. A selector exercises
populated and empty replay while a typed result is required. Removing only the
package-check entry exercises reuse of typed-module facts. Rebuilding the
typed entries under a valid package hit omits those optional facts. Removing
the package entry again forces fresh collection on both typed hits. The
comparison checks each complete diagnostic vector against uncached output.
The standalone compiler uses a separate phase-specific entry. A final source error
keeps its error category and leaves the prior successful entry untouched.
A separate comparison for both compilers suppresses a source advisory before
first publication and re-enables it on a cache hit. A forced cache-write
failure supplies a second advisory. Suppressing either advisory or both
checks the visible keywords and exit status while comparing the complete raw
source and operational payloads against independent expectations.
[Compiler comparison](native.py)

The Python corpus harness has its own check using a recording compiler. It
exercises cache permission for the authored workdir, uncached helper and
explicit-oracle checks, and rejection of a successful run without its warning
report. That check covers harness policy separately from the Rust proof.
[Harness self-test](../../../ci/checks/repo-lint/kio-prime-roundtrip-batching-selftest.sh)

Run `sh verification/check.sh` to use the ordinary proof entry. To run just
this subject, set `TMPDIR` and `VERUS` to the pinned verifier environment and
run `sh verification/verus/package-warning-cache/check.sh`. Provide both
`KIO` and `KIO_PRIME` to include native comparisons.
