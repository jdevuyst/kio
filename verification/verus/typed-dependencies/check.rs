//! Project the worklist shared by typed fingerprints and force-lowering.
use super::{Expect, LIB, Subject};
use crate::{Result, once, split};

fn extract(source: &str) -> Result<String> {
    let (_, function) = split(source, "fn transitive_same_package_deps(")?;
    let (_, rest) = function.split_once("{\n").ok_or("missing worklist body")?;
    let (body, _) = rest.split_once("\n}").ok_or("missing worklist end")?;
    // Expand the singleton and both loop headers to expose the pre-pop
    // stack and the current position in the borrowed edge list.
    let body = once(
        body,
        r##"    #[cfg(test)]
    typed_cache_work_counters::record_reachability_root();"##,
        "",
    )?;
    let body = once(
        &body,
        "BTreeSet::from([module_path.clone()]);",
        "BTreeSet::new(); visited.insert(module_path.clone());",
    )?;
    let body = once(
        &body,
        "while let Some(current) = pending.pop() {",
        r##"assert(visited@ =~= Set::empty().insert(root));
    assert(pending@ =~= seq![root]);
    while !pending.is_empty()
        invariant
            g == deps_by_module@, root == *module_path,
            btree_map_inv(deps_by_module), btree_set_inv(&visited),
            closed(g, g.dom()),
            visited@.contains(root),
            visited@.subset_of(g.dom()),
            forall|x: usize| #[trigger] visited@.contains(x) ==> reaches(g, root, x),
            forall|x: usize| #[trigger] pending@.contains(x) ==> visited@.contains(x),
            processed(g, visited@, pending@),
        decreases g.dom().len() - visited@.len(), pending@.len(),
    {
        let ghost old = visited@;
        let ghost all = pending@;
        let current = pending.pop().unwrap();
        let ghost tail = pending@;
        assert(all =~= tail.push(current));
        assert(all.contains(current));
        assert forall|x: usize| #[trigger] pending@.contains(x) implies visited@.contains(x) by {
            assert(tail.push(current).contains(x));
        }
        assert(processed(g, old, pending@.push(current)));
        assert(visited@.contains(current));"##,
    )?;
    let body = once(
        &body,
        "for dep in deps {",
        r##"let mut i = 0;
            while i < deps.len()
                invariant
                    btree_set_inv(&visited), g.dom().contains(current), g[current] == *deps,
                    closed(g, g.dom()), old.subset_of(visited@), visited@.contains(current),
                    visited@.subset_of(g.dom()), visited@.contains(root),
                    forall|x: usize| #[trigger] visited@.contains(x) ==> reaches(g, root, x),
                    forall|x: usize| #[trigger] pending@.contains(x) ==> visited@.contains(x),
                    tail.len() <= pending@.len(),
                    visited@ == old ==> pending@ == tail,
                    processed(g, visited@, pending@.push(current)),
                    i <= deps.len(),
                    forall|j: int| 0 <= j < i ==> visited@.contains(#[trigger] deps@[j]),
                decreases deps.len() - i,
            {
                let dep = &deps[i];
                proof { follow(g, root, current, *dep); }
                i += 1;"##,
    )?;
    let body = once(
        &body,
        r##"        }
    }
    visited.remove(module_path);"##,
        r##"        }
        proof {
            vstd::set_lib::lemma_len_subset(visited@, g.dom());
            if !(visited@ =~= old) {
                let y = choose|y: usize| #[trigger] visited@.contains(y) && !old.contains(y);
                old.lemma_subset_not_in_lt(visited@, y);
            }
        }
    }
    assert(closed(g, visited@));
    visited.remove(module_path);"##,
    )?;
    Ok(body)
}

pub(super) fn check(subject: &Subject) -> Result {
    let walk = extract(&subject.source("cmd/check.rs")?)?;
    let proof = once(&subject.template("walk.rs.in")?, "WALK", &walk)?;
    subject.verify("walk", &proof, LIB, Expect::Verified(6))?;
    let invariant = "error: invariant not satisfied at end of loop body";
    for (name, old, new, failure) in [
        ("drop_pending", "pending.push(dep.clone());", "", invariant),
        (
            "first_only",
            "if visited.insert",
            "if i == 1 && visited.insert",
            invariant,
        ),
        (
            "include_root",
            "visited.remove(module_path);",
            "",
            "error: postcondition not satisfied",
        ),
        (
            "skip_direct",
            "inputs.restrict(deps).insert(root, inputs[root])",
            "inputs.restrict(deps)",
            "error: assertion failed",
        ),
    ] {
        subject.verify(
            name,
            &once(&proof, old, new)?,
            LIB,
            Expect::Rejected(&[failure, "verification results:: 5 verified, 1 errors"]),
        )?;
    }
    Ok(())
}
