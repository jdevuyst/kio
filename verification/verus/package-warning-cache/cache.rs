//! Connect saved-source reuse, package receipts and module facts to the
//! warning records selected by a check.
use super::{Result, Subject, edits, section};
use crate::{between, compact, once, split, unique};
use fancy_regex::Regex;

fn read_header(subject: &Subject) -> Result<String> {
    let source = subject.source("cache/package_check.rs")?;
    let validation = section(&source, "fn validate_header(\n", "\nfn expect_field(")?;
    let mut checks = Vec::new();
    let body = validation
        .split_once("{\n")
        .and_then(|(_, body)| body.strip_suffix("    Ok(())\n}"))
        .ok_or("review changed package header return")?;
    for line in body.lines() {
        let check = unique(
            line,
            r#"^    expect_field\(fields, "([^"\n]+)", (.+)\)\?;$"#,
        )?;
        let field = match &check[1] {
            "namespace" => "namespace",
            "impl" => "implementation",
            "compiler_cache_id" => "compiler",
            "pipeline" => "phase",
            "package" => "package",
            "source" => "source",
            "key" => "key",
            "body" => "body",
            name => return Err(format!("unknown cache header field {name}").into()),
        };
        let value = match &check[2] {
            "CACHE_NAMESPACE" => "namespace",
            "IMPLEMENTATION_TAG" => "implementation",
            "COMPILER_CACHE_ID" => "compiler",
            "expected.pipeline_tag.as_str()" => "phase",
            "expected.package_name.as_str()" => "package",
            "expected.source_hash.as_str()" => "source",
            "&expected.hex" => "key",
            "blake3::hash(body).to_hex().as_str()" => "body",
            expr => return Err(format!("unknown cache identity {expr}").into()),
        };
        checks.push(format!(
            "if header.{field} != Some(current.{value}) {{ return false; }}"
        ));
    }
    let source = compact(&source);
    split(
        &source,
        r#"let body = &buf[header_end..]; validate_header(&header_fields, key, body) .map_err(|reason| format!("stale {}: {reason}", DisplayPath(&path)))?; let entry = postcard::from_bytes(body) .map_err(|e| format!("stale {}: postcard decode failed: {e}", DisplayPath(&path)))?; Ok(Some(entry))"#,
    )?;
    split(
        &source,
        r#"let actual = fields .get(name) .ok_or_else(|| format!("header missing `{name}=`"))?; if actual == expected { Ok(()) }"#,
    )?;
    checks.push("true".into());
    Ok(checks.join("\n    "))
}

fn cache_method(source: &str, name: &str) -> Result<String> {
    let decl = between(source, &format!("    fn {name}<P>(\n"), "\n    }")?;
    Ok(compact(
        decl.split_once("\n    {\n")
            .ok_or("cache method boundary")?
            .1,
    ))
}

fn entry_lookup(subject: &Subject, workspace: &str) -> Result<String> {
    let method = cache_method(workspace, "load_entry")?;
    let (_, lookup) = split(&method, "let lookup = |selection| { ")?;
    let lookup = lookup
        .strip_prefix("cache .lookup::<P>(&self.cache_key(key, selection)) .ok() .flatten() }; ")
        .ok_or("review cache lookup for both masks")?;
    let source = compact(&subject.source("unused_code.rs")?);
    split(
        &source,
        r#"fn contains(self, kind: SourceWarningKind) -> bool { self.kinds & (1 << kind as u8) != 0 }"#,
    )?;
    edits(
        lookup,
        &[
            ("let exact = lookup(selection); ", ""),
            (
                "selection.bits() == SourceWarningSelection::ALL.bits()",
                "selection == ALL",
            ),
            (
                "let mut complete = lookup(SourceWarningSelection::ALL)?;",
                "let complete = match full { Some(w) => w, None => { return None; } };",
            ),
            (
                "complete .warnings .retain(|warning| selection.contains(warning.kind)); Some(complete)",
                "Some(complete.filter(|warning: SourceRecord| selected_kind(selection, warning.kind)))",
            ),
        ],
    )
}

fn partial_receipt(subject: &Subject, source: &str) -> Result<String> {
    let selector = compact(&subject.source("unused_code.rs")?);
    split(
        &selector,
        r#"fn partial_selections() -> impl Iterator<Item = Self> { (0..Self::ALL.bits()).map(|kinds| Self { kinds, ..Self::NONE }) }"#,
    )?;
    let reader = compact(&subject.source("cache/package_check.rs")?);
    split(&reader, r#"let entry = read_entry(root, key)?;"#)?;
    let body = cache_method(source, "has_validated_partial")?;
    let predicate=body.strip_prefix("cache.is_enabled() && SourceWarningSelection::partial_selections() .filter(|candidate| ")
        .and_then(|s|s.strip_suffix(") .any(|candidate| { cache .lookup::<P>(&self.cache_key(key, candidate)) .ok() .flatten() .is_some() })"))
        .ok_or("review validated partial receipt lookup and enumeration")?
        .replace("candidate.bits()", "bits").replace("requested.bits()", "requested");
    Ok(format!("bits < ALL && {predicate} && valid_entry"))
}

fn saved_check(_subject: &Subject, source: &str) -> Result<String> {
    // Abstract the file walk and the entry by their results. Retain each
    // short circuit, including the layout and cache policy decisions.
    let code = compact(&Regex::new(r"//[^\n]*")?.replace_all(source, ""));
    let body = section(
        &code,
        "fn checked_snapshot<P: Pipeline>(",
        "fn read_saved_sources(",
    )?;
    let (_, body) = split(body, "DeserializeOwned, { ")?;
    let (before, inputs) = split(body, "let mut manifests = ")?;
    let before = edits(
        before,
        &[
            (
                "let hash = crate::cache::package_check::source_hash(sources);",
                "",
            ),
            ("hash.as_str()", "current"),
        ],
    )?;
    let (manifest, checks) = split(inputs, "let build = manifest.package_file.build.as_ref()?;")?;
    split(
        manifest,
        r#"let (file, text) = manifests.next()?; if manifests.next().is_some() { return None; }"#,
    )?;
    split(
        manifest,
        r#"package_collection::parse_package_manifest(file, text).ok()?;"#,
    )?;
    let (guards, state) = split(checks, "let root_key = PackageKey")?;
    let guards = edits(
        guards,
        &[
            (
                "crate::output_layout::Layout::check(root, build).ok()",
                "layout",
            ),
            (
                "let cache_root = crate::cache::roots::configured_root(root, build)",
                "enabled",
            ),
        ],
    )?;
    split(
        state,
        r#"source_hashes: BTreeMap::from([(root_key.clone(), hash)])"#,
    )?;
    split(
        state,
        r#"cache_roots: crate::cache::roots::SemanticCacheRoots::single(root_key.clone(), cache_root)"#,
    )?;
    split(state, r#"cache_tag: PipelineTag::new(P::CACHE_TAG)"#)?;
    split(
        state,
        r#"Some(TypedPackageCollection { root_key, root_package: None, warnings: entry.warnings, operational_warnings: Default::default(), })"#,
    )?;
    let lookup = section(state, "let entry = ", "if std::env::var_os")?;
    let lookup = once(
        lookup,
        "state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, selection)",
        "candidate",
    )?;
    let start = section(
        &code,
        "fn analyze_in_session(",
        "let cached = match prime_only",
    )?;
    let policy = section(
        start,
        "let caches_enabled = crate::cache::policy::caches_enabled(); if ",
        "&& let Some(previous)",
    )?;
    split(
        start,
        r#"&& let Some(sources) = read_saved_sources(&canonical)"#,
    )?;
    for pipeline in ["Prime", "Full"] {
        split(
            &code,
            &format!(
                "checked_snapshot::<{pipeline}Pipeline>(&canonical, &sources, previous, selection)"
            ),
        )?;
    }
    Ok(format!(
        "if !({policy}) {{ return None; }} {before} manifest?; {guards} let entry = {lookup} Some(entry)"
    ))
}

fn check_publication(whole: &str) -> Result {
    split(
        whole,
        r#"let cache_state = PackageCheckCacheState::compute_with_policy(parsed_ws, P::CACHE_TAG, caches_enabled);"#,
    )?;
    split(
        whole,
        r#"if !caches_enabled { return Self { source_hashes: BTreeMap::new(), cache_roots: crate::cache::roots::SemanticCacheRoots::empty(), cache_tag, }; }"#,
    )?;
    split(
        whole,
        r#"let Some(root) = self.cache_root(key) else { return crate::cache::package_check::PackageCheckCache::disabled(); };"#,
    )?;
    split(
        whole,
        r#"warnings_by_package.insert(result.key.clone(), outcome.warnings);"#,
    )?;
    split(
        whole,
        r#"warnings: warnings_by_package .remove(&root_key) .expect("checked root package"),"#,
    )?;
    split(
        whole,
        r#"let typecheck_scope = (!reuse_validation).then(|| {"#,
    )?;
    split(
        whole,
        r#"let package_file = typecheck_scope .as_ref() .map(|_| P::typecheck_package_file(normalized.package())) .transpose() .map_err(one_stage_error)?;"#,
    )?;
    split(
        whole,
        r#"package: package_file .map(|file| assemble_scheduled_typecheck_package(normalized, typed_modules, file)),"#,
    )?;
    split(
        whole,
        r#"warnings: cached_warnings.unwrap_or(checked.warnings),"#,
    )?;
    split(
        whole,
        r#"let warning_facts = if collect_warnings { summary .modules .into_values() .map(|module| { let (ModuleWarningFacts::Cached(facts) | ModuleWarningFacts::Fresh(facts)) = module .warnings .expect("every module was forced or had cached warning facts"); (module.file_path, facts) }) .collect() } else { Vec::new() };"#,
    )?;
    split(
        whole,
        r#"let warnings = crate::unused_code::package_warnings( warning_facts, selection, parsed_pkg, normalized.package(), ); Ok(ScheduledTypecheckResult { warnings,"#,
    )?;
    split(
        whole,
        r#"crate::cache::package_check::PackageCheckEntry { package_file, warnings, }"#,
    )?;
    // The scheduler and validation matches must meet at the same binding.
    split(whole, "let checked = checked?;")?;
    // Timing includes failed checks. Follow the result through each
    // measurement to the propagation point before it can be published.
    split(
        whole,
        &compact(
            r#"let checked = checked?;
        let mut prime_stages = Default::default();
        let (typechecked, prime_validation) = match checked.package {
            Some(package) => {
                let start = Instant::now();
                let validated = crate::prime::typer::check_normalized_package_with_timing(
                    package, log_frontend_timing.then_some(&mut prime_stages),
                );
                let elapsed = start.elapsed();
                if let Some(recorder) = timings { recorder.phase("Kio′ validation", elapsed); }
                ( PackageTypecheckOutcome::Checked(Box::new(
                    validated.map_err(one_stage_error)?,
                )), elapsed, )
            }
            None => (PackageTypecheckOutcome::RefreshedWarnings, Duration::ZERO),
        };"#,
        ),
    )?;
    let store = section(
        whole,
        "let errors = package_stage_errors(&package_results);",
        "let duration = store_start.elapsed();",
    )?;
    split(
        store,
        r#"if !errors.is_empty() { return Err(AnalysisFailure::from_errors(errors, sources)); }"#,
    )?;
    split(
        store,
        r#"manifest_summaries.insert(result.key, outcome.manifest_summary); } PackageTypecheckOutcome::Checked(package)"#,
    )?;
    split(
        store,
        r#".filter(|key| !package_check_skipped.contains(*key))"#,
    )?;
    split(
        store,
        r#"let cache_key = cache_state.cache_key(key, selection);"#,
    )?;
    split(
        store,
        r#"let entry = cache_state.entry_for::<P::LoweredPhase>( key, summary.package.package_file().cloned(), warnings_by_package[key].clone(), );"#,
    )?;
    split(
        store,
        r#"let store_result = cache.store(&cache_key, &entry);"#,
    )?;
    Ok(())
}

fn last_arg(call: &str) -> Result<&str> {
    Ok(call
        .strip_suffix(',')
        .unwrap_or(call)
        .rsplit_once(',')
        .ok_or("missing call argument")?
        .1
        .trim())
}

fn warning_selection(_subject: &Subject, source: &str) -> Result<String> {
    let whole = compact(source);
    check_publication(&whole)?;
    let stage = section(
        &whole,
        "let package_check_lookup_start = Instant::now(); ",
        &compact(
            r#"let pipeline_typecheck = pipeline_typecheck_start.elapsed();
            if let Some(recorder) = timings {
                recorder.phase("Module checks and cache writes", pipeline_typecheck);
            }
            let checked = checked?;"#,
        ),
    )?;
    let hit = section(
        stage,
        "let package_check_hit = ",
        "; let package_check_skipped",
    )?;
    let entry = edits(
        hit,
        &[
            ("caches_enabled", "cache_reads_enabled"),
            (
                "cache_state.load_entry::<P::LoweredPhase>( &package_cache, key, selection, )",
                "candidate",
            ),
        ],
    )?;
    let skip = &unique(stage, r"let package_check_skipped = [^;]+;")?[0];
    let skipped = section(
        stage,
        "if package_check_skipped {",
        "let cached_warnings = ",
    )?;
    let value = section(skipped, "warnings: ", ", manifest_summary: None")?
        .replace(".expect(\"checked package cache hit\")", ".unwrap()");
    split(
        skipped,
        r#"typechecked: PackageTypecheckOutcome::Skipped, }); }"#,
    )?;
    split(
        stage,
        r#"let cached_warnings = package_check_hit.map(|entry| entry.warnings);"#,
    )?;
    let requested = unique(stage, r"let requested = ([^;]+);")?[1]
        .replace("SourceWarningSelection::NONE", "0u8");
    let reuse = section(
        stage,
        "let reuse_validation = ",
        "; let package_check_lookup = ",
    )?;
    let reuse = once(
        reuse,
        "cache_state.has_validated_partial::<P::LoweredPhase>( &package_cache, key, requested, )",
        "(cache_reads_enabled && receipt)",
    )?
    .replace("SourceWarningSelection::NONE", "0u8");
    let summary = section(
        stage,
        "let prepared = build_package_summary::<P>(",
        &compact(
            r#"); let summary_elapsed = summary_start.elapsed();
            if let Some(recorder) = timings {
                recorder .phase("Lowering, resolution and cache lookup", summary_elapsed);
            }
            let (lowering_context, summary) = prepared.map_err(one_stage_error)?;"#,
        ),
    )?;
    let read_facts = last_arg(summary)?.replace("SourceWarningSelection::NONE", "0u8");
    let (_, scheduler) = split(
        stage,
        "let checked = typecheck_package_with_summary_scheduler::<P>(",
    )?;
    let scheduler = scheduler
        .strip_suffix(");")
        .ok_or("review scheduler call")?
        .trim_end()
        .trim_end_matches(',');
    if summary.contains(';') || scheduler.contains(';') {
        return Err("expected only arguments before the timing measurement".into());
    }
    let (earlier, reuse_arg) = scheduler.rsplit_once(',').ok_or("missing reuse argument")?;
    let collect = last_arg(earlier)?;
    let reuse_arg = reuse_arg.trim();
    Ok(format!(
        r"let package_check_hit = {entry};
    {skip}
    if package_check_skipped {{ return Selection {{ work: Work::Replay, read_facts: false, collected: 0, warnings: {value} }}; }}
    let cached_warnings = match package_check_hit {{ Some(entry) => Some(entry.warnings), None => None }};
    let requested = {requested};
    let reuse_validation = {reuse};
    let read_facts = {read_facts};
    let collected = {collect};
    let fresh_warnings = if collected != 0 {{ fresh }} else {{ Seq::empty() }};
    let work = if {reuse_arg} {{ Work::RefreshWarnings }} else {{ Work::ValidatePackage }};
    let warnings = match cached_warnings {{ Some(warnings) => warnings, None => fresh_warnings }};
    Selection {{ work, read_facts, collected, warnings }}"
    ))
}

fn module_fact_decision(source: &str) -> Result<String> {
    let targets = section(
        source,
        "let force_targets: Vec<PackageModuleKey> =",
        "let forced_results:",
    )?;
    let force = compact(section(
        targets,
        "let module = &summary.modules[*module_path];",
        "})\n            .cloned()",
    )?)
    .replace("module.typed_hit.is_none()", "!typed_hit")
    .replace("module.warnings.is_none()", "!has_facts")
    .replace(
        "force_for_miss_consumers.contains(*module_path)",
        "miss_consumer",
    );
    let call = section(
        source,
        "let result = force_and_lower_module::<P>(",
        ")\n                    .map_err(one_stage_error);",
    )?;
    let collect = compact(last_arg(call)?)
        .replace(
            "summary.modules[module_path].warnings.is_none()",
            "!has_facts",
        )
        .replace("SourceWarningSelection::NONE", "0u8");
    let collect_warnings = unique(source, r"let collect_warnings = ([^;]+);")?[1]
        .replace("SourceWarningSelection::NONE", "0u8");
    let whole = compact(source);
    let publish = section(
        &whole,
        "Some(ModuleWarningFacts::Fresh(facts)) if ",
        " => { Some(facts) } _ => None, };",
    )?
    .replace("selection.bits()", "selection")
    .replace("SourceWarningSelection::ALL.bits()", "ALL");
    split(
        &whole,
        r#"let force_for_miss_consumers = if reuse_validation { Default::default() } else { force_lower_targets_for_miss_consumers(parsed_pkg, &summary.modules) };"#,
    )?;
    split(
        &whole,
        r#"let source_module = (selection != SourceWarningSelection::NONE).then(|| surface.clone());"#,
    )?;
    split(
        &whole,
        r#"let warnings = source_module.map(|source_module| { crate::unused_code::module_warnings( &summary.file_path, &source_module, &parsed_pkg.sources[&summary.file_path], operator_uses.iter(), selection, || false, ) .expect("command-line warning analysis cannot be canceled") .into_facts(selection.keep_fixes) }); Ok(ForcedLoweredModule { warnings,"#,
    )?;
    split(
        &whole,
        r#"cache.store_entry(&key, &typed, fresh_warnings, module_summary.typed_miss);"#,
    )?;
    split(
        &whole,
        r#"if (module_summary.typed_miss || fresh_warnings.is_some()) && let Some(key) = cache_state.key_for_active_cache("#,
    )?;
    split(
        &whole,
        r#"let typed = match (&module_summary.typed_hit, &typecheck_scope) { (Some(cached), _) => std::borrow::Cow::Borrowed(cached), (None, None) => return Ok(None), (None, Some(scope)) => {"#,
    )?;
    split(
        &whole,
        r#"let result = checked.map(|typed| { let Some(typed) = typed else { return (path.clone(), None, Duration::ZERO); };"#,
    )?;
    split(
        &whole,
        r#"let entry = cache.lookup_entry(&key, collect_warnings);"#,
    )?;
    split(
        &whole,
        r#"if let Some(entry) = entry { typed_hit_count += 1; typed_hit = Some(entry.module); warnings = entry .warnings .filter(|facts| { facts.matches_source( module_path.as_str(), &module.path, &parsed_pkg.sources[file_path], ) }) .map(ModuleWarningFacts::Cached);"#,
    )?;
    split(
        &whole,
        r#"if let Some(facts) = module.warnings { summary .modules .get_mut(&module.module_path) .expect("forced module came from summary") .warnings = Some(ModuleWarningFacts::Fresh(facts)); }"#,
    )?;
    Ok(format!(
        r"let has_facts = typed_hit && current_full_facts;
    let miss_consumer = !reuse_validation && needed_by_consumer;
    let collect_warnings = {collect_warnings};
    let force = {force};
    let publish = fresh_facts && ({publish}) && (typed_hit || !reuse_validation);
    (force, if force {{ {collect} }} else {{ 0u8 }}, publish)"
    ))
}

pub(super) fn project(subject: &Subject, template: &str) -> Result<String> {
    let source = subject.source("cmd/check.rs")?;
    let model = edits(
        template,
        &[
            ("INSERT_HEADER_CHECKS", &read_header(subject)?),
            ("INSERT_SELECTION", &warning_selection(subject, &source)?),
            ("INSERT_MODULE_DECISION", &module_fact_decision(&source)?),
            (
                "INSERT_PARTIAL_RECEIPT",
                &partial_receipt(subject, &source)?,
            ),
            ("INSERT_ENTRY_LOOKUP", &entry_lookup(subject, &source)?),
            ("INSERT_SAVED_HIT", &saved_check(subject, &source)?),
        ],
    )?;
    type Projection = fn(&Subject, &str) -> Result<String>;
    for (project, name, old, new) in [
        (
            saved_check as Projection,
            "ignore_selected_warnings",
            "state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, selection)?",
            "state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, SourceWarningSelection::ALL)?",
        ),
        (
            partial_receipt as Projection,
            "file_exists_as_receipt",
            ".lookup::<P>(&self.cache_key(key, candidate))\n                        .ok()\n                        .flatten()\n                        .is_some()",
            ".entry_path(&self.cache_key(key, candidate)).is_some_and(|p| p.is_file())",
        ),
        (
            warning_selection as Projection,
            "replace_checked_result",
            "let checked = checked?;",
            "let checked = checked?; let checked = Ok::<_, Vec<LocatedError>>(ScheduledTypecheckResult { package: None, ..checked }); let checked = checked?;",
        ),
        (
            warning_selection as Projection,
            "replace_scheduler_result",
            "let pipeline_typecheck = pipeline_typecheck_start.elapsed();",
            "let checked = checked.map(|mut c| { c.package = None; c }); let _ = (key, requested, reuse_validation); let pipeline_typecheck = pipeline_typecheck_start.elapsed();",
        ),
        (
            warning_selection as Projection,
            "publish_empty_vector",
            "warnings_by_package[key].clone()",
            "Vec::new()",
        ),
    ] {
        if project(subject, &once(&source, old, new)?).is_ok() {
            return Err(format!("accepted modified source at {name}").into());
        }
    }
    Ok(model)
}
