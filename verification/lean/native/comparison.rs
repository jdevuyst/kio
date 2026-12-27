use super::*;

pub(super) fn check(w: &Workspace<'_>) -> Result {
    let ast = w.source("ast.rs")?;
    let code = "#[derive(Clone, Copy)]\n".to_owned()
        + &definitions(&ast, &["pub enum UfcsFlavor {", "impl UfcsFlavor {"])?;
    w.compare("splice", "splice", "production.rs", &code, &[])?;
    let resolve = w.source("pass/resolve.rs")?;
    let code = definitions(
        &resolve,
        &[
            "pub(crate) fn is_visible(",
            "pub(crate) fn intersect_visibility(",
            "pub(crate) fn visibility_covers(",
        ],
    )?;
    w.compare("header", "header", "production.rs", &code, &[])?;
    let cursor = w.source("normalization/execution/comparison.rs")?;
    let code = definition(&w.source("cmd/test.rs")?, "fn group_by_nf_eq_checked(")?
        + &definitions(&cursor, &["enum Tail {", "struct Args {", "impl Args {"])?;
    w.compare("equiv", "equiv", "production.rs", &code, &[])?;
    let core = w.source("normalization.rs")?;
    let funcs = range(&cursor, "    fn maps(", "    fn probe(")?
        .lines()
        .map(|l| l.strip_prefix("    ").unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n");
    let code = definitions(
        &cursor,
        &[
            "#[derive(Clone, Copy)]\nstruct Scope {",
            "#[derive(Default)]\nstruct Names {",
        ],
    )? + &definitions(&core, &["fn atom_eq_under(", "fn restore_renaming("])?
        + "impl Engine {\n"
        + &definitions(&funcs, &["fn maps(", "fn branch("])?
        + "}\n"
        + r#"impl Engine {
    fn restore(&mut self, equal: bool) -> Control {
        match self.frames.pop() {
"# + section(&cursor, "Some(Frame::Restore {", "_ => unreachable!")?
        + r#"
            None => panic!("missing branch restoration"),
        }
    }
}
"#;
    w.compare("residual", "residual", "production.rs", &code, &[])
}
