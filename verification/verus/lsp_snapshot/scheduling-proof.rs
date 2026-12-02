use vstd::prelude::*;

verus! {

#[derive(Clone, Copy)]
struct Request {
    snapshot: u64,
    package_root: u64,
    focus: Option<u64>,
    priority: WorkPriority,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkPriority { Background, Foreground }

type Leases = Map<u64, Request>;
type Pending = Map<u64, (Request, u64)>;

spec fn same_scope(left: Request, right: Request) -> bool {
    left.package_root == right.package_root && left.focus == right.focus
}

proof fn requests_substitute(left: &Request, right: &Request) -> (agrees: bool)
    ensures agrees == same_scope(*left, *right),
{
    INSERT_SUBSTITUTE
}

proof fn complete(leases: Leases, snapshot_id: u64) -> (out: Leases)
    ensures out =~= leases.remove(snapshot_id),
{
    INSERT_COMPLETE
}

proof fn cancels_older(entry: Request, request: Request, focused: bool) -> (cancels: bool)
    ensures cancels == (entry.snapshot < request.snapshot
        && entry.package_root == request.package_root && (!focused || entry.focus == request.focus)),
{
    if focused { INSERT_FOCUSED_CANCEL } else { INSERT_PACKAGE_CANCEL }
}

proof fn register(old: Leases, req: Request, equivalent_observed: bool) -> (out: (bool, Leases))
    requires !old.contains_key(req.snapshot),
    ensures
        out.0 == !(req.priority == WorkPriority::Foreground && equivalent_observed),
        out.0 ==> out.1 =~= old.insert(req.snapshot, req),
        !out.0 ==> out.1 =~= old,
{
    INSERT_REGISTER
}

enum PendingMessage { Pending(Request, u64), CancelOlderOrEqual(u64, u64) }

proof fn debounce(old: Pending, message: PendingMessage) -> (out: Pending)
    ensures
        match message {
            PendingMessage::Pending(req, deadline) => out =~= old.insert(req.package_root, (req, deadline)),
            PendingMessage::CancelOlderOrEqual(root, cutoff) => {
                if old.contains_key(root) && old[root].0.snapshot <= cutoff {
                    out =~= old.remove(root)
                } else {
                    out =~= old
                }
            },
        },
        forall|root: u64| old.contains_key(root) && root != match message {
            PendingMessage::Pending(req, _) => req.package_root,
            PendingMessage::CancelOlderOrEqual(root, _) => root,
        } ==> #[trigger] out.contains_key(root) && out[root] == old[root],
{
    let mut pending = old;
    INSERT_DEBOUNCE
    pending
}

struct Work {
    current: Request,
    backlog: Seq<Request>,
    leases: Leases,
    canceled: Option<u64>,
}

proof fn merge_or_defer_work(old: Work, newer: Request) -> (next: Work)
    requires old.current.snapshot != newer.snapshot,
    ensures
        !same_scope(old.current, newer) ==> {
            &&& next.leases =~= old.leases
            &&& next.canceled.is_none()
            &&& (next.current == old.current && next.backlog =~= old.backlog.push(newer)
                || next.current == newer && next.backlog =~= old.backlog.push(old.current))
        },
        same_scope(old.current, newer) ==> {
            &&& next.backlog =~= old.backlog
            &&& if newer.snapshot > old.current.snapshot {
                &&& next.current == newer
                &&& next.leases =~= old.leases.remove(old.current.snapshot)
                &&& next.canceled == Some(old.current.snapshot)
            } else {
                &&& next.current == old.current
                &&& next.leases =~= old.leases.remove(newer.snapshot)
                &&& next.canceled.is_none()
            }
        },
{
    let mut current = old.current;
    let mut backlog = old.backlog;
    let mut leases = old.leases;
    let mut canceled = None;
    INSERT_MERGE
    Work { current, backlog, leases, canceled }
}

proof fn finish(old: Leases, snapshot_id: u64, result: Option<()>, sent: bool) -> (out: Leases)
    ensures
        if result.is_some() && sent { out =~= old } else { out =~= old.remove(snapshot_id) },
{
    let mut leases = old;
    INSERT_FINISH
    leases
}

proof fn receive(old: Leases, snapshot_id: u64) -> (out: Leases)
    ensures out =~= old.remove(snapshot_id),
{
    INSERT_RECEIVE
}

// A delivered result is still available for equivalent demand until its exact
// receipt, assuming no intervening cancellation or same-scope supersession.
proof fn sent_lease_survives_until_receive(old: Leases, id: u64, request: Request) -> (out: Leases)
    requires
        old.contains_key(id),
        id != request.snapshot,
        !old.contains_key(request.snapshot),
        request.priority == WorkPriority::Foreground,
    ensures out =~= old.remove(id),
{
    let sent = finish(old, id, Some(()), true);
    assert(sent.contains_key(id) && sent[id] == old[id]);
    // The existing source guard has already observed this candidate as equivalent.
    let (scheduled, after) = register(sent, request, true);
    assert(!scheduled && after.contains_key(id) && after[id] == old[id]);
    let received = receive(after, id);
    assert(!received.contains_key(id));
    assert forall|other: u64| old.contains_key(other) && other != id implies
        #[trigger] received.contains_key(other) && received[other] == old[other] by {};
    received
}

} // verus!
