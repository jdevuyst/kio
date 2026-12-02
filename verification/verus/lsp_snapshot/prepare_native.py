from pathlib import Path
import hashlib
import re
import subprocess
import sys

repo = Path(sys.argv[1])
receipt = Path(sys.argv[2])
harness = Path(__file__).with_name("native_harness.rs")
state = (repo / "kio-rs/src/lsp/state.rs").read_text()
snapshot = (repo / "kio-rs/src/lsp/snapshot.rs").read_bytes()
trailer = b"""\n// Supplies exactly assigned IDs without linking the worker allocator.\nimpl SnapshotId {\n    pub(crate) fn from_pilot(id: u64) -> Self { Self(id) }\n}\n"""
methods = {}
for method in ("document", "entry_covers_uri", "entry_sources_are_current", "analysis", "snapshot", "version", "text"):
    matches = re.findall(r"^    (?:pub fn |fn )" + method + r"\(.*?^    }", state, re.S | re.M)
    assert len(matches) == 1, (method, len(matches))
    methods[method] = matches[0]
methods["entry_sources_are_current"] = methods["entry_sources_are_current"].replace("    fn ", "    pub(super) fn ", 1)

original = methods["entry_sources_are_current"]
first_site = "            && entry.snapshot.versions().iter().all("
second_site = "            && open_sources.iter().all("
assert original.count(first_site) == original.count(second_site) == 1
first = original.index(first_site)
second = original.index(second_site)
variants = [
    ("original", original),
    ("missing_open_to_saved", original[:second] + "    }"),
    ("missing_saved_to_open", original[:first] + original[second:]),
]

for folder, entry_sources in variants:
    (receipt / folder).mkdir(parents=True, exist_ok=True)
    (receipt / folder / "harness.rs").write_bytes(harness.read_bytes())
    (receipt / folder / "snapshot.rs").write_bytes(snapshot + trailer)
    (receipt / folder / "owner.rs").write_text(
        "use super::*;\n"
        + "impl OpenDocument {\n" + methods["version"] + "\n" + methods["text"] + "\n}\n"
        + "impl StoredAnalysis {\n" + methods["snapshot"] + "\n" + methods["analysis"] + "\n}\n"
        + "impl ServerState {\n" + methods["document"] + "\n" + methods["entry_covers_uri"] + "\n"
        + entry_sources + "\n}\n"
    )
rev = subprocess.check_output(["git", "-C", repo, "rev-parse", "HEAD"], text=True).strip()
print("Production revision:", rev)
print("Whole state.rs SHA256:", hashlib.sha256(state.encode()).hexdigest())
print("Whole snapshot.rs SHA256:", hashlib.sha256(snapshot).hexdigest())
