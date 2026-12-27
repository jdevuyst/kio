//! Derive source selection and strict exit behavior separately from the
//! complete inventory of declared warning categories.
use super::{Result, Subject, edits, section};
use crate::{between, compact, once, split, unique};
use fancy_regex::Regex;
use std::collections::BTreeSet;

fn request(subject: &Subject, template: &str) -> Result<String> {
    let source = compact(&subject.source("unused_code.rs")?);
    let mut kinds = section(
        &source,
        "pub enum SourceWarningKind { ",
        " } impl SourceWarningKind",
    )?
    .trim_end_matches(',')
    .split(", ")
    .map(|k| format!("SourceWarningKind::{k}"))
    .collect::<Vec<_>>();
    let mut supplied = section(
        &source,
        "for kind in [ ",
        " ] { if policy.visible(kind.code())",
    )?
    .trim_end_matches(',')
    .split(", ")
    .collect::<Vec<_>>();
    kinds.sort();
    supplied.sort();
    if kinds != supplied {
        return Err("warning policy must visit every source warning kind".into());
    }
    split(&source, r#"selection.kinds |= 1 << kind as u8;"#)?;
    split(
        &source,
        r#"const NONE: Self = Self { kinds: 0, keep_fixes: false, };"#,
    )?;
    let mask = unique(
        &source,
        r"pub\(crate\) const ALL: Self = Self \{ kinds: (0b[01]+)",
    )?;
    let full = &mask[1];
    if full[2..] != "1".repeat(kinds.len()) {
        return Err("review the mask of all source warnings".into());
    }
    let reporter = compact(&subject.source("cmd/compilation_warnings.rs")?);
    let decision = section(
        &reporter,
        "fn source_selection(&self) -> SourceWarningSelection { ",
        " } pub(crate) fn visible(",
    )?;
    let decision = edits(
        decision,
        &[
            (
                "std::env::var_os(\"KIO_DEBUG_CORPUS_WARNING_REPORT\").is_some()",
                "report",
            ),
            (
                "std::env::var_os(\"KIO_DEBUG_CORPUS_WARNING_SCOPE\").as_deref() != Some(std::ffi::OsStr::new(\"operational-only\"))",
                "!operational_only",
            ),
            ("SourceWarningSelection::for_policy(self)", "visible_mask"),
            ("SourceWarningSelection::ALL", "ALL"),
        ],
    )?;
    let cache = compact(&subject.source("cache/package_check.rs")?);
    split(&cache, r#"write_framed(&mut h, &[selection.bits()]);"#)?;
    split(
        &cache,
        r#"warning_kinds: selection.bits(), hex: h.finalize().to_hex().to_string(),"#,
    )?;
    let workspace = compact(&subject.source("cmd/check.rs")?);
    split(
        &workspace,
        r#"PackageCheckCacheKey::for_warnings( PackageName::from_package_key(key), self.cache_tag, self.source_hash(key), selection, )"#,
    )?;
    edits(
        template,
        &[
            ("INSERT_ALL_KINDS", full),
            ("INSERT_SOURCE_REQUEST", &decision),
        ],
    )
}

const RAW: &str = "warning report must receive the complete source and operational inventories";

fn check_raw_report(source: &str) -> Result {
    let before = compact(between(
        source,
        "    pub fn finish(\n",
        "        if strict\n",
    )?);
    let record = section(
        &before,
        "let record = WarningReport { ",
        " }; if let Err(error) = append_report(Path::new(&path), &record)",
    )?;
    if !Regex::new(r"(?:^|, )warnings,")?.is_match(record)?
        || !Regex::new(r"(?:^|, )operational: self(?:,|$)")?.is_match(record)?
    {
        return Err(RAW.into());
    }
    split(source, r#"let mut data = serde_json::to_vec(report)?;"#)?;
    Ok(())
}

fn warning_exit(source: &str) -> Result<String> {
    let strict = unique(source, r"let strict = [^;]+;")?;
    let (_, body) = split(source, "        if strict\n")?;
    let mut verdict = compact(
        body.trim_end()
            .strip_suffix("\n    }\n}")
            .ok_or("review finish boundary")?,
    );
    for (old, new) in [
        (
            "warnings.iter().any(|w| policy.visible(w.kind.code()))",
            "has_visible(warnings, ignored)",
        ),
        (
            "self .native_naming .iter() .any(|w| policy.visible(w.issue.code()))",
            "has_visible(operational.native_naming, ignored)",
        ),
    ] {
        verdict = verdict.replace(old, new);
    }
    let verdict = Regex::new(r"policy\.visible\(ProblemCode::(\w+)\)")?
        .replace_all(&verdict, "visible(ignored, Code::$1)");
    let verdict = Regex::new(r"!(self\.\w+)\.is_empty\(\)")?.replace_all(&verdict, "$1.len() != 0");
    Ok(format!(
        "{}\n    if strict {}",
        &strict[0],
        verdict.replace("self.", "operational.")
    ))
}

const DOC_ROOT: &str = "documentation links must not change source reachability";
fn declarations(subject: &Subject, source: &str) -> Result<(String, String)> {
    let graph = compact(source);
    let roots = section(
        &graph,
        "let mut graph = DeclarationGraph::new(offset); ",
        " let mut notes = HashMap::new();",
    )?;
    split(
        roots,
        r#"if declaration.visibility == Visibility::Public { graph.add_root(offset + index); }"#,
    )?;
    split(roots, r#"for (owner, provider, name) in &module.edges {"#)?;
    split(
        roots,
        r#"for (owner, provider, name, member) in &module.member_edges {"#,
    )?;
    let mut calls = Regex::new(r"graph\.(\w+)\(")?
        .captures_iter(roots)
        .map(|cap| Ok(cap?[1].to_owned()))
        .collect::<Result<Vec<_>>>()?;
    calls.sort();
    if calls != ["add_dependency", "add_dependency", "add_root"] {
        return Err("review declaration graph roots and edges".into());
    }
    let links = section(
        &graph,
        "let mut notes = HashMap::new(); ",
        " let live = graph.reachable();",
    )?;
    if Regex::new(r"\bgraph\b")?.is_match(links)? {
        return Err(DOC_ROOT.into());
    }
    split(links, r#"let location = link.location(path);"#)?;
    split(
        links,
        r#"let first = notes.entry(id).or_insert_with(|| location.clone());"#,
    )?;
    let location = compact(&subject.source("unused_code/doc_links.rs")?);
    split(
        &location,
        r#"DocumentationLink { path: path.to_owned(), span: self.span, line: self.line, column: self.column, }"#,
    )?;
    let order = unique(
        links,
        r"if \(&location.path, location.span.start\) ([<>]) \(&first.path, first.span.start\) \{ \*first = location; \}",
    )?;
    let declaration = section(
        &graph,
        "let id = index; index += 1; ",
        " let removal = (!graph.has_surviving_reference(id)",
    )?;
    let declaration = edits(
        declaration,
        &[
            ("live[id]", "source_live"),
            ("declaration.name.starts_with('_')", "underscored"),
            (
                "!selection.contains(kind)",
                "!(match kind { Kind::Private => private_selected, Kind::Scoped => scoped_selected })",
            ),
            (
                "let (kind, label) = match declaration.visibility",
                "let kind = match visibility",
            ),
            ("declaration.diagnose_private", "diagnose_private"),
            ("Visibility::PublicIn(_)", "Visibility::Scoped"),
            (
                "(SourceWarningKind::UnusedPrivateDeclaration, \"private\")",
                "Kind::Private",
            ),
            (
                "(SourceWarningKind::UnusedScopedDeclaration, \"scoped-public\")",
                "Kind::Scoped",
            ),
        ],
    )?;
    if declaration.matches("=> continue,").count() != 2
        || declaration.matches("{ continue; }").count() != 2
    {
        return Err("review declaration visibility, reachability and selection exclusions".into());
    }
    let declaration = declaration
        .replace("{ continue; }", "{ return None; }")
        .replace("=> continue,", "=> { return None; },");
    split(
        &graph,
        r#"let warning = ModuleWarning { documentation_link: notes.remove(&id), span: declaration.head,"#,
    )?;
    Ok((
        format!("{declaration} Some((kind, note))"),
        order[1].to_owned(),
    ))
}

pub(super) fn template(subject: &Subject, base: &str) -> Result<String> {
    let base = request(subject, base)?;
    let graph = subject.source("unused_code/reachability.rs")?;
    let (declaration, order) = declarations(subject, &graph)?;
    let changed = once(
        &graph,
        "if let Some(id) = target {",
        "if let Some(id) = target { graph.add_root(id);",
    )?;
    require_failure(declarations(subject, &changed), DOC_ROOT)?;
    edits(
        &base,
        &[
            ("INSERT_DECLARATION", &declaration),
            ("INSERT_ORDER", &order),
        ],
    )
}

fn require_failure<T>(result: Result<T>, expected: &str) -> Result {
    match result {
        Err(error) if error.to_string().starts_with(expected) => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(format!("modified source escaped projection: {expected}").into()),
    }
}

// Native naming issues carry their own codes. Each other category has a
// fixed code shared by all its entries.
type Category = (&'static str, &'static str, Option<&'static str>);
pub(super) const CATEGORIES: &[Category] = &[
    (
        "cache_write",
        "Vec<CacheWriteWarning>",
        Some("CacheWriteFailed"),
    ),
    ("native_naming", "Vec<NativeNamingWarning>", None),
    (
        "output_portability",
        "Vec<OutputPortabilityWarning>",
        Some("NonportableOutputPath"),
    ),
    ("signature", "bool", Some("UnrecordedSignatureBreak")),
    (
        "skipped_targets",
        "Vec<String>",
        Some("SkippedUnsupportedTarget"),
    ),
];

pub(super) fn model(template: &str, source: &str, categories: &[Category]) -> Result<String> {
    check_raw_report(source)?;
    let text = compact(source);
    let visible = section(
        &text,
        "fn visible(&self, code: ProblemCode) -> bool { ",
        " } pub(crate) fn write(",
    )?;
    if visible != "!self.ignored.contains(&code)" {
        return Err("review warning membership decision".into());
    }
    let decl = between(source, "pub(crate) struct OperationalWarnings {\n", "\n}")?;
    let mut seen = BTreeSet::new();
    let mut fields = Vec::new();
    let mut presence = Vec::new();
    for line in decl.lines().map(str::trim) {
        if line.is_empty() || line == r#"#[serde(skip_serializing_if = "Vec::is_empty")]"# {
            continue;
        }
        let field = unique(line, r"^pub (\w+): (bool|Vec<\w+>),$")?;
        let name = &field[1];
        let kind = &field[2];
        if !seen.insert(name.to_owned()) {
            return Err(format!("duplicate field {name}").into());
        }
        let Some((_, _, code)) = categories.iter().find(|&&(n, k, _)| n == name && k == kind)
        else {
            return Err(format!("review missing warning policy for {name}: {kind}").into());
        };
        if let Some(code) = code {
            let (typ, present) = if kind == "bool" {
                ("bool", format!("operational.{name}"))
            } else {
                ("Seq<u64>", format!("operational.{name}.len() > 0"))
            };
            fields.push(format!("{name}: {typ},"));
            presence.push(format!("({present} && !ignored.contains(Code::{code}))"));
        } else {
            fields.push(format!("{name}: Seq<Code>,"));
            presence.push(format!("has_unignored(operational.{name}, ignored)"));
        }
    }
    if seen.len() != categories.len() {
        return Err("review operational warning inventory".into());
    }
    let mut codes = Vec::new();
    for code in categories.iter().filter_map(|c| c.2) {
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    edits(
        template,
        &[
            ("INSERT_CODES", &codes.join(", ")),
            ("INSERT_OPERATIONAL_FIELDS", &fields.join("\n    ")),
            ("INSERT_OPERATIONAL_PRESENCE", &presence.join(" || ")),
            (
                "INSERT_VISIBLE",
                &visible.replace("self.", "").replace("&code", "code"),
            ),
            ("INSERT_WARNING_EXIT", &warning_exit(source)?),
        ],
    )
}

pub(super) fn controls(template: &str, source: &str) -> Result<(String, String)> {
    let record = "                warnings,\n                operational: self,";
    for changed in [
        record.replace("warnings,", "warnings: &[],"),
        record.replace("self,", "&empty,"),
    ] {
        require_failure(
            model(template, &once(source, record, &changed)?, CATEGORIES),
            RAW,
        )?;
    }
    let field = "    pub signature: bool,\n";
    let added = once(
        source,
        field,
        &format!("{field}    pub future_warning: Vec<String>,\n"),
    )?;
    require_failure(
        model(template, &added, CATEGORIES),
        "review missing warning policy for future_warning",
    )?;
    let mut future = CATEGORIES.to_vec();
    future.push(("future_warning", "Vec<String>", Some("FutureWarning")));
    let guard = "&& !self.skipped_targets.is_empty())";
    let handled = once(
        &added,
        guard,
        &format!(
            "{guard}\n                || (policy.visible(ProblemCode::FutureWarning) && !self.future_warning.is_empty())"
        ),
    )?;
    Ok((
        model(template, &added, &future)?,
        model(template, &handled, &future)?,
    ))
}
