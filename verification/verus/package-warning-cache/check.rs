//! Verify the conditions for warning replay, including cache provenance.
mod cache;
mod native;
mod reporter;
use super::{Expect, Subject};
use crate::{Result, edits, once, split};

fn section<'a>(source: &'a str, start: &str, end: &str) -> Result<&'a str> {
    let (_, tail) = split(source, start)?;
    split(source, end)?;
    Ok(split(tail, end)?.0.trim())
}

const FLAGS: &[&str] = &["--crate-type=lib", "--triggers-mode", "silent"];
const POST: &str = "error: postcondition not satisfied";
const EXIT: Expect<'static> =
    Expect::Rejected(&[POST, "ensures (status == ExitCode::WarningsDenied)"]);

pub(super) fn check(subject: &Subject) -> Result {
    let base = cache::project(subject, &subject.template("guard.rs")?)?;
    let template = reporter::template(subject, &base)?;
    let source = subject.source("cmd/compilation_warnings.rs")?;
    let model = reporter::model(&template, &source, reporter::CATEGORIES)?;
    subject.verify("package_warning_cache", &model, FLAGS, Expect::Verified(13))?;
    for (name, old, new) in [
        (
            "accept_edited_sources",
            "if current != previous",
            "if current == previous",
        ),
        ("ignore_output_alias", "layout?;", ""),
        ("accept_disabled_root", "enabled?;", ""),
        (
            "override_typed_consumer",
            "if !(skip_ok && caches_enabled)",
            "if !caches_enabled",
        ),
        (
            "documentation_keeps_code_live",
            "if source_live || underscored { return None; }",
            "if source_live || underscored || note.is_some() { return None; }",
        ),
        (
            "warn_about_ignored_declaration",
            "if !(match kind { Kind::Private => private_selected, Kind::Scoped => scoped_selected }) { return None; }",
            "",
        ),
        (
            "drop_documentation_note",
            "Some((kind, note))",
            "Some((kind, None))",
        ),
        (
            "select_later_documentation",
            "if earlier < 0",
            "if earlier > 0",
        ),
        (
            "omit_source",
            "if header.source != Some(current.source) { return false; }",
            "",
        ),
        (
            "omit_body",
            "if header.body != Some(current.body) { return false; }",
            "",
        ),
        (
            "empty_means_miss",
            r#"None => None };
    let requested"#,
            r#"None => None };
    let cached_warnings = match cached_warnings { Some(w) if w.len() == 0 => None, other => other };
    let requested"#,
        ),
        (
            "skip_fact_lookup",
            "let read_facts = requested != 0u8;",
            "let read_facts = false;",
        ),
        (
            "ignore_requested_subset",
            "let collected = requested;",
            "let collected = ALL;",
        ),
        (
            "filter_raw_inventory",
            r#"
    if report && !operational_only { ALL }"#,
            r#"
    if report && !operational_only { visible_mask }"#,
        ),
        (
            "skip_full_fallback",
            "if exact.is_some() || selection == ALL { return exact; }",
            "if true { return exact; }",
        ),
        (
            "ignore_fallback_mask",
            "Some(complete.filter(|warning: SourceRecord| selected_kind(selection, warning.kind)))",
            "Some(complete)",
        ),
        (
            "publish_partial_facts",
            "fresh_facts && (selection == ALL)",
            "fresh_facts",
        ),
        (
            "skip_module_refresh",
            "|| (collect_warnings && !has_facts)",
            "",
        ),
        (
            "drop_module_collection",
            "if force { if !has_facts { selection }",
            "if force { if !has_facts { 0u8 }",
        ),
        (
            "unvalidated_refresh",
            "(cache_reads_enabled && receipt)",
            "cache_reads_enabled",
        ),
        (
            "refresh_with_disabled_cache",
            "(cache_reads_enabled && receipt)",
            "receipt",
        ),
        (
            "refresh_typed_consumer",
            "let reuse_validation = skip_ok && ",
            "let reuse_validation = ",
        ),
        ("refresh_empty_selection", "&& requested != 0u8 &&", "&&"),
        ("refresh_without_decode", "&& decoded.is_some();", ";"),
        (
            "receipt_from_full",
            "bits < ALL && bits != requested && valid_entry",
            "bits <= ALL && bits != requested && valid_entry",
        ),
        (
            "receipt_from_requested",
            "bits < ALL && bits != requested && valid_entry",
            "bits < ALL && valid_entry",
        ),
        (
            "publish_facts_on_untyped_refresh",
            " && (typed_hit || !reuse_validation);",
            ";",
        ),
        (
            "reuse_facts_from_typed_miss",
            "let has_facts = typed_hit && current_full_facts;",
            "let has_facts = current_full_facts;",
        ),
        (
            "drop_replay",
            "Some(warnings) => warnings, None => fresh_warnings",
            "_ => fresh_warnings",
        ),
        (
            "report_is_informational",
            "let strict = deny || report.is_some();",
            "let strict = deny;",
        ),
        (
            "omit_output_portability",
            "|| (visible(ignored, Code::NonportableOutputPath) && operational.output_portability.len() != 0) ",
            "",
        ),
    ] {
        subject.verify(
            name,
            &once(&model, old, new)?,
            FLAGS,
            Expect::Rejected(&[POST]),
        )?;
    }
    // Weaken both sides of one step. The lineage proof still has to trace
    // the snapshot back to the original full validation.
    let inherited = "Identity { key, body, ..current }";
    if model.matches(inherited).count() != 2 {
        return Err("review receipt and admission rule".into());
    }
    let mixed = model.replace(
        inherited,
        "Identity { key, body, source: header.source.unwrap_or(current.source), ..current }",
    );
    subject.verify(
        "cross_source_lineage",
        &mixed,
        FLAGS,
        Expect::Rejected(&[POST, "matches_snapshot(chain[0].header, Identity"]),
    )?;
    for (name, old, new) in [
        (
            "count_ignored_source",
            "warnings.iter().any(|w| policy.visible(w.kind.code()))",
            "warnings.len() > 0",
        ),
        (
            "count_ignored_native_naming",
            r#"self
                    .native_naming
                    .iter()
                    .any(|w| policy.visible(w.issue.code()))"#,
            "self.native_naming.len() > 0",
        ),
        (
            "count_ignored_cache_write",
            "policy.visible(ProblemCode::CacheWriteFailed) && ",
            "",
        ),
    ] {
        let model = reporter::model(&template, &once(&source, old, new)?, reporter::CATEGORIES)?;
        subject.verify(name, &model, FLAGS, EXIT)?;
    }
    let (added, handled) = reporter::controls(&template, &source)?;
    subject.verify("unhandled_warning_field", &added, FLAGS, EXIT)?;
    subject.verify(
        "handled_warning_field",
        &handled,
        FLAGS,
        Expect::Verified(13),
    )?;
    native::check(&subject.work)
}
