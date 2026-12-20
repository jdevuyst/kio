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

enum Work { Replay, RefreshWarnings, ValidatePackage }

struct Selection {
    work: Work,
    read_facts: bool,
    collected: u8,
    warnings: Seq<u64>,
}

spec fn expected_entry(reads_enabled: bool, candidate: Option<Entry>) -> Option<Entry> {
    if reads_enabled { candidate } else { None }
}

const ALL: u8 = INSERT_ALL_KINDS;

// A partial entry has its own mask-dependent key and payload digest. Its
// phase, package, compiler and source must still match the current snapshot.
spec fn valid_receipt(header: Header, current: Identity, key: u64, body: u64,
    bits: u8, requested: u8, decoded: Option<Entry>) -> bool {
    bits < ALL && bits != requested && decoded.is_some() &&
        matches_snapshot(header, Identity { key, body, ..current })
}

proof fn partial_receipt(header: Header, current: Identity, key: u64, body: u64,
    bits: u8, requested: u8, decoded: Option<Entry>) -> (accepted: bool)
    ensures accepted == valid_receipt(header, current, key, body, bits, requested, decoded),
{
    let valid_entry = header_accepts(header, Identity { key, body, ..current }) && decoded.is_some();
    INSERT_PARTIAL_RECEIPT
}

struct Publication { identity: Identity, header: Header, mask: u8, decoded: Option<Entry> }

// A lineage starts at a successful package validation. Each later publication
// used the preceding entry as its receipt, whether or not that file survives.
proof fn refresh_lineage(chain: Seq<Publication>, i: int)
    requires
        0 <= i < chain.len(),
        forall|j: int| 0 <= j <= i ==> matches_snapshot(chain[j].header, chain[j].identity),
        // Trigger on the receipt being checked. A trigger on chain[j] also
        // asks for chain[j-1], recursively instantiating earlier receipts.
        forall|j: int| 0 < j <= i ==> #[trigger] valid_receipt(chain[j-1].header, chain[j].identity,
            chain[j-1].identity.key, chain[j-1].identity.body, chain[j-1].mask, chain[j].mask,
            chain[j-1].decoded),
    ensures
        matches_snapshot(chain[0].header, Identity { key: chain[0].identity.key,
            body: chain[0].identity.body, ..chain[i].identity }),
    decreases i,
{
    if i > 0 {
        refresh_lineage(chain, i-1);
        assert(valid_receipt(chain[i-1].header, chain[i].identity, chain[i-1].identity.key,
            chain[i-1].identity.body, chain[i-1].mask, chain[i].mask, chain[i-1].decoded));
    }
}

struct SourceRecord { kind: u8, payload: u64 }

spec fn selected_kind(mask: u8, kind: u8) -> bool {
    mask & (1u8 << kind) != 0
}

// Each candidate has already passed header/body validation under its own key.
proof fn lookup_warnings(selection: u8, exact: Option<Seq<SourceRecord>>, full: Option<Seq<SourceRecord>>)
    -> (result: Option<Seq<SourceRecord>>)
    ensures result == match exact {
        Some(warnings) => Some(warnings),
        None => match full {
            Some(warnings) if selection != ALL => Some(warnings.filter(
                |warning: SourceRecord| selected_kind(selection, warning.kind))),
            _ => None,
        },
    },
{
    INSERT_ENTRY_LOOKUP
}

// Source identity here covers the complete read for this request, including
// materialized dependencies. The caller supplies a current disk lookup.
fn saved_hit(skip_ok: bool, caches_enabled: bool, current: u64, previous: u64,
    manifest: Option<()>, layout: Option<()>, enabled: Option<()>,
    candidate: Option<u64>) -> (out: Option<u64>)
    ensures out == (if skip_ok && caches_enabled && current == previous
        && manifest.is_some() && layout.is_some() && enabled.is_some()
        { candidate } else { None }),
{
    INSERT_SAVED_HIT
}

// The visible mask is derived from the warning kinds admitted by this build.
proof fn source_request(report: bool, operational_only: bool, visible_mask: u8) -> (mask: u8)
    ensures mask == (if report && !operational_only { ALL } else { visible_mask }),
{
    INSERT_SOURCE_REQUEST
}

proof fn select_warnings(
    cache_reads_enabled: bool, skip_ok: bool, selection: u8,
    candidate: Option<Entry>, receipt: bool, fresh: Seq<u64>,
) -> (selected: Selection)
    requires selection == 0 ==> fresh.len() == 0,
    ensures
        selected.work == (if skip_ok && expected_entry(cache_reads_enabled, candidate).is_some() {
            Work::Replay
        } else if cache_reads_enabled && skip_ok && selection != 0 && receipt {
            Work::RefreshWarnings
        } else {
            Work::ValidatePackage
        }),
        selected.read_facts == (expected_entry(cache_reads_enabled, candidate).is_none() && selection != 0),
        selected.collected == (if expected_entry(cache_reads_enabled, candidate).is_none() { selection } else { 0 }),
        selected.warnings == match expected_entry(cache_reads_enabled, candidate) {
            Some(hit) => hit.warnings,
            None => fresh,
        },
{
    INSERT_SELECTION
}

enum Visibility { Public, Scoped, Private }
enum Kind { Scoped, Private }
struct Location { path: nat, start: nat, end: nat, line: nat, column: nat }

// The graph supplies source-code reachability. Links are already resolved.
proof fn declaration_warning(source_live: bool, underscored: bool, visibility: Visibility,
    diagnose_private: bool, private_selected: bool, scoped_selected: bool, note: Option<Location>) -> (warning: Option<(Kind, Option<Location>)>)
    ensures warning == (if source_live || underscored { None } else { match visibility {
        Visibility::Scoped if scoped_selected => Some((Kind::Scoped, note)),
        Visibility::Private if diagnose_private && private_selected => Some((Kind::Private, note)),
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

// Facts admitted for the current snapshot can be reused. A typed module
// without such facts still supplies them when the package asks for warnings.
proof fn module_fact_decision(
    reuse_validation: bool, typed_hit: bool, current_full_facts: bool, selection: u8,
    needed_by_consumer: bool, fresh_facts: bool,
) -> (decision: (bool, u8, bool))
    ensures
        decision.0 == ((!reuse_validation && (!typed_hit || needed_by_consumer))
            || (selection != 0 && !(typed_hit && current_full_facts))),
        decision.1 == (if typed_hit && current_full_facts { 0 } else { selection }),
        decision.2 == (fresh_facts && selection == ALL && (!reuse_validation || typed_hit)),
{
    INSERT_MODULE_DECISION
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
    cache_reads_enabled: bool, skip_ok: bool, selection: u8,
    other: Header, other_key: u64, other_body: u64, other_mask: u8, other_decoded: Option<Entry>,
) -> (selected: Selection)
    requires
        selection == 0 ==> fresh.len() == 0,
        matches_snapshot(header, current) ==> (
            decoded.is_some() ==> decoded.unwrap().warnings == fresh
        ),
    ensures
        selected.warnings == fresh,
        !cache_reads_enabled || !matches_snapshot(header, current) || decoded.is_none()
            ==> selected.collected == selection && selected.work != Work::Replay,
        selected.work == Work::RefreshWarnings ==> skip_ok && selection != 0 &&
            other_mask < ALL && other_mask != selection && other_decoded.is_some() &&
            matches_snapshot(other, Identity { key: other_key, body: other_body, ..current }),
        !skip_ok ==> selected.work == Work::ValidatePackage,
{
    let candidate = if header_accepts(header, current) { decoded } else { None };
    let receipt = partial_receipt(other, current, other_key, other_body, other_mask, selection, other_decoded);
    select_warnings(cache_reads_enabled, skip_ok, selection, candidate, receipt, fresh)
}

} // verus!
