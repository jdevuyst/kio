//! Decode product-let witnesses independently of the Lean renderer.
use super::frontends::observe;
use super::{Compilers, Result, Workspace};
use crate::{once, read, unique};
use std::{collections::BTreeSet, fs};

const MANIFEST: &str =
    "pkg probe;\nbridge { api }\nbuild { target kio-prime { out \"image/\" } }\n";
const TEMPLATE: &str = "mod api;
type { Left: . }
type { Right: . }
fn probe(a: Left, b: Right) -> Left & Right {
BINDING
  (f(a), g(b))
}
equiv preserves_pair(a: Left, _other: Left, b: Right) {
  probe(a, b);
  (a, b)
}
";

fn decode(text: &str) -> Result<String> {
    let binding = unique(
        text,
        r"(?m)^  let \.\(f(?:: (_|Left -> Left))?, g(?:: (_|Right -> Right))?\) = \(\.\(x(: Left)?\) \{ x \}, \.\(y(: Right)?\) \{ y \}\);$",
    )?;
    if text != once(TEMPLATE, "BINDING", &binding[0])? {
        return Err("unexpected probe declarations or observation".into());
    }
    let leaf = |i: usize| match binding.get(i).map(|m| m.as_str()) {
        None => "omitted",
        Some("_") => "hole",
        Some(_) => "concrete",
    };
    let param = |i: usize| {
        if binding.get(i).is_some() {
            "typed"
        } else {
            "bare"
        }
    };
    Ok([leaf(1), leaf(2), param(3), param(4)].join("-"))
}

pub(super) fn check(w: &Workspace<'_>, bins: Option<&Compilers<'_>>) -> Result {
    let work = w.build.join("surface-let");
    let cases = work.join("cases");
    let mut seen = BTreeSet::new();
    let (mut accepted, mut rejected) = (0, 0);
    for dir in fs::read_dir(&cases)? {
        let case = dir?.path();
        let source = read(case.join("src/api.kio"))?;
        let key = decode(&source)?;
        if !case.ends_with(&key)
            || !seen.insert(key)
            || read(case.join("probe.pkg.kio"))? != MANIFEST
        {
            return Err(format!("incorrectly rendered row {}", case.display()).into());
        }
        if let Some(bins) = bins {
            let expected = read(case.join("expected.exit"))?;
            match expected.trim() {
                "0" => {
                    observe(
                        bins.full,
                        &case,
                        &["test", "--no-cache"],
                        0,
                        "1/1 equiv block passed",
                        &[],
                    )?;
                    observe(
                        bins.full,
                        &case,
                        &["build", "--no-cache", "kio-prime"],
                        0,
                        "",
                        &[],
                    )?;
                    observe(
                        bins.prime,
                        &case.join("image"),
                        &["check", "--no-cache"],
                        0,
                        "",
                        &[],
                    )?;
                    accepted += 1;
                }
                "14" => {
                    observe(bins.full, &case, &["test", "--no-cache"], 14, "", &[])?;
                    rejected += 1;
                }
                _ => return Err(format!("unexpected model exit {expected}").into()),
            }
        }
    }
    // The decoder's two leaves have three choices and its two lambdas have two.
    if seen.len() != 3 * 3 * 2 * 2 {
        return Err("incomplete product-let examples".into());
    }
    let source = read(cases.join("concrete-hole-bare-typed/src/api.kio"))?;
    if decode(&once(&source, "g: _)", "g)")?)? != "concrete-omitted-bare-typed" {
        return Err("failed to detect erased hole".into());
    }
    if let Some(bins) = bins {
        if (accepted, rejected) != (12, 24) {
            return Err("wrong product-let acceptance counts".into());
        }
        let control = work.join("WrongResult");
        fs::create_dir(&control)?;
        fs::create_dir(control.join("src"))?;
        fs::write(control.join("probe.pkg.kio"), MANIFEST)?;
        let source = read(cases.join("concrete-concrete-bare-bare/src/api.kio"))?;
        fs::write(
            control.join("src/api.kio"),
            once(&source, "  (a, b)\n}", "  (_other, b)\n}")?,
        )?;
        for (verb, expected) in [("check", 0), ("test", 50)] {
            observe(
                bins.full,
                &control,
                &[verb, "--no-cache"],
                expected,
                "",
                &[],
            )?;
        }
    }
    println!("Decoded all 36 product-let examples and detected an erased hole");
    Ok(())
}
