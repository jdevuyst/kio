use vstd::prelude::*;

verus! {

struct Header {
    namespace: Option<u64>,
    implementation: Option<u64>,
    compiler: Option<u64>,
    phase: Option<u64>,
    package: Option<u64>,
    source: Option<u64>,
    key: Option<u64>,
    body: Option<u64>,
}

struct Identity {
    namespace: u64,
    implementation: u64,
    compiler: u64,
    phase: u64,
    package: u64,
    source: u64,
    key: u64,
    body: u64,
}

spec fn matches_snapshot(header: Header, current: Identity) -> bool {
    &&& header.namespace == Some(current.namespace)
    &&& header.implementation == Some(current.implementation)
    &&& header.compiler == Some(current.compiler)
    &&& header.phase == Some(current.phase)
    &&& header.package == Some(current.package)
    &&& header.source == Some(current.source)
    &&& header.key == Some(current.key)
    &&& header.body == Some(current.body)
}

proof fn header_accepts(header: Header, current: Identity) -> (accepted: bool)
    ensures accepted == matches_snapshot(header, current)
{
    INSERT_HEADER_CHECKS
}

// Each element identifies one complete warning, including its source location.
struct Entry { warnings: Seq<u64> }

struct Selection {
    skipped: bool,
    read_facts: bool,
    collected: bool,
    warnings: Seq<u64>,
}

spec fn expected_entry(reads_enabled: bool, candidate: Option<Entry>) -> Option<Entry> {
    if reads_enabled { candidate } else { None }
}

proof fn select_warnings(
    cache_reads_enabled: bool, skip_ok: bool,
    candidate: Option<Entry>, fresh: Seq<u64>,
) -> (selected: Selection)
    ensures
        selected.skipped == (skip_ok && expected_entry(cache_reads_enabled, candidate).is_some()),
        selected.read_facts == expected_entry(cache_reads_enabled, candidate).is_none(),
        selected.collected == expected_entry(cache_reads_enabled, candidate).is_none(),
        selected.warnings == match expected_entry(cache_reads_enabled, candidate) {
            Some(hit) => hit.warnings,
            None => fresh,
        },
{
    INSERT_SELECTION
}

// Facts admitted for the current snapshot can be reused. A typed module
// without such facts still supplies them when the package asks for warnings.
proof fn module_fact_decision(
    typed_hit: bool, has_facts: bool, collect_warnings: bool, needed_by_consumer: bool,
) -> (decision: (bool, bool))
    ensures
        decision.0 == (!typed_hit || (collect_warnings && !has_facts) || needed_by_consumer),
        decision.1 == (collect_warnings && !has_facts),
{
    INSERT_MODULE_DECISION
}

enum Visibility { Public, Scoped, Private }
enum Kind { Scoped, Private }
struct Location { path: nat, start: nat, end: nat, line: nat, column: nat }

// The graph supplies source-code reachability. Links are already resolved.
proof fn declaration_warning(source_live: bool, underscored: bool, visibility: Visibility,
    diagnose_private: bool, note: Option<Location>) -> (warning: Option<(Kind, Option<Location>)>)
    ensures warning == (if source_live || underscored { None } else { match visibility {
        Visibility::Scoped => Some((Kind::Scoped, note)),
        Visibility::Private if diagnose_private => Some((Kind::Private, note)),
        _ => None,
    } }),
{
    INSERT_DECLARATION
}

// Path ranks stand for the native path ordering of this invocation.
proof fn first_location(first: Location, location: Location) -> (chosen: Location)
    ensures chosen == (if location.path < first.path ||
        (location.path == first.path && location.start < first.start) { location } else { first }),
{
    let earlier: int = if location.path != first.path { location.path - first.path }
        else { location.start - first.start };
    if earlier INSERT_ORDER 0 { location } else { first }
}

// A source or native-naming record supplies its decoded warning code. The
// other operational fields have their own fixed codes in the policy.
enum Code { Record(u64), INSERT_CODES }

spec fn visible(ignored: Seq<Code>, code: Code) -> bool {
    INSERT_VISIBLE
}

spec fn has_visible(codes: Seq<Code>, ignored: Seq<Code>) -> bool {
    exists|index: int| 0 <= index < codes.len() && visible(ignored, #[trigger] codes[index])
}

spec fn has_unignored(codes: Seq<Code>, ignored: Seq<Code>) -> bool {
    exists|i: int| 0 <= i < codes.len() && !ignored.contains(#[trigger] codes[i])
}

struct Operational {
    INSERT_OPERATIONAL_FIELDS
}

enum ExitCode { Success, WarningsDenied }

proof fn warning_exit(
    deny: bool, report: Option<()>, warnings: Seq<Code>, operational: Operational, ignored: Seq<Code>,
) -> (status: ExitCode)
    ensures (status == ExitCode::WarningsDenied) == (
        (deny || report.is_some()) && (has_unignored(warnings, ignored) || INSERT_OPERATIONAL_PRESENCE)
    ),
{
    INSERT_WARNING_EXIT
}

// Link acceptance and replay for every length and ordering of warnings. The
// codec/user-facing meaning of the candidate is a premise, checked separately.
proof fn same_snapshot_replays_exactly(
    header: Header, current: Identity, decoded: Option<Entry>, fresh: Seq<u64>,
    cache_reads_enabled: bool, skip_ok: bool,
) -> (selected: Selection)
    requires
        matches_snapshot(header, current) ==> (
            decoded.is_some() ==> decoded.unwrap().warnings == fresh
        ),
    ensures
        selected.warnings == fresh,
        !matches_snapshot(header, current) || !cache_reads_enabled || decoded.is_none()
            ==> selected.collected && !selected.skipped,
{
    let candidate = if header_accepts(header, current) { decoded } else { None };
    select_warnings(cache_reads_enabled, skip_ok, candidate, fresh)
}

} // verus!
