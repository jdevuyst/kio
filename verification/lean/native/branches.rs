//! Compile the actual match renderers with opaque recursive calls, then
//! decode complete statements. The package check separately reads public calls.
use super::{Workspace, definition, definitions, method};
use crate::{Result, unique};
use fancy_regex::Regex;

fn extract(w: &Workspace<'_>) -> Result<(String, String)> {
    let mut code = String::from("impl<P> Type<P> {\n");
    code += &method(
        &w.source("ast.rs")?,
        "pub fn right_spine_sum_slot_for_arity(",
    )?;
    code += "}\nconst JS_RESERVED_WORDS: &[&str] = &[];\n";
    let source = |path: &str| w.source(&format!("backends/{path}"));
    code += &definitions(
        &source("js/emit.rs")?,
        &[
            "fn mangle_js_ident(",
            "struct MatchEmit<'a> {",
            "struct MatchArmEmit<'a> {",
            "fn lower_enriched_match(",
            "fn lower_enriched_match_arm(",
        ],
    )?;
    // The synthetic binders p1, p2, ... cannot be host keywords.
    code += "const RUST_KEYWORDS: &[&str] = &[];\n";
    code += &definition(&source("rust/emit.rs")?, "fn escape_rust_keyword(")?;
    code += &definition(&source("swift/emit.rs")?, "fn swift_local_ident(")?;
    let hs = source("haskell/native.rs")?;
    code += "#[derive(Default)]\n";
    code += &definition(&hs, "struct BodyUses {")?;
    code += &definitions(
        &hs,
        &[
            "fn hs_local(",
            "fn render_native_pure_let(",
            "fn render_native_strict_force(",
        ],
    )?;
    code +=
        "fn paren_ty(ty: &str) -> String { assert_eq!(ty, \"Rank\"); ty.into() }\nimpl Context {\n";
    for (name, path) in [
        ("go", "go/emit.rs"),
        ("sw", "swift/emit.rs"),
        ("hs", "haskell/native.rs"),
    ] {
        let emit = method(&source(path)?, "fn emit_match(")?;
        code += &emit.replacen("fn emit_match(", &format!("fn emit_{name}("), 1);
    }
    for signature in [
        "fn emit_match_chain(",
        "fn emit_bound_body(",
        "fn value_reference(",
    ] {
        code += &method(&hs, signature)?;
    }
    code += "}\n";
    let rust = source("rust/emit.rs")?;
    code += "impl RustContext {\n";
    for signature in ["fn emit_match(", "fn emit_bound_body(", "fn local_value("] {
        code += &method(&rust, signature)?;
    }
    code += "}\n";
    let data = source("serialized_runtime_ir.rs")?;
    let matches = unique(
        &data,
        r"(?s)Expr::EnrichedMatch \{[^{}]*\} => \{(\s*let scrutinee_ty = .*?)\n        }",
    )?;
    let mut wire = definition(&data, "struct RuntimeArm {")?;
    wire += r#"
fn emit(scrutinee: &Expr, arms: &[EnrichedArm], scrutinee_ty: &Type<Routed>,
        scope: &Scope) -> RuntimeExpr {
    let types = Types;
    let result_ty = &0;
    let nested = |s: &Expr| RuntimeExpr::Token(render(s, &[]));
    let with_expected = |e: &Expr, expected: Option<&usize>| {
        assert_eq!(expected, Some(&0));
        RuntimeExpr::Token(render(e, &scope.0.borrow()))
    };
"#;
    wire += &matches[1];
    wire += "\n}\n";
    Ok((code, wire))
}

fn decode(lang: &str, mut text: &str) -> Result<Vec<String>> {
    let mut rows = Vec::new();
    let (start, arm, end) = match lang {
        "js" => (
            r##"\(\(\) => \{ const __sum = __kioSumPayload\(input, (\d+)\); switch \(__sum\[0\]\) \{ "##,
            r##"case (\d+): return \(\(p(\d+)\) => x(\d+)\)\(__sum\[1\]\); "##,
            r##"default: throw new Error("sum payload out of bounds"); } })()"##,
        ),
        "go" => (
            r##"_variant, _payload := kioSumPayload\(pkg.host, input, (\d+)\) switch _variant \{ "##,
            r##"case (\d+): p(\d+) := _payload _ = p\2 x(\d+) "##,
            r##"default: panic("kio erased body: invalid sum variant") }"##,
        ),
        "rs" => (
            r##"\{ let __m: ::std::rc::Rc<dyn ::std::any::Any> = input; let \(__variant, __payload\) = crate::__kio_runtime::sum_payload\(__m, (\d+)\); match __variant \{ "##,
            r##"(\d+) => \{ let p(\d+): ::std::rc::Rc<dyn ::std::any::Any> = __payload\.clone\(\); x(\d+) \}, "##,
            r##"_ => unreachable!("kio erased body: invalid sum variant") } }"##,
        ),
        "sw" => (
            r##"\{ \(\) -> Any in let __m = input; let \(__variant, __payload\) = kioSumPayload\(__m, (\d+)\); switch __variant \{ "##,
            r##"case (\d+): let k_p(\d+) = __payload; _ = k_p\2; return x(\d+); "##,
            r##"default: Swift::fatalError("kio erased body: invalid sum variant") } }()"##,
        ),
        "wire" => {
            for part in text.split(' ') {
                let m = unique(part, r"^p(\d+)=x(\d+)$")?;
                rows.push(format!("{},{}", &m[1], &m[2]));
            }
            return Ok(rows);
        }
        "hs" | "rank" => {
            let left = Regex::new(
                r"^\(case \((input|__r)\) of \{ Left k_p(\d+) -> \(x(\d+)\); Right __r -> \(",
            )?;
            while let Some(m) = left.captures(text)? {
                if &m[1] != if rows.is_empty() { "input" } else { "__r" } {
                    return Err("wrong Haskell scrutinee".into());
                }
                rows.push(format!("{},{}", &m[2], &m[3]));
                text = &text[m[0].len()..];
            }
            let last = if lang == "hs" {
                r"^\(let \{ k_p(\d+) = __r \} in k_p\1 `seq` \(x(\d+)\)\)$"
            } else {
                r"^\(let \{ k_p(\d+) :: Rank; k_p\1 = __r \} in seq @Rank k_p\1 \(x(\d+)\)\)$"
            };
            let tail = text
                .strip_suffix(&") })".repeat(rows.len()))
                .filter(|_| !rows.is_empty())
                .ok_or("missing Haskell branches")?;
            let m = unique(tail, last)?;
            rows.push(format!("{},{}", &m[1], &m[2]));
            return Ok(rows);
        }
        _ => return Err(format!("unrecognized branch renderer {lang}").into()),
    };
    let m = unique(text, &format!("^{start}"))?;
    rows.push(m[1].to_string());
    text = &text[m[0].len()..];
    let arm = Regex::new(&format!("^{arm}"))?;
    while let Some(m) = arm.captures(text)? {
        rows.push(format!("{},{},{}", &m[1], &m[2], &m[3]));
        text = &text[m[0].len()..];
    }
    if text != end {
        return Err(format!("review {lang} match emission: {text}").into());
    }
    Ok(rows)
}

fn render(w: &Workspace<'_>) -> Result<String> {
    let (code, wire) = extract(w)?;
    let mut cmd = w.compile(
        "branches",
        "KioSurface/branch_native.rs",
        &[("wire.rs", &wire), ("renderers.rs", &code)],
        &[],
    )?;
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let mut table = String::new();
    for line in String::from_utf8(output.stdout)?.lines() {
        let mut parts = line.splitn(3, ' ');
        let count = parts.next().ok_or("missing arm count")?;
        let lang = parts.next().ok_or("missing renderer")?;
        let decoded = decode(lang, parts.next().ok_or("missing emission")?)?;
        table += &format!("{count} {lang} {}\n", decoded.join(" "));
    }
    Ok(table)
}

pub(super) fn check(w: &Workspace<'_>) -> Result {
    std::fs::write(w.table("branches"), render(w)?)?;
    Ok(())
}
