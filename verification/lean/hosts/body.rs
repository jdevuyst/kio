//! Derive the admitted expression forms from the production phase, then
//! compare each independent host dispatch and the human-facing proof table.
use super::*;
use crate::lean::native::{definition, method};
use fancy_regex::Regex;

type Tags = BTreeSet<String>;

fn tags(text: &str, pattern: &str) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for m in Regex::new(pattern)?.captures_iter(text) {
        names.push(m?[1].to_owned());
    }
    Ok(names)
}

fn routed(source: &str) -> Result<Tags> {
    let phase = definition(source, "impl Phase for Routed {")?;
    let mut extensions = BTreeMap::new();
    for row in Regex::new(r"(?m)^    type (Expr\w+) = ([^;]+);")?.captures_iter(phase.as_str()) {
        let row = row?;
        extensions.insert(row[1].to_owned(), row[2].to_owned());
    }
    let variants = definition(source, "pub enum Expr<P: Phase = Surface> {")?;
    let all = tags(&variants, r"(?m)^    (\w+)")?;
    let mut found = Vec::new();
    let mut admitted = Tags::new();
    let witness = Regex::new(r"(?m)^        ext: P::(\w+),")?;
    for m in Regex::new(r"(?ms)^    (\w+) \{\n(.*?)^    \},")?.captures_iter(variants.as_str()) {
        let m = m?;
        found.push(m[1].to_owned());
        if let Some(ext) = witness.captures(&m[2])?
            && extensions
                .get(&ext[1])
                .ok_or("unknown expression extension")?
                == "Never"
        {
            continue;
        }
        admitted.insert(m[1].to_owned());
    }
    if found != all || admitted.is_empty() {
        return Err("review changed Expr variant syntax".into());
    }
    Ok(admitted)
}

fn arms(body: &str, indent: usize) -> Result<Tags> {
    let starts = Regex::new(&format!(
        r"^{}(?:\| )?(?:crate::ast::)?Expr::",
        " ".repeat(indent)
    ))?;
    let arm = Regex::new(r"\bExpr::(\w+)\s*\{")?;
    let mut result = Tags::new();
    for line in body.lines() {
        if !starts.is_match(line)? {
            continue;
        }
        let pattern = line.split("//").next().unwrap().split("=>").next().unwrap();
        for m in arm.captures_iter(pattern) {
            result.insert(m?[1].to_owned());
        }
    }
    Ok(result)
}

fn same(name: &str, a: &Tags, b: &Tags) -> Result {
    let delta = a.symmetric_difference(b).collect::<Vec<_>>();
    if !delta.is_empty() {
        return Err(format!("{name}: changed expression dispatch {delta:?}").into());
    }
    Ok(())
}

fn haskell(source: &str, expected: &Tags) -> Result {
    let mut pure = expected.clone();
    pure.remove("LowHostCall");
    pure.remove("LowTypeApplication");
    let mut effectful = expected.clone();
    for leaf in [
        "Unit",
        "StrLit",
        "IntLit",
        "FloatLit",
        "BoolLit",
        "LowBoundRef",
        "LowHostFnValueRef",
        "LowModuleFnValueRef",
    ] {
        effectful.remove(leaf);
    }
    same(
        "Haskell pure",
        &arms(&method(source, "fn emit_pure(")?, 12)?,
        &pure,
    )?;
    same(
        "Haskell effectful",
        &arms(&method(source, "fn emit_effectful(")?, 12)?,
        &effectful,
    )?;
    same(
        "Haskell children",
        &arms(&definition(source, "fn routed_expr_children(")?, 8)?,
        &effectful,
    )
}

fn serialized(wire: &str, expected: &Tags) -> Result {
    let schema = tags(
        &definition(wire, "enum RuntimeExpr {")?,
        r"(?m)^    (\w+) \{",
    )?;
    same("runtime schema", &schema.into_iter().collect(), expected)?;
    let writer = definition(wire, "fn runtime_expr_expected(")?;
    let mut emitted = Tags::new();
    for block in Regex::new(r"(?m)^        (?=Expr::)")?.split(writer.as_str()) {
        let block = block?;
        let outputs = tags(block, r"\bRuntimeExpr::(\w+)\s*\{")?;
        if !outputs.is_empty() {
            let variant = unique(block, r"^Expr::(\w+)")?;
            if outputs != [&variant[1]] {
                return Err(format!("{} serialized as {outputs:?}", &variant[1]).into());
            }
            emitted.insert(variant[1].to_owned());
        }
    }
    same("runtime writer", &emitted, expected)
}

pub(super) fn check(w: &Workspace<'_>, _: &Compilers<'_>) -> Result {
    let expected = routed(&w.source("ast.rs")?)?;
    let backend = |path: &str| w.source(&format!("backends/{path}"));
    for (name, body, indent) in [
        (
            "JavaScript",
            definition(&backend("js/emit.rs")?, "\nfn lower_expr(")?,
            8,
        ),
        ("Go", method(&backend("go/emit.rs")?, "fn emit_into(")?, 12),
        (
            "Rust",
            method(&backend("rust/emit.rs")?, "fn emit_expr(")?,
            12,
        ),
        (
            "Swift",
            method(&backend("swift/emit.rs")?, "fn emit_expr(")?,
            12,
        ),
    ] {
        // These matches also eliminate impossible phase witnesses.
        same(
            name,
            &arms(&body, indent)?
                .intersection(&expected)
                .cloned()
                .collect(),
            &expected,
        )?;
    }
    let hs = backend("haskell/native.rs")?;
    haskell(&hs, &expected)?;
    let block = method(&hs, "fn emit_effectful(")?;
    let start = block
        .find("            Expr::Let {")
        .ok_or("missing Let arm")?;
    let end = start
        + block[start..]
            .find("\n            Expr::")
            .ok_or("missing following arm")?;
    let damaged = crate::once(
        &hs,
        &block,
        &format!(
            "{}            // Expr::Let {{ .. }}{}",
            &block[..start],
            &block[end..]
        ),
    )?;
    if !matches!(haskell(&damaged,&expected),Err(e) if e.to_string()=="Haskell effectful: changed expression dispatch [\"Let\"]")
    {
        return Err("failed to detect missing effectful Let".into());
    }
    serialized(&backend("serialized_runtime_ir.rs")?, &expected)?;
    let java = method(&backend("java/runtime.java")?, "private Object eval(")?;
    same(
        "Java",
        &tags(&java, r#"(?m)^        case "(\w+)":"#)?
            .into_iter()
            .collect(),
        &expected,
    )?;
    let python: Tags =
        serde_json::from_value(python(w, "dispatch", &backend("python/runtime.py")?)?)?;
    same("Python", &python, &expected)?;
    let build = w.source("cmd/build.rs")?;
    for host in ["js", "ts"] {
        if !definition(&build, &format!("fn {host}_backend("))?
            .contains("backends::js::lower_package_to_factory_module_with_histories(")
        {
            return Err(format!("review {host} body delegation").into());
        }
    }
    let proof = w.harness("Backend.md")?;
    let table = crate::between(&proof, "### Composing an expression body\n", "\n### ")?;
    let rows = tags(table, r"(?m)^\| ((?:`\w+`(?:, )?)+) \|")?;
    let mut doc = tags(&rows.join(" "), r"`(\w+)`")?;
    doc.sort();
    if !doc.iter().eq(&expected) {
        return Err("update the body proof table to match the production inventory".into());
    }
    println!(
        "Verified {} routed expressions against host dispatch and documentation",
        expected.len()
    );
    Ok(())
}
