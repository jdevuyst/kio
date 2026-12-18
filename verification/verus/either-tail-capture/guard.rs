use std::collections::HashMap;
use vstd::prelude::*;
use vstd::std_specs::hash::hash_map_wf;

verus! {

type NameId = u64;
type NodeId = u64;
type Scope = Map<NameId, NodeId>;
type Reads = Set<NodeId>;

struct Name(NameId);
impl Name {
    fn as_str(&self) -> (name: &NameId)
        ensures *name == self.0
    {
        &self.0
    }
}

struct Node(NodeId);
enum CallArg { Value(Node), Type }
enum Type { Unit {}, Sum { left: Box<Type>, right: Box<Type> }, Other(NodeId) }

struct Signature { names: Vec<NameId> }
impl Signature {
    fn value_param_names(&self) -> impl Iterator<Item = &NameId> {
        self.names.iter()
    }
}

// The executable correspondence for this adapter is stationary node identity.
// Distinct live nodes must map to distinct IDs.
#[verifier::external_body]
fn node_id(node: &Node) -> (id: NodeId)
    ensures id == node.0
{
    node.0
}

pub struct Active(pub HashMap<NameId, NodeId>);
impl View for Active {
    type V = Scope;
    open spec fn view(&self) -> Scope { self.0@ }
}

impl Active {
    #[verifier::external_body]
    fn remove_entry(&mut self, name: &NameId) -> (entry: Option<(NameId, NodeId)>)
        ensures
            final(self)@ == old(self)@.remove(*name),
            entry == if old(self)@.contains_key(*name) {
                Some((*name, old(self)@[*name]))
            } else { None },
    {
        self.0.remove_entry(name)
    }

    #[verifier::external_body]
    fn extend(&mut self, entry: Option<(NameId, NodeId)>)
        ensures final(self)@ == match entry {
            Some((name, tail)) => old(self)@.insert(name, tail),
            None => old(self)@,
        },
    {
        self.0.extend(entry)
    }

    #[verifier::external_body]
    fn extend_all(&mut self, entries: Vec<(NameId, NodeId)>)
        ensures
            final(self)@ == old(self)@.union_prefer_right(entries_view(entries@)),
    {
        self.0.extend(entries)
    }

    #[verifier::external_body]
    fn insert(&mut self, name: NameId, node: NodeId) -> (previous: Option<NodeId>)
        ensures
            final(self)@ == old(self)@.insert(name, node),
            previous == if old(self)@.contains_key(name) {
                Some(old(self)@[name])
            } else { None },
    {
        self.0.insert(name, node)
    }

    #[verifier::external_body]
    fn remove(&mut self, name: NameId)
        ensures final(self)@ == old(self)@.remove(name),
    {
        self.0.remove(&name);
    }

    #[verifier::external_body]
    fn get(&self, name: &NameId) -> (node: Option<&NodeId>)
        ensures node == if self@.contains_key(*name) {
            Some(&self@[*name])
        } else { None },
    {
        self.0.get(name)
    }
}

spec fn entries_view(entries: Seq<(NameId, NodeId)>) -> Scope
    decreases entries.len()
{
    if entries.len() == 0 {
        Map::empty()
    } else {
        entries_view(entries.drop_last()).insert(entries.last().0, entries.last().1)
    }
}

struct Scan {
    active: Active,
    captures: HashMap<NodeId, bool>,
    trace: Ghost<Seq<(NodeId, Scope)>>,
}

impl Scan {
    // Compositional child contract. One trace event records the incoming
    // scope. A child marks its semantic observations and preserves flags
    // for other nodes. A tracked ancestor is outside its descendant tree.
    #[verifier::external_body]
    fn visit(&mut self, child: &Node)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@.push((child.0, old(self).active@)),
            forall|name: NameId| old(self).active@.contains_key(name)
                ==> final(self).captures@.contains_key(old(self).active@[name]),
            forall|name: NameId| old(self).active@.contains_key(name) ==>
                #[trigger] final(self).captures@[old(self).active@[name]] == (
                    old(self).captures@[old(self).active@[name]]
                        || reads(child.0, old(self).active@).contains(old(self).active@[name])
                ),
    {
        unimplemented!()
    }

    fn visit_path(&mut self, segment: Option<&Name>)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@,
            final(self).captures@ == match segment {
                Some(segment) if old(self).active@.contains_key(segment.0) =>
                    old(self).captures@.insert(old(self).active@[segment.0], true),
                _ => old(self).captures@,
            },
    {
        /* PRODUCTION_PATH */
    }

    fn visit_function(&mut self, sig: &Signature, body: &Node)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@
                .push((body.0, old(self).active@.remove_keys(sig.names@.to_set()))),
    {
        /* PRODUCTION_FUNCTION */
        assert(self.active@ =~= old(self).active@);
    }

    // Adapter for Iterator::filter_map and collect over value_param_names.
    // The production expression is included verbatim.
    #[verifier::external_body]
    fn mask_parameters(&mut self, sig: &Signature) -> (shadowed: Vec<(NameId, NodeId)>)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@.remove_keys(sig.names@.to_set()),
            entries_view(shadowed@) == old(self).active@.restrict(sig.names@.to_set()),
            final(self).trace@ == old(self).trace@,
    {
        /* PRODUCTION_MASK */
        shadowed
    }

    fn visit_callee(&mut self, callee: &Node)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@.push((callee.0, old(self).active@)),
    {
        /* PRODUCTION_CALLEE */
    }

    fn visit_argument(&mut self, arg: &CallArg)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == match arg {
                CallArg::Value(value) => old(self).trace@.push((value.0, old(self).active@)),
                CallArg::Type => old(self).trace@,
            },
    {
        /* PRODUCTION_ARGUMENT */
    }

    fn visit_let(&mut self, name: &Name, value: &Node, body: &Node)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@
                .push((value.0, old(self).active@))
                .push((body.0, old(self).active@.remove(name.0))),
    {
        /* PRODUCTION_LET */
        assert(self.active@ =~= old(self).active@);
    }

    fn visit_sequence(&mut self, value: &Node, body: &Node)
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@
                .push((value.0, old(self).active@))
                .push((body.0, old(self).active@)),
    {
        /* PRODUCTION_SEQUENCE */
    }

    fn visit_candidate(
        &mut self, expr: &Node, param: NameId, left: &Node, right: &Node,
    )
        requires hash_map_wf(&old(self).captures),
        ensures
            hash_map_wf(&final(self).captures),
            final(self).active@ == old(self).active@,
            final(self).trace@ == old(self).trace@
                .push((left.0, old(self).active@.insert(param, expr.0)))
                .push((right.0, old(self).active@.insert(param, expr.0))),
            final(self).captures@.contains_key(expr.0),
            final(self).captures@[expr.0] == (
                reads(left.0, old(self).active@.insert(param, expr.0)).contains(expr.0)
                || reads(right.0, old(self).active@.insert(param, expr.0)).contains(expr.0)
            ),
    {
        let ghost before = self.active@;
        /* PRODUCTION_CANDIDATE */
        assert(self.active@ =~= old(self).active@);
    }
}

uninterp spec fn reads(child: NodeId, incoming_scope: Scope) -> Reads;

uninterp spec fn captures_tail(continuation: NodeId) -> bool;
uninterp spec fn continuation_packet(continuation: NodeId) -> Option<(NameId, Seq<Node>)>;
uninterp spec fn is_immediate(node: NodeId) -> bool;

spec fn continuation_handlers(continuation: NodeId) -> (NodeId, NodeId) {
    let values = continuation_packet(continuation).unwrap().1;
    (values[1].0, values[2].0)
}

spec fn recognized(continuation: NodeId) -> bool {
    match continuation_packet(continuation) {
        Some((_, values)) => values.len() >= 3 && is_immediate(values[1].0) && is_immediate(values[2].0),
        None => false,
    }
}

// Project the unary binder, intrinsic classification and scrutinee check
// before either_chain_args reads the two handler positions.
#[verifier::external_body]
fn admitted_packet(node: &Node) -> (result: Option<(NameId, &Vec<Node>)>)
    ensures match result {
        Some((parameter, values)) => continuation_packet(node.0) == Some((parameter, values@)),
        None => continuation_packet(node.0).is_none(),
    }
{
    unimplemented!()
}

#[verifier::external_body]
fn handler_is_immediate_value(node: &Node) -> (result: bool)
    ensures result == is_immediate(node.0),
{
    unimplemented!()
}

fn value_arg(values: &Vec<Node>, slot: usize) -> (result: Option<&Node>)
    ensures
        result.is_some() == (slot < values@.len()),
        result matches Some(value) ==> *value == values@[slot as int],
{
    if slot < values.len() { Some(&values[slot]) } else { None }
}

fn either_handler_args(values: &Vec<Node>) -> (result: Option<(&Node, &Node)>)
    ensures
        result.is_some() == (values@.len() >= 3),
        result matches Some((left, right)) ==> (*left, *right) == (values@[1], values@[2]),
{
    /* PRODUCTION_HANDLER_ARGS */
}

fn immediate_either_continuation(node: &Node) -> (result: Option<(NameId, &Node, &Node)>)
    ensures
        result.is_some() == recognized(node.0),
        result matches Some((parameter, left, right)) ==>
            parameter == continuation_packet(node.0).unwrap().0
                && (left.0, right.0) == continuation_handlers(node.0),
{
    /* PRODUCTION_IMMEDIATE */
}

struct Recovery {
    either_tail_captures: HashMap<NodeId, bool>,
}

impl Recovery {
    spec fn consistent(&self) -> bool {
        hash_map_wf(&self.either_tail_captures) &&
        forall|key: NodeId| #[trigger] self.either_tail_captures@.contains_key(key) &&
            recognized(key) ==> self.either_tail_captures@[key] == captures_tail(key)
    }

    proof fn initialized(&self)
        requires
            hash_map_wf(&self.either_tail_captures),
            self.either_tail_captures@.dom().is_empty(),
        ensures self.consistent(),
    {}

    // Each row after a scan either survived unchanged or was computed
    // by scanning the handlers. The query proves it can reuse either.
    #[verifier::external_body]
    fn scan_from_empty(&mut self, node: &Node)
        requires
            old(self).consistent(),
            recognized(node.0),
        ensures
            hash_map_wf(&final(self).either_tail_captures),
            final(self).either_tail_captures@.contains_key(node.0),
            forall|key: NodeId| #[trigger] final(self).either_tail_captures@.contains_key(key)
                && recognized(key) ==>
                (old(self).either_tail_captures@.contains_key(key)
                    && final(self).either_tail_captures@[key] == old(self).either_tail_captures@[key])
                || final(self).either_tail_captures@[key] == captures_tail(key),
    {
        unimplemented!()
    }

    fn either_tail_is_captured(&mut self, continuation: &Node) -> (captured: bool)
        requires
            old(self).consistent(),
            recognized(continuation.0),
        ensures
            final(self).consistent(),
            captured == captures_tail(continuation.0),
    {
        /* PRODUCTION_QUERY */
    }

    fn can_flatten(&mut self, fr: &Node, right_ty: &Type) -> (flatten: bool)
        requires
            old(self).consistent(),
        ensures
            final(self).consistent(),
            flatten == (
                recognized(fr.0) && matches!(right_ty, Type::Sum { .. }) && !captures_tail(fr.0)
            ),
    {
        /* PRODUCTION_GUARD */
    }
}

// The projection records the arguments to arm_from_handler at each arm position.
type Arm<'ty> = (NodeId, Option<&'ty NameId>, &'ty Type);

spec fn expected_arms<'ty>(
    fl: (NodeId, Option<&'ty NameId>), fr: (NodeId, Option<&'ty NameId>),
    left_ty: &'ty Type, right_ty: &'ty Type,
) -> Seq<Arm<'ty>>
    decreases right_ty,
{
    let tail = match right_ty {
        Type::Sum { left, right } if recognized(fr.0) && !captures_tail(fr.0) => {
            let (inner_left, inner_right) = continuation_handlers(fr.0);
            expected_arms((inner_left, None), (inner_right, None), &**left, &**right)
        },
        _ => seq![(fr.0, fr.1, right_ty)],
    };
    seq![(fl.0, fl.1, left_ty)] + tail
}

impl Recovery {
    fn arm_from_handler<'ty>(
        &mut self, handler: &Node, binding: Option<&'ty NameId>, payload: &'ty Type,
    ) -> (arm: Arm<'ty>)
        requires old(self).consistent(),
        ensures
            final(self).consistent(),
            arm == (handler.0, binding, payload),
    {
        (handler.0, binding, payload)
    }

    fn collect_either_arms<'ty>(
        &mut self,
        left_handler: (&Node, Option<&'ty NameId>),
        right_handler: (&Node, Option<&'ty NameId>),
        left_ty: &'ty Type,
        right_ty: &'ty Type,
        arms: &mut Vec<Arm<'ty>>,
    )
        requires old(self).consistent(),
        ensures
            final(self).consistent(),
            final(arms)@ == old(arms)@ + expected_arms((left_handler.0.0, left_handler.1), (right_handler.0.0, right_handler.1), left_ty, right_ty),
        decreases right_ty,
    {
        let (fl, fl_binding) = left_handler;
        let (fr, fr_binding) = right_handler;
        /* PRODUCTION_COLLECT_ARMS */
    }
}

// Observe the binder, the body or callee passed to recursive recovery
// with its lexical environment, and the operands of any constructed call.
enum Literal {
    Unary(NameId, Node),
    Nullary(Node),
    Other,
}

struct Handler {
    node: Node,
    literal: Literal,
}

enum Value {
    Local(NameId),
    Recovered(NodeId),
}

enum Expr {
    Call { callee: Box<Value>, arg: Value },
    Direct(Value),
}

struct EnrichedArm { param: NameId, body: Expr }

struct ArmBuilder {
    locals: Vec<NameId>,
    fresh: Option<NameId>,
    calls: Ghost<Seq<(NodeId, Seq<NameId>)>>,
}

spec fn application(arm: EnrichedArm, f: Value, fresh: NameId) -> bool {
    arm.param == fresh && match arm.body {
        Expr::Call { callee, arg } => *callee == f && arg == Value::Local(fresh),
        _ => false,
    }
}

spec fn built(
    handler: &Handler, binding: Option<&NameId>, ty: &Type,
    arm: EnrichedArm, before: &ArmBuilder, after: &ArmBuilder,
) -> bool {
    let scope = before.locals@;
    let calls = before.calls@;
    let fresh = before.fresh.unwrap();
    if let Some(name) = binding {
        after.fresh.is_none() && after.calls@ == calls &&
            application(arm, Value::Local(*name), fresh)
    } else {
        match &handler.literal {
            Literal::Unary(param, body) =>
                after.fresh == before.fresh &&
                after.calls@ == calls.push((body.0, scope.push(*param))) &&
                arm.param == *param && arm.body == Expr::Direct(Value::Recovered(body.0)),
            Literal::Nullary(body) if matches!(ty, Type::Unit { .. }) =>
                after.fresh.is_none() && after.calls@ == calls.push((body.0, scope)) &&
                arm.param == fresh && arm.body == Expr::Direct(Value::Recovered(body.0)),
            _ => after.fresh.is_none() && after.calls@ == calls.push((handler.node.0, scope)) &&
                application(arm, Value::Recovered(handler.node.0), fresh),
        }
    }
}

fn enriched_local_path(name: &NameId) -> (v: Value)
    ensures v == Value::Local(*name),
{
    Value::Local(*name)
}

impl ArmBuilder {
    fn fresh_name(&mut self) -> (name: NameId)
        requires old(self).fresh.is_some(),
        ensures
            name == old(self).fresh.unwrap(),
            final(self).fresh.is_none(),
            final(self).locals@ == old(self).locals@,
            final(self).calls@ == old(self).calls@,
    {
        self.fresh.take().unwrap()
    }

    fn recover_expr(&mut self, node: &Node) -> (v: Value)
        ensures
            v == Value::Recovered(node.0),
            final(self).locals@ == old(self).locals@,
            final(self).fresh == old(self).fresh,
            final(self).calls@ == old(self).calls@.push((node.0, old(self).locals@)),
    {
        proof { self.calls@ = self.calls@.push((node.0, self.locals@)); }
        Value::Recovered(node.0)
    }

    fn build_arm(
        &mut self, handler: &Handler, binding: Option<&NameId>, payload_ty: &Type,
    ) -> (arm: EnrichedArm)
        requires old(self).fresh.is_some(),
        ensures
            final(self).locals@ == old(self).locals@,
            built(handler, binding, payload_ty, arm, old(self), final(self)),
    {
        /* PRODUCTION_ARM */
    }
}

fn main() {}
}
