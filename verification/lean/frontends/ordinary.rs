use super::macros::{ARROW, INVOKE, UNIT, declarations};
use super::*;
const DECLS: &str = r##"fn keep[T](a: T) -> T { a }
fn twice[T](a: T) -> T & T { (a, a) }
fn pick[T](a: T, _b: T) -> T { a }
pub host fn make[T]() -> T;
fn invoke[T](callback: . -> T) -> T { callback() }
pub host fn step(token: .) -> .;
"##;
const SAMPLES: &[(&str, &str)] = &[
    ("operand", "let y = keep(action()); y"),
    ("context", "keep(.(x) { x })"),
    ("let-boundary", "let f = keep(.(x) { x }); f"),
    ("typed-let", "let .(f: . -> .) = keep(.(x) { x }); f"),
    ("nested", "keep(keep(.(x) { x }))"),
    ("result-product", "twice(.(x) { x })"),
    ("output-conflict", "twice(())"),
    ("input-product", "let y = pick((action(), ())); y"),
    (
        "input-conflict",
        "let y = pick((action(), .(_u: .) -> . { () })); y",
    ),
    ("written", "let f = keep[. -> .](.(x) { x }); f(action())"),
    ("result-only", "make()"),
    ("no-anchor", "let f = make(); f"),
    ("inferred-let", "let f = keep(action); f(())"),
    ("nested-chain", "keep(pick((action(), ())))"),
    ("macro-in-call", "let f = keep(choose(.{ .(x) { x } })); f"),
    ("call-in-macro", "let f = choose(.{ keep(.(x) { x }) }); f"),
    (
        "callback-let",
        "let f = choose(.{ let g = keep(.(x) { x }); g }); f",
    ),
    (
        "callback-typed-let",
        "let f = choose(.{ let .(g: . -> .) = keep(.(x) { x }); g }); f",
    ),
    (
        "missing-relation",
        "let f = keep(choose(.{ .(x) { x } })); f",
    ),
    ("strict", "let f = keep(choose(.{ .(x) { x } })); f"),
    ("written-strict", "keep[. -> .](choose(.{ .(x) { x } }))"),
    ("product-strict", "twice(choose(.{ .(x) { x } }))"),
    ("scheme-components", "take_pair(both)"),
    ("scheme-hole", "take_pair[_](both)"),
    ("scheme-written", "take_pair[Poly](both)"),
    ("scheme-right", "take_right(right)"),
    ("scheme-result", "make_pair()"),
    ("scheme-conflict", "take_pair(mixed)"),
    ("whole-poly", "keep(choose(.{ .[A](x: A) { x } }))"),
    (
        "whole-poly-let",
        "let result = keep(choose(.{ .[A](x: A) { x } })); result",
    ),
    (
        "ordinary-unknown",
        "let f = invoke(.{ keep(.(x) { x }) }); f",
    ),
    ("ordinary-known", "invoke(.{ keep(.(x) { x }) })"),
    (
        "mixed-effect",
        "let y = choose(.{ keep(action(step(()))) }); y",
    ),
    ("abstract-expected", ".[A] { .(x) { x } }"),
    (
        "abstract-written",
        "let f = .[A] -> A -> A { .(x) { x } }; f",
    ),
    ("abstract-missing", "let f = .[A] { .(x) { x } }; f"),
    ("abstract-nested", ".[Outer] { .[Inner] { .(x) { x } } }"),
    ("abstract-kind", ".[*F] { () }"),
    ("abstract-annotation", ".[A] -> . -> . { .(x) { x } }"),
    ("abstract-incomplete", "let f = .[*F] { .[A] { () } }; ()"),
    ("abstract-scheme", ".[*F] { .[A] { .(x) { x } } }"),
    ("abstract-capture", "let f = .[Outer] { value }; f"),
];
fn prelude(name: &str) -> String {
    match name {
        "macro-in-call" => declarations(&[ARROW], INVOKE, false),
        "call-in-macro" => declarations(&[ARROW], INVOKE, false),
        "callback-let" => declarations(&[ARROW], INVOKE, false),
        "callback-typed-let" => declarations(&[ARROW], INVOKE, false),
        "missing-relation" => declarations(&[], INVOKE, false),
        "strict" => declarations(&[ARROW], INVOKE, true),
        "written-strict" => declarations(&[ARROW], INVOKE, true),
        "product-strict" => declarations(&[ARROW], INVOKE, true),
        n if n.starts_with("scheme-") => "mod api;
pub type Poly = [Z] Z -> Z;
pub host fn take_pair[T](pair: T & T);
pub host fn take_right[T](pair: . & T);
pub host fn make_pair[T]() -> T & T;
"
        .into(),
        "whole-poly" => declarations(&[], INVOKE, true),
        "whole-poly-let" => declarations(&[], INVOKE, true),
        "mixed-effect" => declarations(&[UNIT], INVOKE, false),
        _ => "mod api;\n".into(),
    }
}
fn diagnostic(name: &str) -> Result<&'static [&'static str]> {
    Ok(match name {
        "callback-let" => &["cannot infer type argument"],
        "ordinary-unknown" => &["cannot infer type argument"],
        "missing-relation" => &["cannot infer type argument"],
        "strict" => &["__type_view__", "inspected unresolved type information"],
        "let-boundary" => &["cannot infer type argument `T`"],
        "abstract-missing" => &["cannot synthesize the type", "parameter `x`"],
        "abstract-kind" => &[
            "type parameter `F` stands for a type constructor taking one ordinary type",
            "the function signature expects an ordinary type",
        ],
        "abstract-incomplete" => &["must bind a complete function scheme"],
        "abstract-annotation" => &["type mismatch", "expected `.`", "found `. -> .`"],
        "no-anchor" => &["cannot infer type argument `T`"],
        "output-conflict" => &["type mismatch", "`. & (. -> .)`", "`. & .`"],
        "scheme-conflict" => &["type mismatch", "expected", "found", ". -> ."],
        "input-conflict" => &["type mismatch", "`.`", "`. -> .`"],
        _ => return Err(format!("missing error for {name}").into()),
    })
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let rows = rows::<4>(w, "ordinary")?;
    sample_names(
        rows.iter().map(|r| r[0].as_str()),
        SAMPLES.iter().map(|r| r.0),
    )?;
    for ([name, code, target, predicted], &(_, expr)) in rows.into_iter().zip(SAMPLES) {
        let captures = name == "abstract-capture";
        let (params, args) = if captures {
            (
                "[Outer](action: . -> ., value: Outer)",
                "[Outer](action, value)",
            )
        } else if name.starts_with("scheme-") {
            (
                "(action: . -> ., both: Poly & Poly, right: . & Poly, mixed: Poly & (. -> .))",
                "(action, both, right, mixed)",
            )
        } else {
            ("(action: . -> .)", "(action)")
        };
        let sig = format!("{params} -> {target}");
        let source = format!(
            "{}{DECLS}pub fn witness{sig} {{ {expr} }}\n",
            prelude(&name)
        );
        let case = program(w, &format!("ordinary-{name}"), &source)?;
        let diag = if code == "0" {
            &[][..]
        } else {
            diagnostic(&name)?
        };
        observe(bins.full, &case, BUILD, code.parse()?, "", diag)?;
        if code != "0" {
            continue;
        }
        let out = case.join("out/prime");
        observe(bins.prime, &out, CHECK, 0, "", &[])?;
        let module = out.join("src/api.kio");
        let actual = read(&module)?;
        if matches!(
            name.as_str(),
            "typed-let" | "call-in-macro" | "macro-in-call"
        ) {
            let site = unique(&actual, r"\bkeep\s*\[\s*\.\s*->\s*\.\s*\]")?;
            fs::write(&module, once(&actual, &site[0], "keep")?)?;
            observe(bins.prime, &out, CHECK, 14, "", &[])?;
        }
        if name.starts_with("scheme-") {
            let site = unique(
                &actual,
                r"\b(take_pair|take_right|make_pair)\[(?:\[\w+\]\s*\w+\s*->\s*\w+|Poly)\]\(",
            )?;
            fs::write(&module, once(&actual, &site[0], &format!("{}(", &site[1]))?)?;
            observe(bins.prime, &out, CHECK, 14, "", &[])?;
        }
        if captures {
            // The inner and outer binders have the same kind.
            fs::write(
                &module,
                format!("{actual}\nfn captured{params} -> [Inner] Inner {{ {predicted} }}\n"),
            )?;
            observe(bins.prime, &out, CHECK, 14, "", &["type mismatch"])?;
        }
        let compare = |body: &str| {
            format!(
                "{actual}\nfn predicted{sig} {{ {body} }}\nequiv same_result{params} {{ witness{args}; predicted{args} }}\n"
            )
        };
        bins.residual(&out, &compare(&predicted), 0, PASS)?;
        if matches!(name.as_str(), "operand" | "mixed-effect") {
            bins.residual(&out, &compare("()"), 50, FAIL)?;
        }
        if name == "mixed-effect" {
            bins.residual(&out, &compare("step(action(()))"), 50, FAIL)?;
        }
    }
    returned(w, bins)?;
    nested(w, bins)
}

// Both placements pass standalone typing. Keep the function opaque so that
// specializing its operand early changes the residual term observed by equiv.
fn nested(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let cases = rows::<3>(w, "nested-stage")?;
    sample_names(
        cases.iter().map(|r| r[0].as_str()),
        ["left", "right"].into_iter(),
    )?;
    let params =
        "[*F](pair: [T] (T & T) -> (T & T), copy: [T] T -> T, make: . -> [A] F[A], other: F[.])";
    let args = "[F](pair, copy, make, other)";
    for [side, predicted, early] in cases {
        let operands = if side == "left" {
            "copy(make(())), other"
        } else {
            "other, copy(make(()))"
        };
        let sig = format!("{params} -> F[.] & F[.]");
        let source =
            format!("mod api; pub fn witness{sig} {{ let result = pair({operands}); result }}\n");
        let case = program(w, &format!("nested-{side}"), &source)?;
        observe(bins.full, &case, BUILD, 0, "", &[])?;
        let out = case.join("out/prime");
        let module = out.join("src/api.kio");
        let actual = read(&module)?;
        for (term, status, message) in [(predicted, 0, PASS), (early, 50, FAIL)] {
            let program = format!("{actual}\nfn predicted{sig} {{ {term} }}\n");
            fs::write(&module, &program)?;
            observe(bins.prime, &out, CHECK, 0, "", &[])?;
            bins.residual(
                &out,
                &format!(
                    "{program}equiv same_result{params} {{ witness{args}; predicted{args} }}\n"
                ),
                status,
                message,
            )?;
        }
    }
    Ok(())
}

fn returned(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let rows = rows::<2>(w, "returned-stage")?;
    sample_names(
        rows.iter().map(|row| row[0].as_str()),
        ["strict-mono", "strict-poly"].into_iter(),
    )?;
    for [name, term] in rows {
        let mono = name == "strict-mono";
        let ty = if mono { ". -> ." } else { "Poly" };
        let src = declarations(&[], INVOKE, true)
            + visibility::DECLS
            + &format!("pub fn witness() -> . -> . {{ keep[{ty}](choose(.{{ supply() }})) }}\n");
        let case = program(w, &format!("returned-stage-{name}"), &src)?;
        observe(bins.full, &case, BUILD, 0, "", &[])?;
        let out = case.join("out/prime");
        let module = out.join("src/api.kio");
        let actual = read(&module)?;
        let value = witness(&actual)?;
        if mono {
            let (_, operand) = split(&value, "keep[.->.](")?;
            let operand = operand.strip_prefix(',').unwrap_or(operand);
            if !operand.starts_with(".(){")
                || !operand.split('}').next().unwrap().contains("supply(())[.]")
            {
                return Err(
                    format!("expected monomorphic operand specialization in {actual}").into(),
                );
            }
        } else if !value.contains("keep[Poly](.(){supply(())}(()))[.]") {
            return Err(format!("expected returned-stage specialization in {actual}").into());
        }
        bins.specialize(&out, &actual, ". -> .", &term, "same_result")?;
        if !mono {
            let matched = unique(
                &actual,
                r"(keep\[Poly\])\((\.\(\)\s*\{\s*supply\(\(\)\)\s*\}\(\(\)\))\)\[\.\]",
            )?;
            let early = once(
                &actual,
                &matched[0],
                &format!("{}[.]({})", &matched[1], &matched[2]),
            )?;
            fs::write(case.join("premature.kio.txt"), &early)?;
            fs::write(&module, early)?;
            fs::write(
                case.join("premature.stderr"),
                observe(bins.prime, &out, CHECK, 14, "", &[])?,
            )?;
        }
        fs::write(module, actual)?;
    }
    println!(
        "Ordinary calls and lets: {} observations and both returned stages matched",
        SAMPLES.len()
    );
    Ok(())
}
