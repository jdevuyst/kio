use super::macros::{ARROW, INVOKE, declarations};
use super::*;
pub(super) const POLY: &str = "__type_forall__(ct, __type_arity_zero__(ct), .(v) { __type_arrow__(ct, __type_var__(ct, v), __type_var__(ct, v)) })";
pub(super) const UNARY: &str = ". -> .";
pub(super) const DECLS: &str = r##"
pub type Poly = [A] A -> A;
fn poly[A](a: A) -> A { a }
fn supply() -> Poly { poly }
fn keep[T](a: T) -> T { a }
"##;
pub(super) const TWO: &str = r##"
pub type Poly = [A][B] A -> B -> A;
fn poly[A][B](a: A) -> B -> A { .(_b: B) { a } }
fn supply() -> Poly { poly }
fn keep[T](a: T) -> T { a }
"##;
pub(super) const BOTH: &str = "__type_forall__(ct, __type_arity_zero__(ct), .(x) { __type_forall__(ct, __type_arity_zero__(ct), .(y) { __type_arrow__(ct, __type_var__(ct, x), __type_arrow__(ct, __type_var__(ct, y), __type_var__(ct, x))) }) })";
pub(super) const CLOSED: &str = "__type_arrow__(ct, __type_unit__(ct), __type_arrow__(ct, __type_product__(ct, __type_unit__(ct), __type_unit__(ct)), __type_unit__(ct)))";
const SAMPLES: &[(&str, &str, &str, &str, bool)] = &[
    ("outer-mono", ". -> .", "", ". -> .", false),
    ("outer-poly", "Poly", "", ". -> .", false),
    ("implicit", "", "", ". -> .", false),
    ("whole", "", "", "Poly", false),
    ("local-mono", "", ". -> .", ". -> .", false),
    ("local-poly", "", "Poly", ". -> .", false),
    ("between", ". -> .", "Poly", ". -> .", false),
    ("nonunit", "", "", "(. & .) -> (. & .)", false),
    (
        "two-inside",
        ". -> (. & .) -> .",
        "",
        ". -> (. & .) -> .",
        true,
    ),
    (
        "two-middle",
        ". -> (. & .) -> .",
        "Poly",
        ". -> (. & .) -> .",
        true,
    ),
    ("two-outside", "", "", ". -> (. & .) -> .", true),
    ("two-complete", "", "", "Poly", true),
];

fn probe(outer: &str, inner: &str, result: &str, view: &str, body: &str, pair: bool) -> String {
    let recipe = format!(
        "__comptime_if_then_else__(ct)(__type_equal__(ct, target, {view}), .() {{ {INVOKE} }}, .() {{ __term_unit__(ct) }})"
    );
    let specialize = |name: &str, ty: &str| {
        if ty.is_empty() {
            name.to_string()
        } else {
            format!("{name}[{ty}]")
        }
    };
    let keep = specialize("keep", outer);
    let choose = specialize("choose", inner);
    let defs = if pair { TWO } else { DECLS };
    declarations(&[], &recipe, false)
        + defs
        + &format!("pub fn witness() -> {result} {{ {keep}({choose}(.{{ {body} }})) }}\n")
}

fn placement(term: &str, stage: &str, pair: bool) -> bool {
    let thunk = ".(){supply(())}(())";
    let param = if pair { "[A][B]A->B->A" } else { "[A]A->A" };
    let term = term.replace("keep[Poly]", &format!("keep[{param}]"));
    let generic = format!("keep[{param}]({thunk})");
    let args = "[.][.&.]";
    if stage == "unchanged" {
        return term.contains(&generic)
            && !term.contains(&format!("{generic}["))
            && (!pair || !term.contains(args));
    }
    if pair {
        if term.matches(args).count() != 1 {
            return false;
        }
        if stage == "after" {
            return term.contains(&format!("{generic}{args}"));
        }
    } else if let Some(arg) = stage.strip_prefix("after ") {
        return term.contains(&format!(
            "{generic}[{}]",
            arg.trim_matches(['(', ')']).replace(' ', "")
        ));
    }
    let site = match stage {
        "inside" => "supply(())",
        "between" => thunk,
        _ => return false,
    };
    let (prefix, suffix) = if pair {
        ("keep[.->(.&.)->.](", args)
    } else {
        ("keep[.->.](", "[.]")
    };
    term.contains(prefix) && term.contains(&format!("{site}{suffix}"))
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let table = rows::<4>(w, "visible")?;
    sample_names(
        table.iter().map(|r| r[0].as_str()),
        SAMPLES.iter().map(|x| x.0),
    )?;
    for ([name, observed, stage, predicted], &(_, outer, inner, result, pair)) in
        table.into_iter().zip(SAMPLES)
    {
        let case = program(w, &format!("visible-{name}"), "")?;
        if !matches!(observed.as_str(), "mono" | "poly") {
            return Err(format!("unexpected observation {observed}").into());
        }
        for (mode, ty) in [
            ("mono", if pair { CLOSED } else { ARROW }),
            ("poly", if pair { BOTH } else { POLY }),
        ] {
            fs::write(
                case.join("src/api.kio"),
                probe(outer, inner, result, ty, "supply()", pair),
            )?;
            if mode != observed {
                observe(
                    bins.full,
                    &case,
                    BUILD,
                    15,
                    "",
                    &[
                        "error[macro-error]",
                        "Macro `api.choose` produced `.`",
                        "Its declaration requires",
                    ],
                )?;
                continue;
            }
            observe(bins.full, &case, BUILD, 0, "", &[])?;
            let emitted = case.join("out/prime");
            let actual = read(emitted.join("src/api.kio"))?;
            if !placement(&witness(&actual)?, &stage, pair) {
                return Err(format!("{name}: expected {stage} in {actual}").into());
            }
            bins.specialize(&emitted, &actual, result, &predicted, "result")?;
        }
    }
    let case = program(w, "visible-unresolved", "")?;
    let reject = |src: String, status, diag: &[&str]| -> Result {
        fs::write(case.join("src/api.kio"), src)?;
        observe(bins.full, &case, CHECK, status, "", diag)?;
        Ok(())
    };
    reject(
        probe("", "", UNARY, ARROW, ".(x) { x }", false),
        15,
        &["__type_equal__", "inspected unresolved type information"],
    )?;
    reject(
        probe("Poly", UNARY, UNARY, ARROW, "supply()", false),
        14,
        &["type mismatch", "found `. -> .`"],
    )?;
    reject(
        probe("", "", ". -> !", POLY, "supply()", false),
        14,
        &["type mismatch", "expected `. -> !`"],
    )?;
    let partial = "[B] . -> B -> .";
    let result = ". -> (. & .) -> .";
    for (outer, inner, ty) in [
        ("", "", partial),
        (partial, "", result),
        (result, partial, result),
        ("", "", ". -> (. & .) -> (. & .)"),
    ] {
        reject(
            probe(outer, inner, ty, "target", "supply()", true),
            14,
            &["type mismatch"],
        )?;
    }
    println!(
        "{} paired macro observations and seven rejections matched",
        SAMPLES.len()
    );
    Ok(())
}
