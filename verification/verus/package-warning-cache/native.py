"""Compare cold and warm diagnoses from the actual full and standalone CLIs."""

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path


MANIFEST = 'pkg app;\nbridge { api }\nbuild { cache "out/cache" }\n'


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def run(compiler, cwd, args, expected, report=None, event=None, timing=False, *, operational=None,
        report_scope=None, forbid_refresh=False):
    env = os.environ.copy()
    env.pop("KIO_DEBUG_TYPED_CACHE_ROOT", None)
    env.pop("KIO_DEBUG_CORPUS_WARNING_SCOPE", None)
    if report_scope is not None:
        env["KIO_DEBUG_CORPUS_WARNING_SCOPE"] = report_scope
    env["KIO_DEBUG_PACKAGE_CHECK_CACHE"] = "1"
    env["KIO_DEBUG_FRONTEND_TIMING"] = "1" if timing else "0"
    if report is None:
        env.pop("KIO_DEBUG_CORPUS_WARNING_REPORT", None)
    else:
        report.unlink(missing_ok=True)
        env["KIO_DEBUG_CORPUS_WARNING_REPORT"] = str(report)
    result = subprocess.run([compiler, *args], cwd=cwd, env=env, text=True, capture_output=True)
    require(result.returncode == expected,
            f"{compiler} {args}: expected {expected}, got {result.returncode}\n{result.stdout}{result.stderr}")
    trace = result.stderr.splitlines(keepends=True)
    events = [line for line in trace if line.startswith("package-check-cache ")]
    if forbid_refresh:
        require(not any(line.startswith("package-check-cache refreshed warnings:") for line in events),
                f"{args}: unexpectedly reused package validation\n{result.stderr}")
    if event == "disabled":
        require(not events, f"{args}: unexpectedly used the cache\n{result.stderr}")
    elif event is not None:
        require(any(line.startswith(f"package-check-cache {event}") for line in events),
                f"{args}: expected package-cache event {event!r}\n{result.stderr}")
    metrics = [line for line in trace if line.startswith("frontend-")]
    stderr = "".join(line for line in trace if line not in events and line not in metrics)
    record = None
    if report is not None:
        lines = report.read_text(encoding="utf-8").splitlines()
        require(len(lines) == 1, f"{args}: expected one warning record")
        record = json.loads(lines[0])
        require(record.pop("arguments") == list(args), f"{args}: report arguments did not reflect the invocation")
        require(record["package"] == "app" and Path(record["root"]).resolve() == cwd.resolve(),
                f"{args}: wrong report root or package")
        actual = {name: entries for name, entries in record["operational"].items() if entries}
        require(actual == (operational or {}), f"{args}: wrong operational inventory: {actual}")
    return (result.stdout, stderr, record), metrics


def location(root, path, spelling, *, after=""):
    source = (root / path).read_bytes()
    position = source.index(after.encode()) + len(after.encode()) if after else 0
    start = source.index(spelling.encode(), position)
    prefix = source[:start].decode("utf-8")
    return {
        "path": str(Path(path)), "span": {"start": start, "end": start + len(spelling.encode())},
        "line": prefix.count("\n") + 1, "column": len(prefix.rsplit("\n", 1)[-1]) + 1,
    }


def warning(root, path, name):
    return {
        **location(root, path, name), "documentation_link": None,
        "kind": "LocalBinding", "declaration": None,
        "message": f"unused binding `{name}`", "hint": f"Prefix `{name}` with `_`",
    }


def compare(compiler, root, report, wanted, *, first, options=()):
    code = 90 if wanted else 0
    args = ["check", *options]
    cold, _ = run(compiler, root, [*args, "--no-cache"], code, report, event="disabled")
    first_cached, _ = run(compiler, root, args, code, report, event=first)
    warm, _ = run(compiler, root, args, code, report, event="hit:")
    require(cold == first_cached == warm, f"{args}: cache changed the observable warning report")
    require(warm[2]["warnings"] == wanted, f"{args}: warning differs from source oracle\n{warm[2]}")
    default, _ = run(compiler, root, ["check"], 0, event="hit:")
    strict, _ = run(compiler, root, ["check", "--deny-warnings"], code, event="hit:")
    require(warm[:2] == default[:2] == strict[:2], "warning policy changed the human diagnostics")
    return warm


def header_bytes(entry):
    header, separator, body = entry.read_bytes().partition(b"\n")
    require(separator and body, f"missing cache header or body: {entry}")
    return header, body


def replace_header_field(entry, field):
    header, body = header_bytes(entry)
    header, count = re.subn(rb"(?<= )" + field + rb"=[^ ]+", field + b"=different", header)
    require(count == 1, f"could not change one {field!r} field")
    entry.write_bytes(header + b"\n" + body)


def app_source(*, used=False, shifted=False):
    note = "  // café\n    " if shifted else "  "
    last = "kept" if used else "()"
    return ("mod api;\nimport lib/provider { fn effect };\n"
            "pub fn run() -> . {\n" + note + "let kept = effect();\n  " + last + "\n}\n")


def check_native(full, prime, work):
    root = work / "app"
    root.mkdir()
    manifest = root / "app.pkg.kio"
    manifest.write_text(MANIFEST, encoding="utf-8")
    api = root / "api.kio"
    api.write_text(app_source(), encoding="utf-8")
    provider = work / "provider"
    provider.mkdir()
    (provider / "provider.pkg.kio").write_text("pkg provider;\n", encoding="utf-8")
    module = provider / "provider.kio"
    module.write_text("mod provider;\npub fn effect() -> . { () }\n", encoding="utf-8")
    (root / "lib.dep.kio").write_text(
        'dep lib;\nsource { path "../provider/provider.pkg.kio" }\n', encoding="utf-8")
    run(full, root, ["dep", "fetch"], 0)

    report = work / "warnings.jsonl"
    cache = root / "out/cache/package-check/app"
    wanted = [warning(root, "api.kio", "kept")]
    baseline = compare(full, root, report, wanted, first="first-write:")
    [entry] = sorted(cache.glob("*.bin"))
    _, warning_body = header_bytes(entry)

    # A selector requires a typed result. A valid package entry still supplies
    # its warnings. Losing only that entry retains the separate typed hits.
    checked, hits = run(full, root, ["check", "api"], 90, report, event="miss", timing=True)
    require(checked[:2] == baseline[:2] and checked[2] == baseline[2], "selector lost cached warnings")
    require(any("forced_modules=0 " in line and "package_check_skipped=0 " in line for line in hits),
            f"selector did not use a valid warning vector: {hits}")
    entry.unlink()
    checked, hits = run(full, root, ["check", "api"], 90, report, event="first-write:", timing=True)
    require(checked == baseline, "typed-module warning facts changed the package diagnostics")
    require(any("forced_modules=0 " in line and "typed_hits=2 " in line for line in hits),
            f"the selector did not reuse the two modules' warning facts: {hits}")

    # Populate typed entries while the already-cached package supplies the
    # warning vector. These typed entries contain no optional warning facts.
    typed_entries = list((root / "out/cache/typed").glob("*.bin"))
    require(typed_entries, "expected typed entries before repopulation")
    for typed_entry in typed_entries:
        typed_entry.unlink()
    checked, hits = run(full, root, ["check", "api"], 90, report, timing=True)
    require(checked == baseline, "rebuilding the typed modules changed cached warnings")
    require(any("forced_modules=2 " in line and "typed_misses=2 " in line for line in hits),
            f"the selector did not rebuild the typed modules: {hits}")
    entry.unlink()
    checked, hits = run(full, root, ["check", "api"], 90, report, event="first-write:", timing=True)
    require(checked == baseline, "regenerating missing facts changed the package diagnostics")
    require(any("forced_modules=2 " in line and "typed_hits=2 " in line for line in hits),
            f"typed hits without warning facts did not trigger fresh collection: {hits}")

    api.write_text(app_source(used=True), encoding="utf-8")
    clean = compare(full, root, report, [], first="miss")
    checked, hits = run(full, root, ["check", "api"], 0, report, event="miss", timing=True)
    require(checked == clean, "selector did not preserve the empty warning vector")
    require(any("forced_modules=0 " in line and "package_check_skipped=0 " in line for line in hits),
            f"selector treated a cached empty vector as a miss: {hits}")
    header, empty_body = header_bytes(entry)
    require(warning_body != empty_body, "nonempty and empty cases gave the same serialized body")
    entry.write_bytes(header + b"\n" + warning_body)
    compare(full, root, report, [], first="miss")

    api.write_text(app_source(), encoding="utf-8")
    compare(full, root, report, wanted, first="miss")
    api.write_text(app_source(shifted=True), encoding="utf-8")
    moved = warning(root, "api.kio", "kept")
    require(all(moved[key] != wanted[0][key] for key in ("span", "line", "column")),
            "offset control did not move the warning")
    compare(full, root, report, [moved], first="miss")

    # A provider edit begins affecting this package after materialization.
    module.write_text("mod provider;\npub fn effect() -> . { let unused = (); () }\n", encoding="utf-8")
    compare(full, root, report, [moved], first="hit:")
    run(full, root, ["dep", "fetch"], 0)
    wanted = [moved, warning(root, "lib/provider.kio", "unused")]
    compare(full, root, report, wanted, first="miss")

    original_header, _ = header_bytes(entry)
    manifest.write_text(MANIFEST + "// New manifest bytes.\n", encoding="utf-8")
    compare(full, root, report, wanted, first="miss")
    saved = entry.read_bytes()
    require(header_bytes(entry)[0] != original_header, "manifest edit kept the old cache key")
    manifest.write_text(MANIFEST.replace('"out/cache"', '()'), encoding="utf-8")
    run(full, root, ["check"], 90, report, event="disabled")
    require(entry.read_bytes() == saved, "cache-disabled manifest rewrote the entry")
    manifest.write_text(MANIFEST + "// New manifest bytes.\n", encoding="utf-8")

    replace_header_field(entry, b"compiler_cache_id")
    compare(full, root, report, wanted, first="miss")
    replace_header_field(entry, b"pipeline")
    compare(full, root, report, wanted, first="miss")
    compare(prime, root, report, wanted, first="first-write:")
    require(len(list(cache.glob("*.bin"))) == 2, "compilers did not keep separate phase entries")
    compare(full, root, report, wanted, first="hit:")

    # A fresh error after a successful publication outranks warning policy and
    # neither consumes nor overwrites the previously successful record.
    api.write_text(app_source() + "pub fn wrong() -> . { unknown }\n", encoding="utf-8")
    saved = entry.read_bytes()
    cold, _ = run(full, root, ["check", "--no-cache", "--deny-warnings"], 13, event="disabled")
    fresh, _ = run(full, root, ["check", "--deny-warnings"], 13)
    require(cold == fresh and entry.read_bytes() == saved, "failed check consumed a success entry")


def check_documentation(compiler, root):
    (root / "api").mkdir(parents=True)
    (root / "app.pkg.kio").write_text(MANIFEST, encoding="utf-8")
    provider = "api/lib.kio"
    (root / provider).write_text("mod api/lib;\npub(api) fn hidden() -> . { () }\n", encoding="utf-8")
    client = root / "api.kio"
    source = ("mod api;\nimport api/lib { fn hidden as renamed }\n\n"
              "/// Café [`renamed`], again [`renamed`].\n"
              "pub fn guide() -> . { () }\n")
    report = root.parent / (root.name + ".jsonl")

    def expected(declaration_note, import_note):
        return [
            {**location(root, provider, "hidden"), "documentation_link": declaration_note,
             "kind": "UnusedScopedDeclaration", "declaration": "hidden",
             "message": "scoped-public function `hidden` is unused by package code", "hint": None},
            {**location(root, "api.kio", "fn hidden as renamed"), "documentation_link": import_note,
             "kind": "UnusedImport", "declaration": None, "message": "unused import",
             "hint": "If you remove this import, update any documentation that uses it"},
        ]

    for text, first in ((source, "first-write:"), (source.replace("/// Café", "/// Further café"), "miss")):
        client.write_text(text, encoding="utf-8")
        note = location(root, "api.kio", "renamed", after="///")
        (_, stderr, _) = compare(compiler, root, report, expected(note, note), first=first)
        position = f"api.kio:{note['line']}:{note['column']}"
        require(stderr.count("documentation links here at " + position) == 2,
                "both unused-code diagnostics must locate the first documentation link")

        # Either diagnostic can survive on its own, including the import when no
        # declaration graph was requested. Full-cache fallback must match a fresh pass.
        for ignored, wanted in [
            (["unused-private-declaration", "unused-scoped-declaration"], expected(note, note)[1:]),
            (["unused-import"], expected(note, note)[:1]),
        ]:
            args = ["check", *(arg for kind in ignored for arg in ("--ignore-warning", kind))]
            for options, event in [(["--no-cache"], "disabled"), ([], "hit:")]:
                (_, shown, subset), _ = run(compiler, root, [*args, *options], 90, report,
                                            event=event, report_scope="operational-only")
                require(subset["warnings"] == wanted, f"{args}: filtered warning lost its link")
                require(shown.count("documentation links here at " + position) == 1,
                        f"{args}: filtered diagnostic must locate its link")

    # The provider path sorts before the client path. Only the declaration
    # can use that earlier same-module note; the import keeps its own link.
    original_provider = (root / provider).read_text(encoding="utf-8")
    (root / provider).write_text(original_provider + "/// See [`hidden`].\npub fn help() -> . { () }\n",
                                 encoding="utf-8")
    earlier = location(root, provider, "hidden", after="///")
    compare(compiler, root, report, expected(earlier, note), first="miss")
    (root / provider).write_text(original_provider, encoding="utf-8")

    client.write_text(source.replace("/// Café [`renamed`], again [`renamed`].", "/// Café."), encoding="utf-8")
    compare(compiler, root, report, expected(None, None), first="miss")
    client.write_text(source.replace("{ () }", "{ renamed() }"), encoding="utf-8")
    compare(compiler, root, report, [], first="miss")


def check_policy(compiler, root):
    root.mkdir()
    (root / "app.pkg.kio").write_text(MANIFEST, encoding="utf-8")
    (root / "api.kio").write_text(
        "mod api; host fn effect() -> .; pub fn run() -> . { let kept = effect(); () }\n",
        encoding="utf-8",
    )
    report = root.parent / f"{root.name}-warnings.jsonl"
    ignore_binding = ["--ignore-warning", "unused-binding"]
    ignore_write = ["--ignore-warning", "cache-write-failed"]
    wanted = [warning(root, "api.kio", "kept")]

    def check(args, expected, visible, event=None, operational=None):
        (_, stderr, record), _ = run(compiler, root, ["check", *args], expected, report,
                                     event=event, operational=operational)
        codes = re.findall(r"warning\[([^\]]+)\]:", stderr)
        require(codes == visible, f"{args}: wrong visible advisories: {codes}\n{stderr}")
        require(record["warnings"] == wanted, f"{args}: altered raw source inventory: {record}")

    # The first publication occurs with suppression enabled. Turning it off
    # must recover the same raw warning from the cached vector.
    check([*ignore_binding, "--no-cache"], 0, [], "disabled")
    check(ignore_binding, 0, [], "first-write:")
    check(ignore_binding, 0, [], "hit:")
    check([], 90, ["unused-binding"], "hit:")

    # Make the next cache write fail on any host by replacing its destination
    # directory with a file. The reporter still holds both raw inventories.
    cache = root / "out/cache/package-check/app"
    [entry] = list(cache.glob("*.bin"))
    entry.unlink()
    cache.rmdir()
    cache.write_text("blocks cache publication", encoding="utf-8")
    raw_write = {"cache_write": [{"package": "app"}]}
    check(ignore_binding, 90, ["cache-write-failed"], operational=raw_write)
    check(ignore_write, 90, ["unused-binding"], operational=raw_write)
    check([*ignore_binding, *ignore_write], 0, [], operational=raw_write)

def check_requested_cache(compiler, root):
    root.mkdir()
    (root / "app.pkg.kio").write_text(MANIFEST, encoding="utf-8")
    (root / "api.kio").write_text(
        "mod api; host fn effect() -> .; pub fn run() -> . { let kept = effect(); () }\n",
        encoding="utf-8",
    )
    ignored = ["--ignore-warning", "unused-binding"]
    wanted = [warning(root, "api.kio", "kept")]
    report = root.parent / f"{root.name}-requests.jsonl"

    # Start with a subset produced by normal user-facing suppression.
    run(compiler, root, ["check", *ignored], 0, event="first-write:")
    cache = root / "out/cache/package-check/app"
    [subset] = cache.glob("warnings-*/*.bin")
    valid_subset = subset.read_bytes()
    # This Postcard payload is incomplete, but its BLAKE3 checksum is correct.
    # A validated header alone cannot certify that this package checked.
    header, _ = header_bytes(subset)
    empty_digest = b"af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    header, replacements = re.subn(rb"(?<= body=)[0-9a-f]{64}", empty_digest, header)
    require(replacements == 1, "could not replace the partial receipt's body checksum")
    subset.write_bytes(header + b"\n")
    fresh, _ = run(compiler, root, ["check"], 90, report, event="first-write:", forbid_refresh=True)
    require(fresh[2]["warnings"] == wanted, "invalid partial receipt blocked fresh collection")
    [full] = cache.glob("*.bin")
    full.unlink()
    subset.write_bytes(valid_subset)
    checked, _ = run(compiler, root, ["check", "api"], 90, report, event="first-write:", forbid_refresh=True)
    require(checked == fresh, "a selector under a partial receipt changed the checked result")
    full.unlink()
    for flags, result, raw, event, scope in (
        (ignored, 0, [], "hit:", "operational-only"),
        (ignored, 0, wanted, "refreshed warnings:", None),
        ([], 90, wanted, "hit:", None),
        (ignored, 0, [], "hit:", "operational-only"),
    ):
        (_, stderr, record), _ = run(compiler, root, ["check", *flags], result, report,
                                     event=event, report_scope=scope)
        require(record["warnings"] == raw, f"source selection replayed the wrong records: {record}")
        require(bool(re.search(r"warning\[unused-binding\]", stderr)) == (result == 90),
                f"source selection changed visible warnings: {stderr}")

    full.write_bytes(subset.read_bytes())
    (_, _, record), _ = run(compiler, root, ["check", *ignored], 0, report, event="refreshed warnings:")
    require(record["warnings"] == wanted, "a subset entry was admitted under the full request key")

    # Each refresh may be the sole witness for the next one. Its own warnings
    # differ from the next request, even when the validating entry is gone.
    full.unlink()
    next_args = ["check", "--ignore-warning", "unused-import"]
    middle, _ = run(compiler, root, next_args, 90, report, event="refreshed warnings:",
                    report_scope="operational-only")
    require(middle[2]["warnings"] == wanted, "the middle receipt lost its newly requested warning")
    subset.unlink()
    [middle_entry] = cache.glob("warnings-*/*.bin")
    last_args = ["check", *ignored, "--ignore-warning", "unused-private-declaration"]
    cold, _ = run(compiler, root, [*last_args, "--no-cache"], 0, report, event="disabled",
                  report_scope="operational-only")
    valid_middle = middle_entry.read_bytes()
    replace_header_field(middle_entry, b"source")
    recovered, _ = run(compiler, root, last_args, 0, report, event="first-write:",
                       report_scope="operational-only", forbid_refresh=True)
    require(recovered == cold, "a stale middle receipt changed the checked result")
    [last_entry] = set(cache.glob("warnings-*/*.bin")) - {middle_entry}
    last_entry.unlink()
    middle_entry.write_bytes(valid_middle)
    last, _ = run(compiler, root, last_args, 0, report, event="refreshed warnings:",
                  report_scope="operational-only")
    require(last == cold and not last[2]["warnings"], "a chained refresh replayed the middle vector")


def check_full_to_subset(compiler, root):
    root.mkdir()
    (root / "app.pkg.kio").write_text(MANIFEST, encoding="utf-8")
    (root / "api.kio").write_text(
        "mod api; host fn effect() -> .; fn spare(x: .) -> . { x }\n"
        "pub fn run() -> . { let first = effect(); let second = effect(); () }\n",
        encoding="utf-8",
    )
    report = root.parent / f"{root.name}.jsonl"
    (_, _, full), _ = run(compiler, root, ["check"], 90, report, event="first-write:")
    require(len(full["warnings"]) == 3, f"expected mixed source warnings: {full}")
    locals_only = [warning(root, "api.kio", name) for name in ("first", "second")]
    for ignored, expected in (
        ("unused-private-declaration", locals_only),
        ("unused-binding", [w for w in full["warnings"] if w["kind"] == "UnusedPrivateDeclaration"]),
    ):
        require(expected, f"full record missing expected warning class: {full}")
        args = ["check", "--ignore-warning", ignored]
        fresh, _ = run(compiler, root, [*args, "--no-cache"], 90, report, report_scope="operational-only")
        hit, _ = run(compiler, root, args, 90, report, event="hit:", report_scope="operational-only")
        require(fresh[2]["warnings"] == hit[2]["warnings"] == expected,
                f"full-to-subset replay changed the ordered diagnostics: {fresh}, {hit}")
        require(hit[1] == fresh[1], f"full-to-subset replay changed human diagnostics: {fresh}, {hit}")

    [full_entry] = (root / "out/cache/package-check/app").glob("*.bin")
    replace_header_field(full_entry, b"body")
    args = ["check", "--ignore-warning", "unused-import"]
    (_, _, recovered), _ = run(compiler, root, args, 90, report, event="first-write:",
                                report_scope="operational-only")
    require(recovered["warnings"] == full["warnings"], "invalid full entry displaced fresh analysis")


if __name__ == "__main__":
    full, prime = map(Path, sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="kio-package-warning-native-") as temp:
        work = Path(temp)
        check_native(full.resolve(), prime.resolve(), work)
        for name, compiler in [("full", full), ("prime", prime)]:
            check_documentation(compiler.resolve(), work / (name + "-links"))
            check_policy(compiler.resolve(), work / name)
            check_requested_cache(compiler.resolve(), work / (name + "-requests"))
            check_full_to_subset(compiler.resolve(), work / (name + "-reuse"))
    print("package warnings: cold and warm raw inventories, suppression, locations and exit policy agree")
