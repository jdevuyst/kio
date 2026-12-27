use vstd::prelude::*;

verus! {

// bucket is production Eq/Hash identity. Distinct presentations can share it.
struct Key { bucket: int, presentation: int }
struct Input { precomputed: bool, key: Option<Key> }
struct Plan {
    inputs: Seq<Input>,
    unique: Seq<(int, Option<Key>)>,
    choices: Seq<Option<int>>,
    table: Map<int, (Key, int)>,
}
type Guard = spec_fn(Key, Key) -> bool;

spec fn selected(p: Plan, i: int, guard: Guard) -> bool {
    let x = p.inputs[i];
    match p.choices[i] {
        None => x.precomputed,
        Some(j) => {
            let (owner, key) = p.unique[j];
            &&& !x.precomputed
            &&& 0 <= j < p.unique.len()
            &&& 0 <= owner <= i
            &&& (owner == i || match (x.key, key) {
                (Some(a), Some(b)) => a.bucket == b.bucket && guard(a, b),
                _ => false,
            })
        }
    }
}

spec fn valid(p: Plan, guard: Guard) -> bool {
    &&& p.choices.len() == p.inputs.len()
    &&& forall |i:int| 0 <= i < p.inputs.len() ==> #[trigger] selected(p, i, guard)
    &&& forall |j:int| 0 <= j < p.unique.len() ==> {
        let (owner, key) = #[trigger] p.unique[j];
        &&& 0 <= owner < p.inputs.len()
        &&& !p.inputs[owner].precomputed && p.inputs[owner].key == key
        &&& p.choices[owner] == Some(j)
    }
    &&& forall |b:int| #[trigger] p.table.contains_key(b) ==> {
        let (key, j) = p.table[b];
        &&& key.bucket == b && 0 <= j < p.unique.len()
        &&& p.unique[j].1 == Some(key)
    }
    &&& forall |i:int| 0 <= i < p.inputs.len() ==> {
        let x = #[trigger] p.inputs[i];
        if !x.precomputed && x.key.is_some() {
            let b = x.key.unwrap().bucket;
            p.table.contains_key(b) && p.unique[p.table[b].1].0 <= i
        } else { true }
    }
}

proof fn initial(guard: Guard) -> (p: Plan)
    ensures valid(p, guard), p.inputs.len() == 0,
{
    Plan { inputs: Seq::empty(), unique: Seq::empty(), choices: Seq::empty(), table: Map::empty() }
}

spec fn get(table: Map<int, (Key,int)>, k: Key) -> Option<(Key,int)> {
    if table.contains_key(k.bucket) { Some(table[k.bucket]) } else { None }
}

// Rust HashMap::insert updates the value and keeps the original stored key
// when an equal key already exists.
spec fn insert(table: Map<int, (Key,int)>, k: Key, j: int) -> Map<int, (Key,int)> {
    let stored = if table.contains_key(k.bucket) { table[k.bucket].0 } else { k };
    table.insert(k.bucket, (stored, j))
}

// The Rust driver inserts the production loop's selection and updates here.
// An arbitrary old prefix represents all possible earlier cache collisions.
proof fn step(old: Plan, ob: Input, guard: Guard) -> (p: Plan)
    requires valid(old, guard),
    ensures
        valid(p, guard),
        p.inputs == old.inputs.push(ob),
        p.choices.take(old.choices.len() as int) == old.choices,
        p.unique.take(old.unique.len() as int) == old.unique,
        forall |b:int| #[trigger] old.table.contains_key(b) ==>
            p.table.contains_key(b) && p.table[b] == old.table[b],
{
    let ob_index = old.inputs.len() as int;
    let mut unique_by_key = old.table;
    let mut unique = old.unique;
    let mut obligation_unique_indices = old.choices;
    INSERT_PRODUCTION_STEP
    let p = Plan {
        inputs: old.inputs.push(ob), unique, choices: obligation_unique_indices,
        table: unique_by_key,
    };
    assert(p.choices.take(old.choices.len() as int) =~= old.choices);
    assert(p.unique.take(old.unique.len() as int) =~= old.unique);
    assert forall |i:int| 0 <= i < p.inputs.len() implies #[trigger] selected(p, i, guard) by {
        if i < ob_index {
            assert(selected(old, i, guard));
        }
    }
    p
}

// Enumerating all obligations in order composes the production step. The two
// invariants on unique jobs also determine the owner of the first outer fault.
proof fn plan_batch(xs: Seq<Input>, guard: Guard) -> (p: Plan)
    ensures p.inputs == xs, valid(p, guard),
    decreases xs.len(),
{
    if xs.len() == 0 {
        assert(xs =~= Seq::<Input>::empty());
        initial(guard)
    } else {
        let prefix = xs.drop_last();
        let previous = plan_batch(prefix, guard);
        let p = step(previous, xs.last(), guard);
        assert(prefix.push(xs.last()) =~= xs);
        p
    }
}

proof fn first_outer_error_is_its_owner(p: Plan, guard: Guard, i: int, j: int)
    requires
        valid(p, guard), 0 <= i < p.inputs.len(), p.choices[i] == Some(j),
        // Reaching i means this same failing computation wasn't selected before.
        forall |k:int| 0 <= k < i ==> #[trigger] p.choices[k] != Some(j),
    ensures 0 <= j < p.unique.len(), p.unique[j].0 == i,
{
    assert(selected(p, i, guard));
    let owner = p.unique[j].0;
    assert(p.choices[owner] == Some(j));
}

}
fn main() {}
