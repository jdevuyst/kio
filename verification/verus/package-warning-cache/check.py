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


# Expected policy by declared field. Native naming entries carry an issue-specific
# code; each other operational category has one fixed code for all its entries.
OPERATIONAL_CODES = {
    "cache_write": ("Vec<CacheWriteWarning>", "CacheWriteFailed"),
    "native_naming": ("Vec<NativeNamingWarning>", None),
    "output_portability": ("Vec<OutputPortabilityWarning>", "NonportableOutputPath"),
    "signature": ("bool", "UnrecordedSignatureBreak"),
    "skipped_targets": ("Vec<String>", "SkippedUnsupportedTarget"),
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
         'postcard::from_bytes(body) .map_err(|e| format!("stale {}: postcard decode failed: {e}", '
         'DisplayPath(&path)))?; Ok(Some(entry))')
    once(compact(source), 'let actual = fields .get(name) .ok_or_else(|| format!("header missing '
         '`{name}=`"))?; if actual == expected { Ok(()) }')
    return "\n    ".join([*checks, "true"])


def source_request(template):
    source = compact((RUST / "unused_code.rs").read_text())
    kinds = section(source, "pub enum SourceWarningKind { ", " } impl SourceWarningKind").rstrip(",").split(", ")
    supplied = section(source, "for kind in [ ", " ] { if policy.visible(kind.code())")
    if set(supplied.rstrip(",").split(", ")) != {"SourceWarningKind::" + kind for kind in kinds}:
        raise ValueError("warning policy must visit every declared source warning kind")
    once(source, "selection.kinds |= 1 << kind as u8;")
    full = re.search(r"pub\(crate\) const ALL: Self = Self \{ kinds: (0b[01]+)", source)[1]
    if int(full, 2) != (1 << len(kinds)) - 1:
        raise ValueError("full source-warning mask must span all declared kinds")
    once(source, "const NONE: Self = Self { kinds: 0, keep_fixes: false, };")
    reporter = compact((RUST / "cmd/compilation_warnings.rs").read_text())
    decision = section(reporter, "fn source_selection(&self) -> SourceWarningSelection { ", " } pub(crate) fn visible(")
    for old, new in (
        ('std::env::var_os("KIO_DEBUG_CORPUS_WARNING_REPORT").is_some()', "report"),
        ('std::env::var_os("KIO_DEBUG_CORPUS_WARNING_SCOPE").as_deref() != Some(std::ffi::OsStr::new("operational-only"))', "!operational_only"),
        ("SourceWarningSelection::for_policy(self)", "visible_mask"),
        ("SourceWarningSelection::ALL", "ALL"),
    ):
        decision = decision.replace(once(decision, old), new)
    cache = compact((RUST / "cache/package_check.rs").read_text())
    once(cache, "write_framed(&mut h, &[selection.bits()]);")
    once(cache, "warning_kinds: selection.bits(), hex: h.finalize().to_hex().to_string(),")
    workspace = compact((RUST / "cmd/check.rs").read_text())
    once(workspace, "PackageCheckCacheKey::for_warnings( PackageName::from_package_key(key), self.cache_tag, self.source_hash(key), selection, )")
    return template.replace("INSERT_ALL_KINDS", full).replace("INSERT_SOURCE_REQUEST", decision)


def cache_method(source, name):
    declaration = source.split(once(source, f"    fn {name}<P>(\n"), 1)[1]
    return compact(declaration.split("\n    {\n", 1)[1].split("\n    }", 1)[0])


def entry_lookup(source):
    method = cache_method(source, "load_entry")
    code = method.split(once(method, "let lookup = |selection| { "), 1)[1]
    verified = "cache .lookup::<P>(&self.cache_key(key, selection)) .ok() .flatten() }; "
    if not code.startswith(verified):
        raise ValueError("review cache lookup validation for both warning masks")
    code = code[len(verified):]
    for old, new in (
        ("let exact = lookup(selection); ", ""),
        ("selection.bits() == SourceWarningSelection::ALL.bits()", "selection == ALL"),
        ("let mut complete = lookup(SourceWarningSelection::ALL)?;",
         "let complete = match full { Some(w) => w, None => { return None; } };"),
        ("complete .warnings .retain(|warning| selection.contains(warning.kind)); Some(complete)",
         "Some(complete.filter(|warning: SourceRecord| selected_kind(selection, warning.kind)))"),
    ):
        code = code.replace(once(code, old), new)
    source = compact((RUST / "unused_code.rs").read_text())
    once(source, "fn contains(self, kind: SourceWarningKind) -> bool { self.kinds & (1 << kind as u8) != 0 }")
    return code


def partial_receipt(source):
    selector = compact((RUST / "unused_code.rs").read_text())
    once(selector, "fn partial_selections() -> impl Iterator<Item = Self> { "
         "(0..Self::ALL.bits()).map(|kinds| Self { kinds, ..Self::NONE }) }")
    body = cache_method(source, "has_validated_partial")
    prefix = "cache.is_enabled() && SourceWarningSelection::partial_selections() .filter(|candidate| "
    lookup = ") .any(|candidate| { cache .lookup::<P>(&self.cache_key(key, candidate)) .ok() .flatten() .is_some() })"
    if not (body.startswith(prefix) and body.endswith(lookup)):
        raise ValueError("review validated partial receipt lookup and enumeration")
    predicate = body.removeprefix(prefix).removesuffix(lookup)
    predicate = predicate.replace("candidate.bits()", "bits").replace("requested.bits()", "requested")
    reader = compact((RUST / "cache/package_check.rs").read_text())
    once(reader, "let entry = read_entry(root, key)?;")
    return f"bits < ALL && {predicate} && valid_entry"


def saved_check(source):
    # The on-disk lookup below has its own proof. Keep the extra short-circuit
    # decisions here, abstracting a file walk and cache entry by their results.
    code = compact(re.sub(r"//[^\n]*", "", source))
    body = section(code, "fn checked_snapshot<P: Pipeline>(", "fn read_saved_sources(")
    body = body.split(once(body, "DeserializeOwned, { "), 1)[1]
    before, inputs = body.split(once(body, "let mut manifests = "), 1)
    before = before.replace(once(before, "let hash = crate::cache::package_check::source_hash(sources);"), "")
    before = before.replace(once(before, "hash.as_str()"), "current")
    manifest, checks = inputs.split(once(inputs, "let build = manifest.package_file.build.as_ref()?;"), 1)
    once(manifest, "let (file, text) = manifests.next()?; if manifests.next().is_some() { return None; }")
    once(manifest, "package_collection::parse_package_manifest(file, text).ok()?;")
    guards, state = checks.split(once(checks, "let root_key = PackageKey"), 1)
    guards = guards.replace(once(guards, "crate::output_layout::Layout::check(root, build).ok()"), "layout")
    guards = guards.replace(once(guards, "let cache_root = crate::cache::roots::configured_root(root, build)"), "enabled")
    once(state, "source_hashes: BTreeMap::from([(root_key.clone(), hash)])")
    once(state, "cache_roots: crate::cache::roots::SemanticCacheRoots::single(root_key.clone(), cache_root)")
    once(state, "cache_tag: PipelineTag::new(P::CACHE_TAG)")
    lookup = section(state, "let entry = ", "if std::env::var_os")
    call = "state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, selection)"
    lookup = lookup.replace(once(lookup, call), "candidate")
    once(state, "Some(TypedPackageCollection { root_key, root_package: None, warnings: entry.warnings, "
         "operational_warnings: Default::default(), })")
    start = section(code, "fn analyze_in_session(", "let cached = match prime_only")
    policy = section(start, "let caches_enabled = crate::cache::policy::caches_enabled(); if ",
                     "&& let Some(previous)")
    once(start, "&& let Some(sources) = read_saved_sources(&canonical)")
    for pipeline in ["Prime", "Full"]:
        once(code, f"checked_snapshot::<{pipeline}Pipeline>(&canonical, &sources, previous, selection)")
    return (f"if !({policy}) {{ return None; }} {before} manifest?; {guards} "
            f"let entry = {lookup} Some(entry)")


def warning_selection(source):
    stage = section(compact(source), "let package_check_lookup_start = Instant::now(); ",
                    " let pipeline_typecheck = pipeline_typecheck_start.elapsed();")
    entry = section(stage, "let package_check_hit = ", "; let package_check_skipped")
    entry = entry.replace(once(entry, "caches_enabled"), "cache_reads_enabled")
    lookup = "cache_state.load_entry::<P::LoweredPhase>( &package_cache, key, selection, )"
    entry = entry.replace(once(entry, lookup), "candidate")
    skip = re.search(r"let package_check_skipped = [^;]+;", stage)[0]
    skipped = section(stage, "if package_check_skipped {", "let cached_warnings = ")
    value = section(skipped, "warnings: ", ", manifest_summary: None")
    once(skipped, "typechecked: PackageTypecheckOutcome::Skipped, }); }")
    value = value.replace('.expect("checked package cache hit")', ".unwrap()")
    once(stage, "let cached_warnings = package_check_hit.map(|entry| entry.warnings);")
    whole = compact(source)
    once(whole, "let cache_state = PackageCheckCacheState::compute_with_policy(parsed_ws, P::CACHE_TAG, caches_enabled);")
    once(whole, "if !caches_enabled { return Self { source_hashes: BTreeMap::new(), "
         "cache_roots: crate::cache::roots::SemanticCacheRoots::empty(), cache_tag, }; }")
    once(whole, "let Some(root) = self.cache_root(key) else { return crate::cache::package_check::PackageCheckCache::disabled(); };")
    once(whole, "warnings_by_package.insert(result.key.clone(), outcome.warnings);")
    once(whole, 'warnings: warnings_by_package .remove(&root_key) .expect("checked root package"),')
    requested = re.search(r"let requested = ([^;]+);", stage)[1]
    requested = requested.replace("SourceWarningSelection::NONE", "0u8")
    reuse = section(stage, "let reuse_validation = ", "; let package_check_lookup = ")
    receipt = "cache_state.has_validated_partial::<P::LoweredPhase>( &package_cache, key, requested, )"
    reuse = reuse.replace(once(reuse, receipt), "(cache_reads_enabled && receipt)")
    reuse = reuse.replace("SourceWarningSelection::NONE", "0u8")
    summary = section(stage, "let (lowering_context, summary) = build_package_summary::<P>(", ") .map_err(one_stage_error)?;")
    scheduler = stage.split(once(stage, "let checked = typecheck_package_with_summary_scheduler::<P>("), 1)[1]
    read_facts = summary.removesuffix(",").rsplit(",", 1)[1].strip()
    read_facts = read_facts.replace("SourceWarningSelection::NONE", "0u8")
    collect, reuse_arg = scheduler.removesuffix(")?;").rstrip().rstrip(",").rsplit(",", 2)[-2:]
    # The scheduler makes a typed package exactly when it created a typecheck scope.
    once(whole, "let typecheck_scope = (!reuse_validation).then(|| {")
    once(whole, "let package_file = typecheck_scope .as_ref() .map(|_| P::typecheck_package_file(normalized.package())) "
         ".transpose() .map_err(one_stage_error)?;")
    once(whole, "package: package_file .map(|file| assemble_scheduled_typecheck_package(normalized, typed_modules, file)),")
    validated = section(whole, "let (typechecked, prime_validation) = match checked.package { ",
                        " }; if log_frontend_timing { log_frontend_timing_line(")
    once(validated, "Some(package) => { let start = Instant::now(); let validated = "
         "crate::prime::typer::check_normalized_package_with_timing( package, "
         "log_frontend_timing.then_some(&mut prime_stages), ) .map_err(one_stage_error)?; "
         "( PackageTypecheckOutcome::Checked(Box::new(validated)), start.elapsed(), ) }")
    once(validated, "None => (PackageTypecheckOutcome::RefreshedWarnings, Duration::ZERO),")
    once(whole, "warnings: cached_warnings.unwrap_or(checked.warnings),")
    once(whole, 'let warning_facts = if collect_warnings { summary .modules .into_values() .map(|module| { '
         'let (ModuleWarningFacts::Cached(facts) | ModuleWarningFacts::Fresh(facts)) = module .warnings '
         '.expect("every module was forced or had cached warning facts"); (module.file_path, facts) }) '
         '.collect() } else { Vec::new() };')
    once(whole, "let warnings = crate::unused_code::package_warnings( warning_facts, selection, parsed_pkg, "
         "normalized.package(), ); Ok(ScheduledTypecheckResult { warnings,")
    once(whole, "crate::cache::package_check::PackageCheckEntry { package_file, warnings, }")
    # Publication uses this invocation's selected records and key on successful
    # workspace analysis. A refreshed receipt can therefore witness another miss.
    store = section(whole, "let errors = package_stage_errors(&package_results);",
                    "let duration = store_start.elapsed();")
    once(store, "if !errors.is_empty() { return Err(AnalysisFailure::from_errors(errors, sources)); }")
    once(store, "manifest_summaries.insert(result.key, outcome.manifest_summary); } PackageTypecheckOutcome::Checked(package)")
    once(store, ".filter(|key| !package_check_skipped.contains(*key))")
    once(store, "let cache_key = cache_state.cache_key(key, selection);")
    once(store, "let entry = cache_state.entry_for::<P::LoweredPhase>( key, summary.package.package_file().cloned(), warnings_by_package[key].clone(), );")
    once(store, "let store_result = cache.store(&cache_key, &entry);")
    return "\n    ".join((
        f"let package_check_hit = {entry};", skip,
        f"if package_check_skipped {{ return Selection {{ work: Work::Replay, read_facts: false, collected: 0, warnings: {value} }}; }}",
        "let cached_warnings = match package_check_hit { Some(entry) => Some(entry.warnings), None => None };",
        f"let requested = {requested};", f"let reuse_validation = {reuse};", f"let read_facts = {read_facts};",
        f"let collected = {collect.strip()};",
        "let fresh_warnings = if collected != 0 { fresh } else { Seq::empty() };",
        f"let work = if {reuse_arg.strip()} {{ Work::RefreshWarnings }} else {{ Work::ValidatePackage }};",
        "let warnings = match cached_warnings { Some(warnings) => warnings, None => fresh_warnings };",
        "Selection { work, read_facts, collected, warnings }",
    ))


def module_fact_decision(source):
    targets = section(source, "let force_targets: Vec<PackageModuleKey> =", "let forced_results:")
    force = section(targets, "let module = &summary.modules[*module_path];", "})\n            .cloned()")
    force = compact(force).replace("module.typed_hit.is_none()", "!typed_hit")
    force = force.replace("module.warnings.is_none()", "!has_facts")
    force = force.replace("force_for_miss_consumers.contains(*module_path)", "miss_consumer")
    call = section(source, "let result = force_and_lower_module::<P>(", ")\n                    .map_err(one_stage_error);")
    collect = call.removesuffix(",").rsplit(",", 1)[1].strip()
    collect = compact(collect).replace("summary.modules[module_path].warnings.is_none()", "!has_facts")
    collect = collect.replace("SourceWarningSelection::NONE", "0u8")
    collect_warnings = re.search(r"let collect_warnings = ([^;]+);", source)[1]
    collect_warnings = collect_warnings.replace("SourceWarningSelection::NONE", "0u8")
    whole = compact(source)
    publish = section(whole, "Some(ModuleWarningFacts::Fresh(facts)) if ", " => { Some(facts) } _ => None, };")
    publish = publish.replace("selection.bits()", "selection").replace("SourceWarningSelection::ALL.bits()", "ALL")
    once(whole, "let force_for_miss_consumers = if reuse_validation { Default::default() } else { "
         "force_lower_targets_for_miss_consumers(parsed_pkg, &summary.modules) };")
    once(whole, "let source_module = (selection != SourceWarningSelection::NONE).then(|| surface.clone());")
    once(whole, "let warnings = source_module.map(|source_module| { crate::unused_code::module_warnings( "
         "&summary.file_path, &source_module, &parsed_pkg.sources[&summary.file_path], operator_uses.iter(), "
         'selection, || false, ) .expect("command-line warning analysis cannot be canceled") '
         ".into_facts(selection.keep_fixes) }); Ok(ForcedLoweredModule { warnings,")
    once(whole, "cache.store_entry(&key, &typed, fresh_warnings, module_summary.typed_miss);")
    once(whole, "if (module_summary.typed_miss || fresh_warnings.is_some()) && let Some(key) = cache_state.key_for_active_cache(")
    once(whole, "let typed = match (&module_summary.typed_hit, &typecheck_scope) { "
         "(Some(cached), _) => std::borrow::Cow::Borrowed(cached), "
         "(None, None) => return Ok((module_path.clone(), None, Duration::ZERO)), (None, Some(scope)) => {")
    once(whole, "let entry = cache.lookup_entry(&key, collect_warnings);")
    once(whole, "if let Some(entry) = entry { typed_hit_count += 1; typed_hit = Some(entry.module); "
         "warnings = entry .warnings .filter(|facts| { facts.matches_source( module_path.as_str(), "
         "&module.path, &parsed_pkg.sources[file_path], ) }) .map(ModuleWarningFacts::Cached);")
    once(whole, 'if let Some(facts) = module.warnings { summary .modules .get_mut(&module.module_path) .expect("forced module came from summary") .warnings = Some(ModuleWarningFacts::Fresh(facts)); }')
    return "\n    ".join((
        "let has_facts = typed_hit && current_full_facts;",
        "let miss_consumer = !reuse_validation && needed_by_consumer;",
        f"let collect_warnings = {collect_warnings};", f"let force = {force};",
        f"let publish = fresh_facts && ({publish}) && (typed_hit || !reuse_validation);",
        f"(force, if force {{ {collect} }} else {{ 0u8 }}, publish)",
    ))


def check_raw_report(source):
    finish = source.split(once(source, "    pub fn finish(\n"), 1)[1]
    before_verdict = finish.split(once(finish, "        if strict\n"), 1)[0]
    record = section(compact(before_verdict), "let record = WarningReport { ",
                     " }; if let Err(error) = append_report(Path::new(&path), &record)")
    if not (re.search(r"(?:^|, )warnings,", record)
            and re.search(r"(?:^|, )operational: self(?:,|$)", record)):
        raise ValueError("warning report must receive the complete source and operational inventories")
    once(source, "let mut data = serde_json::to_vec(report)?;")


def warning_exit(source):
    strict = re.search(r"let strict = [^;]+;", source)[0]
    start = once(source, "        if strict\n")
    body = source.split(start, 1)[1].rstrip()
    end = "\n    }\n}"
    if not body.endswith(end):
        raise ValueError("review changed finish boundary")
    verdict = compact(body.removesuffix(end))
    for incoming, projected in (
        ("warnings.iter().any(|w| policy.visible(w.kind.code()))", "has_visible(warnings, ignored)"),
        ("self .native_naming .iter() .any(|w| policy.visible(w.issue.code()))",
         "has_visible(operational.native_naming, ignored)"),
    ):
        verdict = verdict.replace(incoming, projected)
    verdict = re.sub(r"policy\.visible\(ProblemCode::(\w+)\)", r"visible(ignored, Code::\1)", verdict)
    verdict = re.sub(r"!(self\.\w+)\.is_empty\(\)", r"\1.len() != 0", verdict)
    return strict + "\n    if strict " + verdict.replace("self.", "operational.")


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
    once(links, "let location = link.location(path);")
    location = compact((RUST / "unused_code/doc_links.rs").read_text())
    once(location, "DocumentationLink { path: path.to_owned(), span: self.span, line: self.line, column: self.column, }")
    once(links, "let first = notes.entry(id).or_insert_with(|| location.clone());")
    comparison = re.search(r"if \(&location.path, location.span.start\) (\S+) \(&first.path, first.span.start\) \{ \*first = location; \}", links)[1]
    if comparison not in ("<", ">"):
        raise ValueError("review documentation location ordering")
    declaration = section(graph, "let id = index; index += 1; ", " let removal = (!graph.has_surviving_reference(id)")
    for old, new in (
        ("live[id]", "source_live"), ("declaration.name.starts_with('_')", "underscored"),
        ("!selection.contains(kind)", "!(match kind { Kind::Private => private_selected, Kind::Scoped => scoped_selected })"), ("let (kind, label) = match declaration.visibility", "let kind = match visibility"),
        ("declaration.diagnose_private", "diagnose_private"), ("Visibility::PublicIn(_)", "Visibility::Scoped"),
        ('(SourceWarningKind::UnusedPrivateDeclaration, "private")', "Kind::Private"),
        ('(SourceWarningKind::UnusedScopedDeclaration, "scoped-public")', "Kind::Scoped"),
    ):
        declaration = declaration.replace(once(declaration, old), new)
    if declaration.count("=> continue,") != 2:
        raise ValueError("review declaration visibility exclusions")
    if declaration.count("{ continue; }") != 2:
        raise ValueError("review declaration reachability and selection exclusions")
    declaration = declaration.replace("{ continue; }", "{ return None; }")
    declaration = declaration.replace("=> continue,", "=> { return None; },")
    once(graph, "let warning = ModuleWarning { documentation_link: notes.remove(&id), span: declaration.head,")
    return declaration + " Some((kind, note))", comparison


def warning_model(template, source, categories=OPERATIONAL_CODES):
    # The oracle combines the declared field inventory with its expected codes.
    # Extraction of the actual membership, report and exit uses separate bodies.
    check_raw_report(source)
    visible = section(compact(source), "fn visible(&self, code: ProblemCode) -> bool { ", " } pub(crate) fn write(")
    if visible != "!self.ignored.contains(&code)":
        raise ValueError("review changed warning membership decision")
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
        if name not in categories or categories[name][0] != kind:
            raise ValueError(f"review missing warning policy for {name}: {kind}")
        code = categories[name][1]
        member = f"operational.{name}"
        if code is None:
            fields[name] = "Seq<Code>"
            presence.append(f"has_unignored({member}, ignored)")
        else:
            fields[name] = "bool" if kind == "bool" else "Seq<u64>"
            present = member if kind == "bool" else f"{member}.len() > 0"
            presence.append(f"({present} && !ignored.contains(Code::{code}))")
    if fields.keys() != categories.keys():
        raise ValueError("review changed OperationalWarnings inventory")
    codes = dict.fromkeys(code for _, code in categories.values() if code is not None)
    return (
        template.replace("INSERT_CODES", ", ".join(codes))
        .replace("INSERT_OPERATIONAL_FIELDS", "\n    ".join(f"{name}: {kind}," for name, kind in fields.items()))
        .replace("INSERT_OPERATIONAL_PRESENCE", " || ".join(presence))
        .replace("INSERT_VISIBLE", visible.replace("self.", "").replace("&code", "code"))
        .replace("INSERT_WARNING_EXIT", warning_exit(source))
    )


def verify(verus, root, name, model, valid, *, expected_goal=None):
    path = root / f"{name}.rs"
    path.write_text(model)
    result = subprocess.run([verus, "--crate-type=lib", "--triggers-mode", "silent", str(path)], cwd=root, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if valid:
        if result.returncode or " verified, 0 errors" not in result.stdout:
            sys.exit(f"{name}: proof failed\n{result.stdout}")
        print(next(line for line in result.stdout.splitlines() if line.startswith("verification results::")))
    else:
        if "resource limit (rlimit) exceeded" in result.stdout:
            sys.exit(f"{name}: solver ran out of resources\n{result.stdout}")
        if result.returncode == 0 or "postcondition not satisfied" not in result.stdout:
            sys.exit(f"{name}: expected a failed postcondition\n{result.stdout}")
        if expected_goal and expected_goal not in result.stdout:
            sys.exit(f"{name}: failed at a different obligation\n{result.stdout}")
        print(f"{name}: rejected at proof obligation")


def main():
    verus, = sys.argv[1:]
    model = (SUBJECT / "guard.rs").read_text()
    header = read_header()
    workspace = (RUST / "cmd/check.rs").read_text()
    selection = warning_selection(workspace)
    template = model.replace("INSERT_HEADER_CHECKS", header).replace("INSERT_SELECTION", selection)
    template = source_request(template).replace("INSERT_MODULE_DECISION", module_fact_decision(workspace))
    template = template.replace("INSERT_PARTIAL_RECEIPT", partial_receipt(workspace))
    template = template.replace("INSERT_ENTRY_LOOKUP", entry_lookup(workspace))
    template = template.replace("INSERT_SAVED_HIT", saved_check(workspace))
    graph = (RUST / "unused_code/reachability.rs").read_text()
    declaration, ordering = declaration_policy(graph)
    template = template.replace("INSERT_DECLARATION", declaration).replace("INSERT_ORDER", ordering)
    source = (RUST / "cmd/compilation_warnings.rs").read_text()
    model = warning_model(template, source)
    with tempfile.TemporaryDirectory(prefix="kio-package-warning-proof-") as temp:
        root = Path(temp)
        verify(verus, root, "package_warning_cache", model, True)
        for name, old, new in (
            ("accept_edited_sources", "if current != previous", "if current == previous"),
            ("ignore_output_alias", "layout?;", ""),
            ("accept_disabled_root", "enabled?;", ""),
            ("override_typed_consumer", "if !(skip_ok && caches_enabled)", "if !caches_enabled"),
            ("documentation_keeps_code_live", "if source_live || underscored { return None; }", "if source_live || underscored || note.is_some() { return None; }"),
            ("warn_about_ignored_declaration",
             "if !(match kind { Kind::Private => private_selected, Kind::Scoped => scoped_selected }) { return None; }",
             ""),
            ("drop_documentation_note", "Some((kind, note))", "Some((kind, None))"),
            ("select_later_documentation", "if earlier < 0", "if earlier > 0"),
            ("omit_source", "if header.source != Some(current.source) { return false; }", ""),
            ("omit_body", "if header.body != Some(current.body) { return false; }", ""),
            ("empty_means_miss", "None => None };\n    let requested", "None => None };\n    let cached_warnings = match cached_warnings { Some(w) if w.len() == 0 => None, other => other };\n    let requested"),
            ("skip_fact_lookup", "let read_facts = requested != 0u8;", "let read_facts = false;"),
            ("ignore_requested_subset", "let collected = requested;", "let collected = ALL;"),
            ("filter_raw_inventory", "\n    if report && !operational_only { ALL }", "\n    if report && !operational_only { visible_mask }"),
            ("skip_full_fallback", "if exact.is_some() || selection == ALL { return exact; }", "if true { return exact; }"),
            ("ignore_fallback_mask", "Some(complete.filter(|warning: SourceRecord| selected_kind(selection, warning.kind)))", "Some(complete)"),
            ("publish_partial_facts", "fresh_facts && (selection == ALL)", "fresh_facts"),
            ("skip_module_refresh", "|| (collect_warnings && !has_facts)", ""),
            ("drop_module_collection", "if force { if !has_facts { selection }", "if force { if !has_facts { 0u8 }"),
            ("unvalidated_refresh", "(cache_reads_enabled && receipt)", "cache_reads_enabled"),
            ("refresh_with_disabled_cache", "(cache_reads_enabled && receipt)", "receipt"),
            ("refresh_typed_consumer", "let reuse_validation = skip_ok && ", "let reuse_validation = "),
            ("refresh_empty_selection", "&& requested != 0u8 &&", "&&"),
            ("refresh_without_decode", "&& decoded.is_some();", ";"),
            ("receipt_from_full", "bits < ALL && bits != requested && valid_entry", "bits <= ALL && bits != requested && valid_entry"),
            ("receipt_from_requested", "bits < ALL && bits != requested && valid_entry", "bits < ALL && valid_entry"),
            ("publish_facts_on_untyped_refresh", " && (typed_hit || !reuse_validation);", ";"),
            ("reuse_facts_from_typed_miss", "let has_facts = typed_hit && current_full_facts;", "let has_facts = current_full_facts;"),
            ("drop_replay", "Some(warnings) => warnings, None => fresh_warnings", "_ => fresh_warnings"),
            ("report_is_informational", "let strict = deny || report.is_some();", "let strict = deny;"),
            ("omit_output_portability",
             "|| (visible(ignored, Code::NonportableOutputPath) && operational.output_portability.len() != 0) ", ""),
        ):
            verify(verus, root, name, model.replace(once(model, old), new), False)

        # Weaken the candidate's snapshot on both sides of the one-step
        # correspondence. Trace that weakened receipt back to full validation.
        inherited = "Identity { key, body, ..current }"
        if model.count(inherited) != 2:
            raise ValueError("review the projected receipt and its admission rule")
        mixed = model.replace(inherited, "Identity { key, body, source: header.source.unwrap_or(current.source), ..current }")
        verify(verus, root, "cross_source_lineage", mixed, False,
               expected_goal="matches_snapshot(chain[0].header, Identity")

        for name, project, old, new in (
            ("ignore_selected_warnings", saved_check,
             "state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, selection)?",
             "state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, SourceWarningSelection::ALL)?"),
            ("file_exists_as_receipt", partial_receipt,
             ".lookup::<P>(&self.cache_key(key, candidate))\n                        .ok()"
             "\n                        .flatten()\n                        .is_some()",
             ".entry_path(&self.cache_key(key, candidate)).is_some_and(|p| p.is_file())"),
            ("publish_empty_vector", warning_selection, "warnings_by_package[key].clone()", "Vec::new()"),
        ):
            changed = workspace.replace(once(workspace, old), new)
            try:
                project(changed)
            except ValueError:
                print(f"{name}: rejected at source boundary")
            else:
                sys.exit(f"modified production source unexpectedly projected: {name}")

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


        for name, old, new in (
            ("count_ignored_source", "warnings.iter().any(|w| policy.visible(w.kind.code()))",
             "warnings.len() > 0"),
            ("count_ignored_native_naming", "self\n                    .native_naming\n                    .iter()"
             "\n                    .any(|w| policy.visible(w.issue.code()))", "self.native_naming.len() > 0"),
            ("count_ignored_cache_write", "policy.visible(ProblemCode::CacheWriteFailed) && ", ""),
        ):
            changed = source.replace(once(source, old), new)
            verify(verus, root, name, warning_model(template, changed), False,
                   expected_goal="ensures (status == ExitCode::WarningsDenied)")

        def rejects_projection(changed, reason):
            try:
                warning_model(template, changed)
            except ValueError as error:
                if str(error).startswith(reason):
                    print(f"{reason}: rejected at source boundary")
                    return
                raise
            sys.exit(f"{reason}: modified source unexpectedly projected")

        record = "                warnings,\n                operational: self,"
        rejects_projection(source.replace(once(source, record), record.replace("warnings,", "warnings: &[],")),
                           "warning report must receive the complete source and operational inventories")
        rejects_projection(source.replace(once(source, record), record.replace("self,", "&empty,")),
                           "warning report must receive the complete source and operational inventories")

        field = "    pub signature: bool,\n"
        added = source.replace(once(source, field), field + "    pub future_warning: Vec<String>,\n")
        rejects_projection(added, "review missing warning policy for future_warning")
        future = {**OPERATIONAL_CODES, "future_warning": ("Vec<String>", "FutureWarning")}
        verify(verus, root, "unhandled_warning_field", warning_model(template, added, future), False,
               expected_goal="ensures (status == ExitCode::WarningsDenied)")
        guard = "&& !self.skipped_targets.is_empty())"
        handled = added.replace(once(added, guard), guard + "\n                || (policy.visible(ProblemCode::FutureWarning) && !self.future_warning.is_empty())")
        verify(verus, root, "handled_warning_field", warning_model(template, handled, future), True)



if __name__ == "__main__":
    main()
