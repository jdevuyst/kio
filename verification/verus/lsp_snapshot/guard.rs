use vstd::prelude::*;

verus! {

// Identity atoms stand for package paths, resolved targets, exact bytes and URIs.
// This models the strictly current-source guard, not stale-good navigation.
pub struct Open {
    pub path: int,
    pub target: int,
    pub version: int,
    pub text: int,
}

pub struct Saved {
    pub path: int,
    pub target: int,
    pub version: int,
}

pub open spec fn relevant_source_agreement(
    sources: Map<int, int>, saved: Map<int, Saved>, open: Map<int, Open>,
) -> bool {
    // Each captured overlay has an identity, and if the analysis read it,
    // the same URI/path/version/bytes must still be open.
    (forall |u: int| saved.contains_key(u) ==>
        (!sources.contains_key(saved[u].path) ||
            (open.contains_key(u) && open[u].path == saved[u].path &&
            open[u].target == saved[u].target &&
             open[u].version == saved[u].version && open[u].text == sources[saved[u].path])))
    // Conversely every currently open source read by the analysis must have
    // been the same overlay when that analysis was scheduled.
    && (forall |u: int| open.contains_key(u) && sources.contains_key(open[u].path) ==>
        saved.contains_key(u) && saved[u].path == open[u].path &&
            saved[u].target == open[u].target &&
        saved[u].version == open[u].version && sources[open[u].path] == open[u].text)
}

// No relevant open overlay may silently change path, version or contents;
// a newly opened analyzed file and a closed captured file both fail.
pub proof fn accepted_overlay_is_exact(
    sources: Map<int, int>, saved: Map<int, Saved>, open: Map<int, Open>, u: int,
)
    requires relevant_source_agreement(sources, saved, open),
    ensures
        saved.contains_key(u) && sources.contains_key(saved[u].path) ==>
            open.contains_key(u) && open[u].path == saved[u].path &&
            open[u].target == saved[u].target &&
            open[u].version == saved[u].version && open[u].text == sources[saved[u].path],
        open.contains_key(u) && sources.contains_key(open[u].path) ==>
            saved.contains_key(u) && saved[u].path == open[u].path &&
            saved[u].target == open[u].target &&
            saved[u].version == open[u].version && sources[open[u].path] == open[u].text,
{}

// A fresh analysis sees the live overlay where present and matching disk
// bytes elsewhere. Disk freshness and path uniqueness are premises supplied by
// the caller; the guard alone does not establish either one.
pub proof fn accepted_inputs_equal_fresh(
    sources: Map<int, int>, saved: Map<int, Saved>, open: Map<int, Open>,
    fresh: Map<int, int>,
)
    requires
        relevant_source_agreement(sources, saved, open),
        forall |u: int| open.contains_key(u) && sources.contains_key(open[u].path) ==>
            fresh.contains_key(open[u].path) && fresh[open[u].path] == open[u].text,
        forall |p: int| #[trigger] sources.contains_key(p) &&
            !(exists |u: int| open.contains_key(u) && open[u].path == p) ==>
            fresh.contains_key(p) && fresh[p] == sources[p],
    ensures forall |p: int| #[trigger] sources.contains_key(p) ==> fresh.contains_key(p) && fresh[p] == sources[p],
{
    assert forall |p: int| #[trigger] sources.contains_key(p) implies
        fresh.contains_key(p) && fresh[p] == sources[p] by {
        if exists |u: int| open.contains_key(u) && open[u].path == p {
            let u = choose |u: int| open.contains_key(u) && open[u].path == p;
            assert(open.contains_key(u) && open[u].path == p);
            assert(sources.contains_key(open[u].path));
            accepted_overlay_is_exact(sources, saved, open, u);
            assert(fresh.contains_key(open[u].path) && fresh[open[u].path] == open[u].text);
            assert(sources[open[u].path] == open[u].text);
        } else {
            assert(!(exists |u: int| open.contains_key(u) && open[u].path == p));
            assert(fresh.contains_key(p) && fresh[p] == sources[p]);
        }
    }
}

// Analysis determinism, source-closure completeness, and non-source inputs
// are explicit caller obligations. This consequence does not prove them.
pub proof fn reuse_equals_fresh_if_complete_and_deterministic(
    sources: Map<int, int>, fresh: Map<int, int>, compute: spec_fn(Map<int, int>) -> int,
)
    requires
        sources.dom() == fresh.dom(),
        forall |p: int| #[trigger] sources.contains_key(p) ==> fresh[p] == sources[p],
    ensures compute(sources) == compute(fresh),
{
    assert(sources =~= fresh);
}

// The current inventory and captured source map each contain one entry
// per path. A closed file can acquire a use without being an edit target.
pub open spec fn rename_inventory(
    sources: Map<int, int>, open: Map<int, Open>, disk: Map<int, int>,
) -> bool {
    disk.dom().len() == sources.dom().len()
    && (forall |p: int| #[trigger] disk.contains_key(p) ==>
        sources.contains_key(p) &&
        ((exists |u: int| open.contains_key(u) && open[u].path == p) || disk[p] == sources[p]))
}

// A fresh package read overlays the editor's bytes on the disk inventory.
// No freshness assumption about captured closed files is needed here.
pub proof fn rename_sees_fresh_inputs(
    sources: Map<int, int>, saved: Map<int, Saved>, open: Map<int, Open>,
    disk: Map<int, int>, fresh: Map<int, int>, compute: spec_fn(Map<int, int>) -> int,
)
    requires
        relevant_source_agreement(sources, saved, open),
        rename_inventory(sources, open, disk),
        fresh.dom() == disk.dom(),
        forall |u: int| open.contains_key(u) && disk.contains_key(open[u].path) ==>
            fresh[open[u].path] == open[u].text,
        forall |p: int| #[trigger] disk.contains_key(p) &&
            !(exists |u: int| open.contains_key(u) && open[u].path == p) ==>
            fresh[p] == disk[p],
    ensures
        sources == fresh,
        compute(sources) == compute(fresh),
{
    assert(disk.dom().subset_of(sources.dom())) by {
        assert forall |p: int| disk.dom().contains(p) implies sources.dom().contains(p) by {
            assert(disk.contains_key(p));
        }
    }
    vstd::set_lib::lemma_subset_equality(disk.dom(), sources.dom());
    assert forall |p: int| #[trigger] sources.contains_key(p) implies fresh[p] == sources[p] by {
        assert(disk.contains_key(p));
        if exists |u: int| open.contains_key(u) && open[u].path == p {
            let u = choose |u: int| open.contains_key(u) && open[u].path == p;
            accepted_overlay_is_exact(sources, saved, open, u);
            assert(fresh[open[u].path] == open[u].text);
        }
    }
    assert(sources =~= fresh);
}

pub open spec fn may_publish(snapshot: nat, latest: nat) -> bool { snapshot >= latest }

// Snapshot ordering applies within the same full or focused lifecycle, not
// between the two independent lanes.
pub proof fn newer_request_rejects_older(snapshot: nat, latest: nat)
    requires snapshot < latest,
    ensures !may_publish(snapshot, latest),
{}

} // verus!

fn main() {}
