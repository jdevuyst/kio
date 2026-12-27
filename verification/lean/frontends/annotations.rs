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
            case.join("provider.kio"),
            format!("mod provider;\n{alias}\npub type Outer[A][B] = Inner[B][A];\n"),
        )?;
        if prediction == "ok" {
            if ty.is_empty() {
                return Err("missing model result type".into());
            }
            let shape = format!("{written}fn shape(value: Outer[(. -> .)][(. & .)]) -> ");
            fs::write(case.join("api.kio"), format!("{shape}{ty} {{ value }}\n"))?;
            observe(bins.full, &case, BUILD, 0, "", &[])?;
            observe(bins.prime, &case.join("out/prime"), CHECK, 0, "", &[])?;
            if left == "first" && right == "second" {
                fs::write(
                    case.join("api.kio"),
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
                || !primary[0].starts_with(&format!("api.kio:4:{hole}: error[type-error]:"))
                || !primary[0].contains("cannot appear beneath a `forall`")
                || !locations.eq([format!("--> provider.kio:2:{column}")])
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
