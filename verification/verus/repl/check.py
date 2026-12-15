"""Project the REPL's publication guards, source choice and unload decisions."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def unique(source, pattern):
    hits = re.findall(pattern, source, re.S)
    if len(hits) != 1:
        sys.exit(f"review REPL source boundary {pattern!r}")
    return hits[0]


def once(source, old, new):
    if source.count(old) != 1:
        sys.exit(f"review REPL operation {old!r}")
    return source.replace(old, new)


def project(here):
    base = here.parents[2] / "kio-rs/src/repl_core"
    session = (base / "session.rs").read_text(encoding="utf-8")
    commands = (base / "commands.rs").read_text(encoding="utf-8")
    expr = (base / "expr_query.rs").read_text(encoding="utf-8")
    source = unique(session, r"let contents = ([^;]+);\s*\(path.clone\(\), contents.to_owned\(\)\)")
    unique(session, r"tree\s*\.analysis\s*\.sources\s*\.iter\(\)\s*\.map\(\|\(path, text\)\|")
    unique(session, r"SourceOverlay::complete\(tree.root.clone\(\), files\)")
    for wrap in ["wrap", "pure_wrap"]:
        unique(expr, rf"session.query_sources\(&module_file, &{wrap}.source\)")
    if "session.source_overlay()" in expr:
        sys.exit("expression analysis must read the successful check")
    unique(expr, r"overlay.insert\(module_file.clone\(\), ordinary_wrap.source.clone\(\)\);")
    refresh = unique(session, r"pub fn refresh\(&mut self\) -> Result<\(\), AnalysisFailure> \{(.*?)\n    \}")
    refresh = once(refresh, "*self", "*session")
    refresh = once(refresh, "self.refreshed()", "next")

    # Leave the control flow and assignment in place. Abstract the
    # diagnostic strings, compiler results and successfully staged state.
    load = unique(commands, r"fn cmd_load\(.*?let surface = surface_module_path\(&key\);(.*?)// Report what was loaded")
    load = once(load, "session.refreshed()", "analysis")
    load = once(load, "candidate.module_file(&key)", "target")
    load = once(load, "candidate.plan_load(&key)", "plan")
    load = once(load, "candidate.commit_load(&key, &staged);", "candidate = staged;")
    for pattern, replacement in [
        (r"Err\(failure\) => \{\s*return format!\(.*?\n            \);\s*\}", "Err(_) => return false,"),
        (r"let known = candidate.package_module_paths\(\);.*?return hint_for\(msg, \"load\", arg\);", "return false;"),
        (r"Err\(msg\) => return msg,", "Err(_) => return false,"),
    ]:
        diagnostic = unique(load, pattern)
        if "*session" in diagnostic or "session." in diagnostic:
            sys.exit("review side effects in REPL load diagnostic")
        load = once(load, diagnostic, replacement)
    retain = unique(session, r"self.loaded.retain\(\|path, entry\| (match .*?)\);")
    retain = once(retain, "&mut entry.kind", "kind")
    retain = once(retain, "owners.remove(path)", "owner")
    template = (here / "session.rs.in").read_text(encoding="utf-8")
    for key, value in [("SOURCE", source), ("REFRESH", refresh), ("LOAD", load), ("RETAIN", retain)]:
        template = once(template, key, value)
    return template


def verify(directory, name, source, negative=False):
    path = directory / f"{name}.rs"
    path.write_text(source, encoding="utf-8")
    result = subprocess.run([sys.argv[1], "--edition", "2024", "--crate-type=lib", path],
                            text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if negative:
        valid = result.returncode != 0 and "postcondition not satisfied" in result.stdout
    else:
        valid = result.returncode == 0 and "5 verified, 0 errors" in result.stdout
    if not valid:
        sys.exit(f"unexpected proof result for {name}\n{result.stdout}")


def main():
    program = project(Path(__file__).resolve().parent)
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        verify(folder, "session", program)
        for name, old, new in [
            ("wrong_file", "path == module { wrapped }", "path != module { wrapped }"),
            ("publish_missing", "if target.is_none() {", "if target.is_none() { *session = candidate;"),
            ("drop_refresh", "*session = next?;", "let _ = next?;"),
            ("stale_owner", "*via = owner;", "let _ = owner;"),
        ]:
            verify(folder, name, once(program, old, new), True)
    print("Verified REPL source selection, inventory, refresh, load and implicit ownership.")


if __name__ == "__main__":
    main()
