from pathlib import Path
import re
import sys

repo = Path(sys.argv[1])
source = (repo / "kio-rs/src/lsp/state.rs").read_text()
snapshot = (repo / "kio-rs/src/lsp/snapshot.rs").read_text()
where = Path(sys.argv[2])
where.mkdir(parents=True, exist_ok=True)

def extract(owner, method):
    matches = re.findall(r"^    pub fn " + method + r"\(.*?^    }", owner, re.S | re.M)
    assert len(matches) == 1, (method, len(matches))
    return matches[0]

document = extract(source, "document")
assert document.count("-> Option<&OpenDocument> {") == 1
document = document.replace(
    "-> Option<&OpenDocument> {",
    """-> (ret: Option<&OpenDocument>)
        requires btree_map_wf(&self.documents),
        ensures
            ret is Some <==> self.documents@.contains_key(*uri),
    {""",
    1,
)
focus = extract(source, "focused_worker_result_is_obsolete")
assert focus.count("-> bool {") == 1
assert extract(snapshot, "id").count("-> SnapshotId {") == 1
focus = focus.replace(
    "-> bool {",
    """-> (obsolete: bool)
        requires
            btree_map_wf(&self.documents),
            btree_map_wf(&self.focused_by_uri),
        ensures
            !self.documents@.contains_key(*uri) ==> obsolete,
            !self.focused_by_uri@.contains_key(*uri) ==> obsolete,
            self.focused_by_uri@.contains_key(*uri) && *file_path != *self.focused_by_uri@[*uri].file_path ==> obsolete,
            self.focused_by_uri@.contains_key(*uri)
                && snapshot.id_model() < self.focused_by_uri@[*uri].freshness_watermark
                ==> obsolete,
    {""",
    1,
)
watermark = "            || snapshot.id() < focused.freshness_watermark\n"
assert focus.count(watermark) == 1
for name, check in [("original", focus), ("negative", focus.replace(watermark, ""))]:
    text = r"""
use std::collections::BTreeMap;
use vstd::prelude::*;
use vstd::std_specs::btree::{btree_map_wf, group_btree_axioms};

verus! {
broadcast use group_btree_axioms;

type Uri = u64;
type Path = u64;
type SnapshotId = u64;

struct OpenDocument { version: i32 }
impl OpenDocument {
    VERSION_GETTER
}

struct Snapshot { id: SnapshotId, versions: BTreeMap<Uri, i32> }
impl Snapshot {
    spec fn id_model(&self) -> SnapshotId { self.id }

    ID_GETTER

    #[verifier::external_body]
    COVERS
}

struct FocusedAnalysisState { file_path: &'static Path, freshness_watermark: SnapshotId }
struct ServerState {
    documents: BTreeMap<Uri, OpenDocument>,
    focused_by_uri: BTreeMap<Uri, FocusedAnalysisState>,
}
impl ServerState {
    DOCUMENT

    FOCUS
}

fn main() {}
}
""".lstrip().replace("VERSION_GETTER",extract(source,"version").lstrip()).replace(
        "ID_GETTER",
        extract(snapshot, "id").replace(
            "-> SnapshotId {",
            "-> (id: SnapshotId) ensures id == self.id_model() {",
        ).lstrip(),
    ).replace("COVERS", extract(snapshot, "covers").lstrip()).replace(
        "DOCUMENT", document.lstrip()
    ).replace("FOCUS", check.lstrip())
    (where / (name + ".rs")).write_text(text.replace("    pub fn ", "    fn "))
print("Extracted the production focused-publication guard and watermark mutant.")
