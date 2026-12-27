use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let mut cases = fs::read_dir(w.build.join("cases"))?
        .map(|x| x.map(|d| d.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    cases.sort();
    for (family, expected) in [
        ("header", 36),
        ("components", 2),
        ("modules", 16),
        ("forward", 2),
    ] {
        let mut before = BTreeSet::new();
        let mut after = BTreeSet::new();
        let (mut qualified, mut selective, mut forwarded, mut accepted) = (0, 0, 0, 0);
        for source in &cases {
            let name = source.file_name().ok_or("missing case name")?;
            if !name.to_string_lossy().starts_with(&format!("{family}-"))
                || read(source.join("expected.exit"))?.trim() != "0"
            {
                continue;
            }
            let package = w.build.join(name);
            super::super::copy_tree(source, &package)?;
            let client = package.join("src/client.kio");
            let input = read(&client)?;
            let original = input.clone() + &read(source.join("expected.equiv"))?;
            fs::write(&client, &original)?;
            observe(bins.full, &package, TEST, 0, "pass equiv `same`", &[])?;
            let redirect = |path: &Path, text: &str, old: &str, new: &str| -> Result {
                fs::write(path, text.replace(old, new))?;
                observe(bins.full, &package, TEST, 50, "fail equiv `same`", &[])?;
                Ok(())
            };
            match family {
                "header" if original.contains("q.id(x)") => {
                    redirect(&client, &original, "q.id(x)", "q.other(x)")?;
                    if input.contains("q.id(x)") {
                        qualified += 1;
                    } else {
                        selective += 1;
                    }
                }
                "components" if original.contains("nested(f)") => {
                    forwarded += 1;
                    redirect(&client, &original, "nested(f)", "nested(g)")?;
                    redirect(&client, &original, "nested(f)))(x)", "nested(f)))(y)")?;
                }
                "forward" => {
                    let provider = package.join("src/provider.kio");
                    let text = read(&provider)?;
                    let extra = "import extra { fn intercept }\n";
                    let pair = (
                        original.replacen(extra, "", 1),
                        BTreeMap::from([("provider.kio".to_string(), text.replacen(extra, "", 1))]),
                    );
                    if original.contains(extra) {
                        redirect(&client, &original, "send(())", "intercept(())")?;
                        after.insert(pair);
                    } else {
                        before.insert((
                            original.clone(),
                            BTreeMap::from([("provider.kio".to_owned(), text.clone())]),
                        ));
                    }
                    redirect(
                        &client,
                        &original,
                        "second as expected",
                        "first as expected",
                    )?;
                    fs::write(&client, &original)?;
                    redirect(&provider, &text, "ops.second(x)", "ops.first(x)")?;
                    if text.contains(extra) {
                        redirect(&provider, &text, "ops.second(x)", "intercept(x)")?;
                    }
                }
                "modules" => {
                    let (old, other) = if original.contains("m.choose[A]") {
                        ("m.choose", "f")
                    } else {
                        ("f", "m.choose")
                    };
                    let added = "import further { fn more }\n";
                    let mut siblings = BTreeMap::from([(
                        "probe.pkg.kio".to_owned(),
                        read(source.join("probe.pkg.kio"))?,
                    )]);
                    for file in fs::read_dir(source.join("src"))? {
                        let path = file?.path();
                        if path.extension().is_some_and(|ext| ext == "kio")
                            && path.file_name() != client.file_name()
                        {
                            siblings.insert(
                                path.file_name().unwrap().to_string_lossy().into_owned(),
                                read(path)?,
                            );
                        }
                    }
                    redirect(
                        &client,
                        &original,
                        &format!("= {old}[A]"),
                        &format!("= {other}[A]"),
                    )?;
                    if original.contains(added) {
                        after.insert((original.replacen(added, "", 1), siblings));
                        redirect(&client, &original, &format!("= {old}[A]"), "= more[A]")?;
                    } else {
                        before.insert((original.clone(), siblings));
                    }
                }
                _ => {}
            }
            accepted += 1;
        }
        let complete = match family {
            "forward" => before.len() == 1 && before == after,
            "header" => (qualified, selective) == (12, 12),
            "components" => forwarded == 1,
            "modules" => before == after && before.len() * 2 == expected,
            _ => unreachable!("known binding family"),
        };
        if !complete || accepted != expected {
            return Err(format!("incomplete {family} comparison of {accepted} clients").into());
        }
    }
    Ok(())
}
