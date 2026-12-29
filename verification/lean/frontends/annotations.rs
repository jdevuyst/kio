use super::*;

fn field(choice: &str, prefix: &str) -> String {
    if choice == "closed" {
        return ".".into();
    }
    let formal = if choice.ends_with("first") {
        "First"
    } else {
        "Second"
    };
    if choice.starts_with("bound-") {
        format!("([{prefix}_outer][{prefix}_inner] {formal} -> {prefix}_inner)")
    } else {
        formal.into()
    }
}

const CALL: &str = "pub fn probe() { consume(.(value: Outer[_][_]) { () }) }";

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    applied_holes(w, bins)?;
    // A speculative check of a dependent annotation must preserve the
    // first declaration error, including its original type argument.
    let prefix = "mod api;\ntype Use[*F] = F[.];\n";
    let invalid = "type Fail[X] = X & Use[.];";
    let local = "fn f(x: . & .) -> . & . { let .(t: Fail[_]) = x; t }";
    let lambda = "fn f() -> (. & .) -> (. & .) { .(t: Fail[_]) { t } }";
    for (name, declarations, value, argument) in [
        ("local", invalid.to_owned(), local, "`.`"),
        ("lambda", invalid.to_owned(), lambda, "`.`"),
        (
            "first",
            format!("type Earlier = Use[!];\n{invalid}"),
            local,
            "`!`",
        ),
        (
            "later",
            format!("{invalid}\ntype Later = Use[!];"),
            local,
            "`.`",
        ),
    ] {
        let case = program(
            w,
            &format!("alias-priority-{name}"),
            &format!("{prefix}{declarations}\n{value}\n"),
        )?;
        let log = observe(
            bins.full,
            &case,
            CHECK,
            14,
            "",
            &[
                "src/api.kio:3:",
                "error[type-error]",
                "parameter `[*F]` of `Use` expects a type constructor taking one ordinary type",
                &format!("{argument} is an ordinary type"),
            ],
        )?;
        if log.lines().filter(|line| line.contains(": error[")).count() != 1 {
            return Err(format!("expected only the declaration error\n{log}").into());
        }
    }
    let valid = program(
        w,
        "alias-priority-valid",
        &format!(
            "{prefix}type {{ List[T]: T {{ mk; get }} }}\n\
             type Ok[X] = X & Use[List];\n\
             fn f(x: . & List[.]) -> . & List[.] {{ let .(t: Ok[_]) = x; t }}\n"
        ),
    )?;
    observe(bins.full, &valid, CHECK, 0, "", &[])?;
    let written = format!(
        "mod api;\nimport provider {{ type Outer }}\nfn consume(callback: Outer[.][.] -> .) {{ () }}\n{CALL}\n"
    );
    let choices = ["closed", "first", "second", "bound-first", "bound-second"];
    let rows = rows::<4>(w, "annotations")?;
    if !rows
        .iter()
        .map(|r| (r[0].as_str(), r[1].as_str()))
        .eq(choices.into_iter().flat_map(|a| choices.map(|b| (a, b))))
    {
        return Err("incomplete annotation examples".into());
    }
    let mut admitted = 0;
    for [left, right, prediction, ty] in rows {
        let case = program(w, &format!("annotation-{left}-{right}"), &written)?;
        let alias = format!(
            "pub type Inner[First][Second] = {} & {};",
            field(&left, "Left"),
            field(&right, "Right")
        );
        fs::write(
            case.join("src/provider.kio"),
            format!("mod provider;\n{alias}\npub type Outer[A][B] = Inner[B][A];\n"),
        )?;
        if prediction == "ok" {
            if ty.is_empty() {
                return Err("missing model result type".into());
            }
            let shape = format!("{written}fn shape(value: Outer[(. -> .)][(. & .)]) -> ");
            fs::write(
                case.join("src/api.kio"),
                format!("{shape}{ty} {{ value }}\n"),
            )?;
            observe(bins.full, &case, BUILD, 0, "", &[])?;
            observe(bins.prime, &case.join("out/prime"), CHECK, 0, "", &[])?;
            if left == "first" && right == "second" {
                fs::write(
                    case.join("src/api.kio"),
                    format!("{shape}((. -> .) & (. & .)) {{ value }}\n"),
                )?;
                observe(bins.full, &case, CHECK, 14, "", &["type mismatch"])?;
            }
            admitted += 1;
        } else {
            let (source, binder) = split(&prediction, ":")?;
            let hole = CALL
                .match_indices('_')
                .nth(source.parse()?)
                .ok_or("invalid hole")?
                .0
                + 1;
            let name = ["Left_outer", "Left_inner", "Right_outer", "Right_inner"]
                .get(binder.parse::<usize>()?)
                .ok_or("invalid binder")?;
            let column = alias.find(&format!("[{name}]")).ok_or("missing binder")? + 1;
            let log = observe(bins.full, &case, CHECK, 14, "", &[])?;
            let primary = log
                .lines()
                .filter(|l| l.contains(": error["))
                .collect::<Vec<_>>();
            let locations = log.lines().map(str::trim).filter(|l| l.starts_with("--> "));
            if primary.len() != 1
                || !primary[0].starts_with(&format!("src/api.kio:4:{hole}: error[type-error]:"))
                || !primary[0].contains("cannot appear beneath a `forall`")
                || !locations.eq([format!("--> src/provider.kio:2:{column}")])
            {
                return Err(
                    format!("expected hole {hole} and provider binder {column}\n{log}").into(),
                );
            }
        }
    }
    println!(
        "Annotation routes: {admitted} of 25 admitted, remaining source and provider spans matched"
    );
    Ok(())
}

// A constructor hole can be applied by an alias even though the
// argument list is absent from the written placeholder.
fn applied_holes(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let declarations = "mod api;
type Use[*F] = F[.];
type Applied[*F][X] = F[X];
type Dup[*F] = F[.] & F[!];
type Repeat[*F] = F[F[.]];
type Quant[*F] = [X] F[X] -> X;
type { List[T]: T { mk; get } }
type { Other[T]: T { mk; get } }
type { Pair[T][U]: T & U { mk; get } }";
    for (name, body) in [
        (
            "alias",
            "fn f(x: List[.]) -> List[.] { let .(t: Use[_]) = x; t }",
        ),
        (
            "prefix",
            "fn f(x: Pair[!][.]) -> Pair[!][.] { let .(t: Use[_]) = x; t }",
        ),
        (
            "lambda",
            "fn f() -> List[.] -> List[.] { .(t: Use[_]) { t } }",
        ),
        (
            "return",
            "fn f() -> List[.] -> List[.] { .(t: List[.]) -> Use[_] { t } }",
        ),
        (
            "inner",
            "fn f(x: List[!]) -> List[!] { let .(t: Applied[_][_]) = x; t }",
        ),
        (
            "copies",
            "fn f(x: List[.] & List[!]) -> List[.] & List[!] { let .(t: Dup[_]) = x; t }",
        ),
        (
            "same-head",
            "fn f(x: List[List[.]]) -> List[List[.]] { let .(t: Repeat[_]) = x; t }",
        ),
        (
            "nested",
            "type Twice[*F][*G] = G[F[.]]; fn f(x: List[Other[.]]) -> List[Other[.]] { let .(t: Twice[_][_]) = x; t }",
        ),
    ] {
        let case = program(
            w,
            &format!("applied-hole-{name}"),
            &format!("{declarations}\n{body}\n"),
        )?;
        observe(bins.full, &case, BUILD, 0, "", &[])?;
        observe(bins.prime, &case.join("out/prime"), CHECK, 0, "", &[])?;
    }
    for (name, body, expected) in [
        (
            "suffix",
            "fn f(x: List[!]) -> List[!] { let .(t: Use[_]) = x; t }",
            "error[type-error]",
        ),
        (
            "different-heads",
            "fn f(x: List[Other[.]]) -> List[Other[.]] { let .(t: Repeat[_]) = x; t }",
            "error[type-error]",
        ),
        (
            "disagree",
            "fn f(x: List[.] & Other[!]) -> List[.] & Other[!] { let .(t: Dup[_]) = x; t }",
            "error[type-error]",
        ),
        (
            "bound",
            "fn f(x: [T] List[T] -> T) -> [T] List[T] -> T { let .(t: Quant[_]) = x; t }",
            "beneath a",
        ),
    ] {
        let case = program(
            w,
            &format!("applied-hole-{name}"),
            &format!("{declarations}\n{body}\n"),
        )?;
        observe(bins.full, &case, CHECK, 14, "", &[expected])?;
    }
    Ok(())
}
