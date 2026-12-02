"""Extract editor work admission and replacement decisions for native controls."""
from pathlib import Path
import re
import sys


repo, target = map(Path, sys.argv[1:3])
source = repo / "kio-rs/src/lsp"
worker = (source / "worker.rs").read_text()
snapshot = (source / "snapshot.rs").read_text()

def extract(start, text):
    matches = re.findall(r"^" + start + r".*?^}", text, re.S | re.M)
    assert len(matches) == 1, start
    return matches[0]

scheduler = "\n\n".join([
    "use std::path::PathBuf;\nuse super::*;",
    '#[derive(Debug, Clone, PartialEq, Eq)]\n' + extract(r"pub struct FocusedAnalysis \{", worker),
    "#[derive(Clone)]\n" + extract(r"struct CancellationEntry \{", worker),
    extract(r"impl CancellationEntry \{", worker),
    extract(r"fn requests_substitute\(", worker),
    (Path(__file__).with_name("scheduling_harness.rs")).read_text(),
])
mutations = {
    "original": (None, None, None),
    "ignored_root": ("schedule", "&& self.package_root == request.package_root", ""),
    "ignored_focus": ("schedule", "&& self.focus == request.focus", ""),
    "ignored_generation": ("snapshot", "&& self.editor_revision == other.editor_revision", ""),
    "canceled_work": ("schedule", "!self.token.is_cancelled()", "true"),
    "cross_root_replacement": ("schedule", "left.package_root == right.package_root && ", ""),
}
for name, (owner, old, new) in mutations.items():
    out = target / name
    out.mkdir(parents=True, exist_ok=True)
    pattern = scheduler if owner == "schedule" else snapshot
    if owner:
        assert pattern.count(old) == 1, name
        pattern = pattern.replace(old, new)
    (out / "schedule.rs").write_text(pattern if owner == "schedule" else scheduler)
    (out / "snapshot.rs").write_text(pattern if owner == "snapshot" else snapshot)
    (out / "cancel.rs").write_bytes((source / "cancel.rs").read_bytes())
    (out / "control.rs").write_text("""#![allow(dead_code)]
extern crate self as lsp_types;
pub type Uri = u8;
mod cancel;
mod schedule;
mod snapshot;
use cancel::CancellationToken;
use snapshot::{Snapshot, SnapshotIdGen};
fn main() { schedule::check(); }
""")
