//! Build exact graph shapes without depending on the local merge strategy.
use super::{Project, fs};

const CHECK: &str = "repo-lint/backend-api-stability";
const PROMOTE: &str = "Host-API-Stability-Transition: js evolving -> stable";
const DEMOTE: &str = "Host-API-Stability-Transition: js stable -> evolving";

fn fixture() -> Project {
    let p = Project::new();
    p.git(&["config", "user.name", "CI"]);
    p.git(&["config", "user.email", "ci@example.invalid"]);
    p.put("ci/checks/repo-lint/backend-api-stability.sh", "");
    p
}

fn output(p: &Project, args: &[&str]) -> String {
    let result = p.command("git").args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn commit(p: &Project, status: &str, message: &str, parents: &[&str]) -> String {
    let text = format!("# JS\n\n**Host API stability:** `{status}`\n");
    p.put("specs/backends/js.md", &text);
    p.put("docs/hosts/js.md", &text);
    p.git(&["add", "."]);
    let tree = output(p, &["write-tree"]);
    let mut args = vec!["commit-tree", &tree, "-m", message];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    let id = output(p, &args);
    p.git(&["update-ref", "HEAD", &id]);
    id
}

#[test]
fn merged_stability_carries_both_independent_promotions_through_unrelated_commits() {
    let p = fixture();
    let base = commit(&p, "evolving", "rollout", &[]);
    let a = commit(&p, "stable", &format!("branch a\n\n{PROMOTE}"), &[&base]);
    let b = commit(&p, "stable", &format!("branch b\n\n{PROMOTE}"), &[&base]);
    let demote_a = commit(&p, "evolving", &format!("demote a\n\n{DEMOTE}"), &[&a]);
    let joined = commit(&p, "stable", "combine", &[&a, &b]);
    let tip = commit(&p, "stable", "no edits", &[&joined]);
    let check = |code| p.test(&["run", CHECK, "--no-history"], code);
    check(0);
    commit(&p, "evolving", "partial demotion", &[&tip, &demote_a]);
    assert!(check(1).contains("transition trailers do not match"));
    commit(
        &p,
        "evolving",
        &format!("explicit demotion\n\n{DEMOTE}"),
        &[&tip, &demote_a],
    );
    check(0);
    let demote_both = commit(
        &p,
        "evolving",
        &format!("demote both\n\n{DEMOTE}"),
        &[&joined],
    );
    commit(&p, "evolving", "inherit demotion", &[&tip, &demote_both]);
    check(0);
}

#[test]
fn stability_requires_one_matching_footer_even_when_no_other_pages_changed() {
    let p = fixture();
    let base = commit(&p, "evolving", "rollout", &[]);
    let check = |code| p.test(&["run", CHECK, "--no-history"], code);
    for (status, message) in [
        ("stable", format!("change\n\n{PROMOTE}\n\nmore text")),
        ("stable", format!("change\n\n{PROMOTE}\n{PROMOTE}")),
        ("evolving", format!("no change\n\n{PROMOTE}")),
    ] {
        commit(&p, status, &message, &[&base]);
        assert!(check(1).contains("transition trailers do not match"));
    }
    commit(&p, "stable", &format!("change\n\n{PROMOTE}"), &[&base]);
    check(0);
    p.put(
        "docs/hosts/js.md",
        "# Host\n\n**Host API stability:** `evolving`\n",
    );
    assert!(check(1).contains("says stable but"));
    fs::remove_file(p.0.join("docs/hosts/js.md")).unwrap();
    assert!(check(1).contains("has no matching docs/hosts/js.md"));
}
