"""Verify the worklist shared by typed fingerprints and force-lowering."""
from pathlib import Path
import subprocess
import sys
import tempfile


def once(s, old, new):
    if s.count(old) != 1:
        sys.exit(f"review typed dependency walk at {old!r}")
    return s.replace(old, new)


def extract(source):
    marker = "fn transitive_same_package_deps("
    if source.count(marker) != 1:
        sys.exit("expected one module closure")
    body = source.split(marker)[1].split("{\n", 1)[1].split("\n}", 1)[0]
    body = once(body, """    #[cfg(test)]
    typed_cache_work_counters::record_reachability_root();""", "")
    # Expand the singleton constructor and the two loop headers to
    # expose the pre-pop state and a position in the borrowed edge list.
    body = once(body, "BTreeSet::from([module_path.clone()]);",
                "BTreeSet::new(); visited.insert(module_path.clone());")
    body = once(body, "while let Some(current) = pending.pop() {", """\
assert(visited@ =~= Set::empty().insert(root));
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
        assert(visited@.contains(current));""")
    body = once(body, "for dep in deps {", """\
let mut i = 0;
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
                i += 1;""")
    return once(body, """        }
    }
    visited.remove(module_path);""", """        }
        proof {
            vstd::set_lib::lemma_len_subset(visited@, g.dom());
            if !(visited@ =~= old) {
                let y = choose|y: usize| #[trigger] visited@.contains(y) && !old.contains(y);
                old.lemma_subset_not_in_lt(visited@, y);
            }
        }
    }
    assert(closed(g, visited@));
    visited.remove(module_path);""")


def verify(verus, work, name, proof, failure=None):
    target = work / f"{name}.rs"
    target.write_text(proof, encoding="utf-8")
    result = subprocess.run(
        [verus, "--edition", "2024", "--crate-type=lib", target],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    )
    lines = result.stdout.splitlines()
    if failure:
        if (result.returncode == 0 or f"error: {failure}" not in lines
                or "verification results:: 5 verified, 1 errors" not in lines):
            sys.exit(f"{name} must fail for {failure}\n{result.stdout}")
    elif result.returncode or "verification results:: 6 verified, 0 errors" not in lines:
        sys.exit(f"expected six dependency checks\n{result.stdout}")


def main():
    here = Path(__file__).resolve().parent
    source = (here.parents[2] / "kio-rs/src/cmd/check.rs").read_text(encoding="utf-8")
    proof = once((here / "walk.rs.in").read_text(encoding="utf-8"), "WALK", extract(source))
    invariant = "invariant not satisfied at end of loop body"
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        verify(sys.argv[1], work, "walk", proof)
        for name, old, new, failure in (
            ("drop_pending", "pending.push(dep.clone());", "", invariant),
            ("first_only", "if visited.insert", "if i == 1 && visited.insert", invariant),
            ("include_root", "visited.remove(module_path);", "", "postcondition not satisfied"),
            ("skip_direct", "inputs.restrict(deps).insert(root, inputs[root])",
             "inputs.restrict(deps)", "assertion failed"),
        ):
            verify(sys.argv[1], work, name, once(proof, old, new), failure)
    print("Verified typed dependency closure, force-lowering and retained inputs.")


if __name__ == "__main__":
    main()
