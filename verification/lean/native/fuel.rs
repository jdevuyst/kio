//! Exercise production measure, projection and argument walkers at entry and recursion.
use super::*;
use crate::unique;
use fancy_regex::Regex;
use std::collections::BTreeSet;

fn arguments(w: &Workspace<'_>) -> Result<String> {
    let s = w.source("pass/typecheck_core/aliases.rs")?;
    Ok("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n".to_owned()
        + range(&s, "struct AliasViewId(", "enum AliasViewScope<")?
        + "impl Arena {\n"
        + &methods(&s, &["fn activate_arena(", "fn arg_rope_len("])?
        + range(&s, "    fn arg_leaf(", "    fn resolve_alias(\n")?
        + "}\n")
}

fn inventory(w: &Workspace<'_>) -> Result<String> {
    let src = w.source("comptime.rs")?;
    let binding = unique(&src, r"(?m)^(pub enum ComptimeBuiltin \{\n[^{}]+)\n\}$")?;
    let declaration = &binding[1];
    let mut names = Vec::new();
    for line in declaration.lines().skip(1) {
        let name = line.trim().trim_end_matches(',');
        if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Err(format!("unexpected builtin {line}").into());
        }
        names.push(format!("Self::{name}"));
    }
    let types = range(
        &src,
        "    pub fn is_type_name(",
        "    pub fn is_value_name(",
    )?;
    let folds = range(&src, "    pub fn is_fold(", "    pub fn is_term_helper(")?;
    let engine = w.source("normalization/execution.rs")?;
    let branch = w.source("normalization/execution/branch_callback.rs")?;
    let primitive = range(&engine, "    fn primitive(", "    fn reflect(")?;
    let reflect = range(&engine, "    fn reflect(", "    fn structural_recur(")?;
    let mut guards = Vec::new();
    let guard =
        Regex::new(r"(?ms)^        if (matches!\(\n +builtin,\n[^)]+\)) \{\n(.*?)^        \}$")?;
    let dispatch = r"return self\.(\w+)\(";
    for entry in guard.captures_iter(reflect) {
        let entry = entry?;
        guards.push((
            unique(&entry[2], dispatch)?[1].to_owned(),
            entry[1].to_owned(),
        ));
    }
    let callback = w.source("normalization/execution/callback.rs")?;
    let kinds = range(
        &callback,
        "pub(super) enum Kind",
        "pub(super) fn handler_expr(",
    )?;
    let route = section(
        reflect,
        "if let Some(kind) = callback::kind(builtin) {",
        "\n        }",
    )?;
    split(route, "return match kind {")?;
    for (kind, method) in [
        ("Binder", "binder_callback"),
        ("Branch", "reflected_branch"),
    ] {
        split(
            route,
            &format!("callback::Kind::{kind} => self.{method}(source, result),"),
        )?;
        guards.push((
            method.to_owned(),
            format!("matches!(callback::kind(builtin), Some(callback::Kind::{kind}))"),
        ));
    }
    let mut names_found = guards.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>();
    names_found.sort();
    let mut calls = Regex::new(r"(?:return |=> )self\.(\w+)\(")?
        .captures_iter(reflect)
        .map(|r| r.map(|c| c[1].to_owned()))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    calls.sort();
    if names_found
        != [
            "binder_callback",
            "fold_items",
            "reflected_branch",
            "type_fold",
        ]
        || calls
            != [
                "binder_callback",
                "fold_items",
                "reflected_branch",
                "structural_recur",
                "type_fold",
            ]
    {
        return Err("review reflection routes and their dispatch guards".into());
    }
    guards.push((
        "thunk".into(),
        unique(primitive, r"if (builtin == ComptimeBuiltin::\w+) \{")?[1].to_owned(),
    ));
    guards.push((
        "recur".into(),
        unique(
            reflect,
            r"if (builtin == ComptimeBuiltin::\w+)\s+&& let Some\(\[fuel,",
        )?[1]
            .to_owned(),
    ));
    guards.push(("boolean".into(),unique(&branch,r"if (matches!\(\s+source\.builtin,\s+[^)]+\)) \{[^{}]*\{\s*return None;\s*\}\s*return Some\(\(Finish::Boolean,")?[1].replace("source.builtin","builtin")));
    for (source, call) in [
        (primitive, "return self.task(Task::Handler {"),
        (
            reflect,
            "return self.structural_recur(fuel, input, step, result);",
        ),
        (reflect, "reflect_leaf(builtin, &args, self.ctx)"),
    ] {
        split(source, call)?;
    }
    let predicates = guards
        .into_iter()
        .map(|(name, test)| format!("fn {name}(builtin: ComptimeBuiltin) -> bool {{ {test} }}\n"))
        .collect::<String>();
    Ok(format!(
        "#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n{declaration}\n}}\nimpl ComptimeBuiltin {{\n{types}{folds}const ALL: &[Self] = &[{}];\n}}\nmod callback {{ use super::*;\n{kinds}}}\n{predicates}",
        names.join(", ")
    ))
}

pub(super) fn check(w: &Workspace<'_>) -> Result {
    let recursion = w.source("normalization/structural_recursion.rs")?;
    let fills = w.source("pass/typecheck_core/apply/fills.rs")?;
    let code = "impl Projected {\n".to_owned()
        + range(
            &fills,
            "    pub(crate) fn structural_measure(",
            "    pub(crate) fn authenticates_fill_destination(",
        )?
        + "}\n"
        + range(
            &fills,
            "fn projected_type_measure(",
            "pub(crate) fn projected_term_type(",
        )?
        + "#[derive(Clone, Copy)]\n"
        + range(
            &recursion,
            "enum FuelMeasureMode {",
            "fn refl_type_measure(",
        )?;
    let mut cmd = w.compile(
        "fuel",
        "KioSurface/fuel_table.rs",
        &[
            ("materializer.rs", &arguments(w)?),
            ("arguments.rs", &w.harness("arguments.rs")?),
            ("builtins.rs", &inventory(w)?),
            ("inventory.rs", &w.harness("inventory.rs")?),
            ("walkers.rs", &code),
        ],
        SURFACE,
    )?;
    let table = w.table("fuel");
    let data = read(&table)?;
    let labels = data
        .lines()
        .map(|line| line.split(' ').next().unwrap())
        .collect::<BTreeSet<_>>();
    let seeds = labels
        .iter()
        .filter(|s| !s.contains('/'))
        .collect::<Vec<_>>();
    if seeds.len() < 34
        || labels.len() != data.lines().count()
        || labels.len() != seeds.len() * (seeds.len() + 2)
        || seeds.iter().any(|a| {
            !labels.contains(format!("{a}/").as_str())
                || seeds
                    .iter()
                    .any(|b| !labels.contains(format!("{a}/{b}").as_str()))
        })
    {
        return Err("expected fuel witnesses, wrappers and ordered pairs".into());
    }
    run(
        "fuel",
        cmd.arg(w.table("ropes")).stdin(fs::File::open(table)?),
    )
}
