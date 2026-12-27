//! Projections for reload, prompt name search and expression purity retry.
use super::{Expect, LIB, Subject};
use crate::{Result, once, split, unique};

fn part<'a>(text: &'a str, pattern: &str) -> Result<&'a str> {
    let capture = unique(text, &format!("(?s){pattern}"))?;
    Ok(capture.get(1).or_else(|| capture.get(0)).unwrap().as_str())
}

fn wrapper(subject: &Subject, expr: &str) -> Result<String> {
    // Membership of an injective decimal spelling is membership of its suffix.
    part(
        expr,
        concat!(
            r"let mut occupied = HashSet::new\(\);\s*",
            r"collect_identifiers\(original, &mut occupied\);\s*",
            r"collect_identifiers\(expr_src, &mut occupied\);\s*let mut n = start;"
        ),
    )?;
    let search = part(
        expr,
        r"fn fresh_wrapper_name\(.*?(let mut n = start;.*?\n    \})\n\}",
    )?;
    let search = once(
        search,
        r#"let candidate = format!("_expr{n}");"#,
        "let candidate = n;",
    )?;
    let guard = part(&search, r#"assert_ne!\(\s*n, start,\s*"[^"]*"\s*\);"#)?;
    let search = once(&search, guard, "assert(n != start);")?;
    let (head, body) = split(&search, "loop {")?;

    // Each wrapper must still parse on its own, and the retry must switch
    // to the other overlay before the second analysis.
    let mut retry = part(
        expr,
        r"fn query_expr_purity_for_repl\(.*?(let pure_wrap = .*?)\n\}",
    )?
    .to_owned();
    for (mode, suffix, bit) in [("pure", "_pure", true), ("ordinary", "", false)] {
        retry = once(
            &retry,
            &format!("let {mode}_wrap = SyntheticWrap::build{suffix}(&original, expr_src, n);"),
            &format!("let {mode}_wrap = {bit};"),
        )?;
        retry = once(
            &retry,
            &format!("{mode}_wrap.authenticate_parse_shape(original_item_count)?;"),
            &format!("{mode}_shape?;"),
        )?;
    }
    retry = once(
        &retry,
        "let (root, mut overlay) = session.query_sources(&module_file, &pure_wrap.source);",
        "let mut overlay = pure_wrap;",
    )?;
    retry = once(
        &retry,
        "overlay.insert(module_file.clone(), ordinary_wrap.source.clone());",
        "overlay = ordinary_wrap;",
    )?;
    let analysis = "analyze_prompt_expression(root, &overlay, &module_file)";
    if retry.matches(analysis).count() != 2 {
        return Err("review purity analyses".into());
    }
    retry = retry.replace(analysis, "(if overlay { pure } else { ordinary })");
    retry = once(
        &retry,
        "ordinary_wrap.classify_failure(&failure, &module_file, prompt)",
        "failure",
    )?;
    let proof = once(
        &subject.template("wrapper.rs.in")?,
        "HEAD",
        &format!("{head}loop"),
    )?;
    let proof = once(&proof, "BODY", &format!("{{{body}"))?;
    once(&proof, "RETRY", &retry)
}

fn session(subject: &Subject, expr: &str) -> Result<String> {
    let session = subject.source("repl_core/session.rs")?;
    let commands = subject.source("repl_core/commands.rs")?;
    let source = part(
        &session,
        r"let contents = ([^;]+);\s*\(path\.clone\(\), contents\.to_owned\(\)\)",
    )?;
    part(
        &session,
        r"tree\s*\.analysis\s*\.sources\s*\.iter\(\)\s*\.map\(\|\(path, text\)\|",
    )?;
    split(
        &session,
        "SourceOverlay::complete(tree.root.clone(), files)",
    )?;
    for wrap in ["wrap", "pure_wrap"] {
        split(
            expr,
            &format!("session.query_sources(&module_file, &{wrap}.source)"),
        )?;
    }
    if expr.contains("session.source_overlay()") {
        return Err("expression analysis must read the successful check".into());
    }
    split(
        expr,
        "overlay.insert(module_file.clone(), ordinary_wrap.source.clone());",
    )?;
    let refresh = part(
        &session,
        r"pub fn refresh\(&mut self\) -> Result<\(\), AnalysisFailure> \{(.*?)\n    \}",
    )?;
    let refresh = once(refresh, "*self", "*session")?;
    let refresh = once(&refresh, "self.refreshed()", "next")?;

    // Retain control flow and assignment. A diagnostic branch may not
    // update the session before returning an error.
    let mut load = part(
        &commands,
        r"fn cmd_enter\(.*?let surface = surface_module_path\(&key\);(.*?)// Report what was loaded",
    )?
    .to_owned();
    for (old, new) in [
        ("session.detect_source_changes().is_empty()", "unchanged"),
        ("session.refreshed()", "analysis"),
        (
            "let candidate = replacement.as_ref().unwrap_or(session);",
            "let candidate = replacement.unwrap_or(*session);",
        ),
        ("candidate.module_file(&key)", "target"),
        ("candidate.plan_load(&key)", "plan"),
        ("session.commit_load(&key, &staged);", "*session = staged;"),
    ] {
        load = once(&load, old, new)?;
    }
    for (pattern, replacement) in [
        (
            r"Err\(failure\) => \{\s*return format!\(.*?\n                \);\s*\}",
            "Err(_) => return false,",
        ),
        (
            r#"let known = candidate\.package_module_paths\(\);.*?return hint_for\(msg, "enter", arg\);"#,
            "return false;",
        ),
        (r"Err\(msg\) => return msg,", "Err(_) => return false,"),
    ] {
        let diagnostic = part(&load, pattern)?;
        if diagnostic.contains("*session") || diagnostic.contains("session.") {
            return Err("review side effects in REPL load diagnostic".into());
        }
        load = once(&load, diagnostic, replacement)?;
    }
    let retain = part(
        &session,
        r"self\.loaded\.retain\(\|path, entry\| (match .*?)\);",
    )?;
    let retain = once(retain, "&mut entry.kind", "kind")?;
    let retain = once(&retain, "owners.remove(path)", "owner")?;
    let mut proof = subject.template("session.rs.in")?;
    for (name, code) in [
        ("SOURCE", source),
        ("REFRESH", &refresh),
        ("LOAD", &load),
        ("RETAIN", &retain),
    ] {
        proof = once(&proof, name, code)?;
    }
    Ok(proof)
}

pub(super) fn check(subject: &Subject) -> Result {
    let expr = subject.source("repl_core/expr_query.rs")?;
    let check = |name: &str, proof: &str, mutants: &[(&str, &str, &str)]| -> Result {
        subject.verify(name, proof, LIB, Expect::Verified(5))?;
        for &(case, old, new) in mutants {
            subject.verify(
                case,
                &once(proof, old, new)?,
                LIB,
                Expect::Rejected(&["postcondition not satisfied"]),
            )?;
        }
        Ok(())
    };
    check(
        "session",
        &session(subject, &expr)?,
        &[
            (
                "wrong_file",
                "path == module { wrapped }",
                "path != module { wrapped }",
            ),
            (
                "publish_missing",
                "if target.is_none() {",
                "if target.is_none() { *session = candidate;",
            ),
            ("miss_save", "if unchanged {", "if true {"),
            ("ignore_reuse", "if unchanged {", "if false {"),
            ("drop_refresh", "*session = next?;", "let _ = next?;"),
            ("stale_owner", "*via = owner;", "let _ = owner;"),
        ],
    )?;
    check(
        "wrapper",
        &wrapper(subject, &expr)?,
        &[
            ("occupied", "if !occupied.contains", "if occupied.contains"),
            ("reuse_first", "return candidate;", "return start;"),
            (
                "retry_pure",
                "overlay = ordinary_wrap;",
                "overlay = pure_wrap;",
            ),
            ("skip_retry_shape", "ordinary_shape?;", "pure_shape?;"),
            (
                "ignore_pure_error",
                "else { ordinary }).is_ok()",
                "else { ordinary }).is_err()",
            ),
            (
                "drop_diagnostic",
                "Err(failure) => Err(failure)",
                "Err(_) => Err(0)",
            ),
        ],
    )
}
