"""Remove one source authority check at a time."""
from pathlib import Path
import sys

subject = Path(__file__).with_name("guard.rs").read_text()
out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
first = subject.index("    (forall |u: int| saved.contains_key(u)")
second_comment = subject.index("    // Conversely every currently open", first)
second = subject.index("    && (forall |u: int| open.contains_key(u)", second_comment)
end = subject.index("\n}\n", second)
variants = {
    "missing_inventory_size": subject.replace("disk.dom().len() == sources.dom().len()", "true"),
    "missing_closed_bytes": subject.replace("disk[p] == sources[p]", "true"),
    "missing_saved_to_open": subject[:first] + "    true\n" + subject[second_comment:],
    "missing_open_to_saved": subject[:second] + "    && true" + subject[end:],
}
for name, text in variants.items():
    (out / (name + ".rs")).write_text(text)
