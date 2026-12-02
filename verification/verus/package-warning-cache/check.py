"""Project the actual package-cache and reporter decisions into Verus."""

from pathlib import Path
import re
import subprocess
import sys
import tempfile


SUBJECT = Path(__file__).resolve().parent
RUST = SUBJECT.parents[2] / "kio-rs/src"
HEADER_NAMES = {
    "namespace": "namespace", "impl": "implementation", "compiler_cache_id": "compiler",
    "pipeline": "phase", "package": "package", "source": "source", "key": "key", "body": "body",
}
IDENTITIES = {
    "CACHE_NAMESPACE": "namespace", "IMPLEMENTATION_TAG": "implementation",
    "COMPILER_CACHE_ID": "compiler", "expected.pipeline_tag.as_str()": "phase",
    "expected.package_name.as_str()": "package", "expected.source_hash.as_str()": "source",
    "&expected.hex": "key", "blake3::hash(body).to_hex().as_str()": "body",
}


def compact(text):
    return " ".join(text.split())


def once(text, expected):
    if text.count(expected) != 1:
        raise ValueError(f"review changed cache proof boundary: {expected!r}")
    return expected


def section(text, start, end):
    return text.split(once(text, start), 1)[1].split(once(text, end), 1)[0].strip()


def read_header():
    source = (RUST / "cache/package_check.rs").read_text()
    validation = section(source, 'fn validate_header(\n', '\nfn expect_field(')
    lines = validation.split("{\n", 1)[1].split("\n")
    if lines[-2:] != ["    Ok(())", "}"]:
        raise ValueError("review changed package header return")
    checks = []
    for line in lines[:-2]:
        field, value = re.fullmatch(r'    expect_field\(fields, "([^"\n]+)", (.+)\)\?;', line).groups()
        checks.append(f"if header.{HEADER_NAMES[field]} != Some(current.{IDENTITIES[value]}) "
                      "{ return false; }")
    once(compact(source), 'let body = &buf[header_end..]; validate_header(&header_fields, key, body) '
         '.map_err(|reason| format!("stale {}: {reason}", DisplayPath(&path)))?; let entry = '
         'postcard::from_bytes(body)')
    once(compact(source), 'let actual = fields .get(name) .ok_or_else(|| format!("header missing '
         '`{name}=`"))?; if actual == expected { Ok(()) }')
    return "\n    ".join([*checks, "true"])


def warning_selection():
    source = (RUST / "cmd/check.rs").read_text()
    stage = section(source, "let package_check_lookup_start = Instant::now();", "let validate_start = Instant::now();")
    entry = section(stage, "let package_check_hit = ", "let package_check_lookup = ").removesuffix(";")
    entry = entry.replace(once(entry, "caches_enabled"), "cache_reads_enabled")
    entry = entry.replace(once(entry, "cache_state.load_entry::<P::LoweredPhase>(key)"), "candidate")
    skip = re.search(r"let package_check_skipped = [^;]+;", stage)[0]
    skipped = section(stage, "if package_check_skipped {", "let cached_warnings = ")
    value = section(skipped, "warnings:", ",\n                                manifest_summary: None")
    once(compact(skipped), "typechecked: PackageTypecheckOutcome::Skipped, }); }")
    value = compact(value).replace('.expect("checked package cache hit")', ".unwrap()")
    once(stage, "let cached_warnings = package_check_hit.map(|entry| entry.warnings);")
    once(compact(source), "warnings_by_package.insert(result.key.clone(), outcome.warnings);")
    once(compact(source), 'warnings: warnings_by_package .remove(&root_key) .expect("checked root package"),')
    once(compact(source), "cache.lookup(&self.cache_key(key)).ok().flatten()")
    # Take each trailing Boolean from the call that consumes it.
    summary = section(stage, "let (lowering_context, summary) = build_package_summary::<P>(", ")\n                        .map_err(one_stage_error)?;")
    scheduler = section(stage, "let checked = typecheck_package_with_summary_scheduler::<P>(", ")?;\n                        let pipeline_typecheck =")
    read_facts = summary.removesuffix(",").rsplit(",", 1)[1].strip()
    collect = scheduler.removesuffix(",").rsplit(",", 1)[1].strip()
    replay = re.search(r"warnings: (cached_warnings\.unwrap_or\(checked\.warnings\)),", source)[1]
    result = replay.replace("cached_warnings.unwrap_or(checked.warnings)",
                            "match cached_warnings { Some(warnings) => warnings, None => fresh_warnings }")
    return "\n    ".join((
        f"let package_check_hit = {entry};", skip,
        f"if package_check_skipped {{ return Selection {{ skipped: true, read_facts: false, collected: false, warnings: {value} }}; }}",
        "let cached_warnings = match package_check_hit { Some(entry) => Some(entry.warnings), None => None };",
        f"let read_facts = {read_facts};",
        f"let collected = {collect};",
        "let fresh_warnings = if collected { fresh } else { Seq::empty() };",
        f"Selection {{ skipped: false, read_facts, collected, warnings: {result} }}",
    ))


def module_fact_decision():
    source = (RUST / "cmd/check.rs").read_text()
    targets = section(source, "let force_targets: Vec<PackageModuleKey> =", "let forced_results:")
    force = section(targets, "let module = &summary.modules[*module_path];", "})\n            .cloned()")
    force = compact(force).replace("module.typed_hit.is_none()", "!typed_hit")
    force = force.replace("module.warnings.is_none()", "!has_facts")
    force = force.replace("force_for_miss_consumers.contains(*module_path)", "needed_by_consumer")
    call = section(source, "let result = force_and_lower_module::<P>(", ")\n                    .map_err(one_stage_error);")
    collect = call.removesuffix(",").rsplit(",", 1)[1].strip()
    collect = collect.replace("summary.modules[module_path].warnings.is_none()", "!has_facts")
    once(compact(source), "let entry = cache.lookup_entry(&key, collect_warnings);")
    once(compact(source), "warnings = entry .warnings .filter(|facts| { facts.matches_source( module_path.as_str(), &module.path, &parsed_pkg.sources[file_path], ) }) .map(ModuleWarningFacts::Cached);")
    once(compact(source), "if let Some(facts) = module.warnings { summary .modules .get_mut(&module.module_path) .expect(\"forced module came from summary\") .warnings = Some(ModuleWarningFacts::Fresh(facts)); }")
    return f"let force = {force};\n    (force, force && ({collect}))"


def warning_exit(source):
    strict = re.search(r"let strict = [^;]+;", source)[0]
    verdict = section(source, "        if strict\n", "\n    }\n}")
    verdict = re.sub(r"!([\w.]+)\.is_empty\(\)", r"\1.len() != 0", verdict)
    return strict + "\n    if strict\n" + verdict.replace("self.", "operational.")


def declaration_policy(source):
    graph = compact(source)
    roots = section(graph, "let mut graph = DeclarationGraph::new(offset); ", " let mut notes = HashMap::new();")
    once(roots, "if declaration.visibility == Visibility::Public { graph.add_root(offset + index); }")
    once(roots, "for (owner, provider, name) in &module.edges {")
    once(roots, "for (owner, provider, name, member) in &module.member_edges {")
    if sorted(re.findall(r"graph\.(\w+)\(", roots)) != ["add_dependency", "add_dependency", "add_root"]:
        raise ValueError("review declaration graph roots and edges")
    links = section(graph, "let mut notes = HashMap::new(); ", " let live = graph.reachable();")
    if re.search(r"\bgraph\b", links):
        raise ValueError("documentation links must not change source reachability")
    once(links, "let location = DocumentationLink { path: path.clone(), span: link.span, line: link.line, column: link.column, };")
    once(links, "let first = notes.entry(id).or_insert_with(|| location.clone());")
    comparison = re.search(r"if \(&location.path, location.span.start\) (\S+) \(&first.path, first.span.start\) \{ \*first = location; \}", links)[1]
    if comparison not in ("<", ">"):
        raise ValueError("review documentation location ordering")
    declaration = section(graph, "let id = index; index += 1; ", " let removal = (!graph.has_surviving_reference(id)")
    for old, new in (
        ("live[id]", "source_live"), ("declaration.name.starts_with('_')", "underscored"),
        ("{ continue; }", "{ return None; }"), ("let (kind, label) = match declaration.visibility", "let kind = match visibility"),
        ("declaration.diagnose_private", "diagnose_private"), ("Visibility::PublicIn(_)", "Visibility::Scoped"),
        ('(SourceWarningKind::UnusedPrivateDeclaration, "private")', "Kind::Private"),
        ('(SourceWarningKind::UnusedScopedDeclaration, "scoped-public")', "Kind::Scoped"),
    ):
        declaration = declaration.replace(once(declaration, old), new)
    if declaration.count("=> continue,") != 2:
        raise ValueError("review declaration visibility exclusions")
    declaration = declaration.replace("=> continue,", "=> { return None; },")
    once(graph, "let warning = ModuleWarning { documentation_link: notes.remove(&id), span: declaration.head,")
    return declaration + " Some((kind, note))", comparison


def warning_model(template, source):
    # Derive the expected rule from the declared warning categories. The
    # implementation tested against it comes separately from finish.
    start = "pub(crate) struct OperationalWarnings {\n"
    declaration, end, _ = source.split(once(source, start), 1)[1].partition("\n}")
    if not end:
        raise ValueError("review changed OperationalWarnings declaration boundary")
    fields = {}
    presence = []
    for line in declaration.splitlines():
        line = line.strip()
        if not line or line == '#[serde(skip_serializing_if = "Vec::is_empty")]':
            continue
        field = re.fullmatch(r"pub (\w+): (bool|Vec<\w+>),", line)
        if not field or field[1] in fields:
            raise ValueError(f"review changed OperationalWarnings field: {line!r}")
        name, kind = field.groups()
        fields[name] = "bool" if kind == "bool" else "Seq<u64>"
        member = f"operational.{name}"
        presence.append(member if kind == "bool" else f"{member}.len() > 0")
    if not fields:
        raise ValueError("review empty OperationalWarnings declaration")
    return (
        template.replace("INSERT_OPERATIONAL_FIELDS", "\n    ".join(f"{name}: {kind}," for name, kind in fields.items()))
        .replace("INSERT_OPERATIONAL_PRESENCE", " || ".join(presence))
        .replace("INSERT_WARNING_EXIT", warning_exit(source))
    )


def verify(verus, root, name, model, valid):
    path = root / f"{name}.rs"
    path.write_text(model)
    result = subprocess.run([verus, "--crate-type=lib", "--triggers-mode", "silent", str(path)], cwd=root, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if valid:
        if result.returncode or " verified, 0 errors" not in result.stdout:
            sys.exit(f"{name}: proof failed\n{result.stdout}")
        print(next(line for line in result.stdout.splitlines() if line.startswith("verification results::")))
    else:
        if result.returncode == 0 or "postcondition not satisfied" not in result.stdout:
            sys.exit(f"{name}: expected a failed postcondition\n{result.stdout}")
        print(f"{name}: rejected at proof obligation")


def main():
    verus, = sys.argv[1:]
    model = (SUBJECT / "guard.rs").read_text()
    header = read_header()
    selection = warning_selection()
    template = model.replace("INSERT_HEADER_CHECKS", header).replace("INSERT_SELECTION", selection)
    template = template.replace("INSERT_MODULE_DECISION", module_fact_decision())
    graph = (RUST / "unused_code/reachability.rs").read_text()
    declaration, ordering = declaration_policy(graph)
    template = template.replace("INSERT_DECLARATION", declaration).replace("INSERT_ORDER", ordering)
    source = (RUST / "cmd/compilation_warnings.rs").read_text()
    model = warning_model(template, source)
    with tempfile.TemporaryDirectory(prefix="kio-package-warning-proof-") as temp:
        root = Path(temp)
        verify(verus, root, "package_warning_cache", model, True)
        for name, old, new in (
            ("documentation_keeps_code_live", "if source_live || underscored { return None; }", "if source_live || underscored || note.is_some() { return None; }"),
            ("drop_documentation_note", "Some((kind, note))", "Some((kind, None))"),
            ("select_later_documentation", "if earlier < 0", "if earlier > 0"),
            ("omit_source", "if header.source != Some(current.source) { return false; }", ""),
            ("omit_body", "if header.body != Some(current.body) { return false; }", ""),
            ("empty_means_miss", "None => None };\n    let read_facts", "None => None };\n    let cached_warnings = match cached_warnings { Some(w) if w.len() == 0 => None, other => other };\n    let read_facts"),
            ("skip_fact_lookup", "let read_facts = cached_warnings.is_none();", "let read_facts = false;"),
            ("skip_module_refresh", "let force = !typed_hit || (collect_warnings && !has_facts)", "let force = !typed_hit"),
            ("drop_module_collection", "force && (collect_warnings && !has_facts)", "false"),
            ("drop_replay", "Some(warnings) => warnings, None => fresh_warnings", "_ => fresh_warnings"),
            ("report_is_informational", "let strict = deny || report.is_some();", "let strict = deny;"),
            ("omit_output_portability", "|| operational.output_portability.len() != 0", ""),
        ):
            verify(verus, root, name, model.replace(once(model, old), new), False)

        found = "if let Some(id) = target {"
        rooted = graph.replace(once(graph, found), found + " graph.add_root(id);")
        try:
            declaration_policy(rooted)
        except ValueError as error:
            if str(error) != "documentation links must not change source reachability":
                raise
            print("documentation_root: rejected at source boundary")
        else:
            sys.exit("a documentation root escaped the source boundary")

        field = "    pub signature: bool,\n"
        added = source.replace(once(source, field), field + "    pub future_warning: Vec<String>,\n")
        verify(verus, root, "unhandled_warning_field", warning_model(template, added), False)
        guard = "|| !self.output_portability.is_empty()"
        handled = added.replace(once(added, guard), guard + "\n                || !self.future_warning.is_empty()")
        verify(verus, root, "handled_warning_field", warning_model(template, handled), True)


if __name__ == "__main__":
    main()
