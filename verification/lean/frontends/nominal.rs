//! Compare bridge selection, inferred witnesses and newtype alias ownership.
use super::*;
use std::collections::BTreeSet;

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let calls = rows::<4>(w, "constructors")?;
    let args = rows::<4>(w, "arguments")?;
    if calls.len() != 28
        || calls.iter().map(|r| &r[..3]).collect::<BTreeSet<_>>().len() != 28
        || calls.iter().filter(|r| r[3] != "reject").count() != 6
    {
        return Err("expected 28 different calls, six accepted".into());
    }
    let options = ["A", "B", ".", "A & B"];
    let mut seen = BTreeSet::new();
    for [route, a, b, _] in &args {
        if !matches!(route.as_str(), "local" | "import" | "rename" | "qualify")
            || !options.contains(&a.as_str())
            || !options.contains(&b.as_str())
            || !seen.insert((route, a, b))
        {
            return Err("unexpected argument forwarding case".into());
        }
    }
    if seen.len() != 64 {
        return Err("expected 64 different forwarding cases".into());
    }
    for (role, bin) in [("full", bins.full), ("prime", bins.prime)] {
        for (index, [decl, payload, supplied, expected]) in calls.iter().enumerate() {
            let source = format!(
                "mod api;
pub type {{ Box[A] <X> <Y>: {decl} {{ pub mk; pub get }} }}
pub fn seal[Tag][First][Second](payload: {payload}) -> Box[Tag] {{
  Box.mk{supplied}(payload)
}}
"
            );
            let case = program(w, &format!("constructor-{index}-{role}"), &source)?;
            if expected == "reject" {
                observe(bin, &case, CHECK, 14, "error[type-error]", &[])?;
                continue;
            }
            observe(bin, &case, BUILD, 0, "", &[])?;
            let emitted = case.join("out/prime");
            observe(bins.prime, &emitted, CHECK, 0, "", &[])?;
            let text = read(emitted.join("src/api.kio"))?
                .split_whitespace()
                .collect::<String>();
            let call = unique(&text, r"Box\.mk((?:\[\w+\])*)\(payload\)")?;
            if &call[1] != expected {
                return Err(format!("constructor {index}: expected {expected} in {text}").into());
            }
        }
        forwarding(&w.build.join(format!("forwarding-{role}")), bin, &args)?;
        aliases(&w.build.join(format!("aliases-{role}")), bin, bins)?;
    }
    Ok(())
}

fn forwarding(case: &Path, bin: &Path, args: &[[String; 4]]) -> Result {
    let decl = "pub type { Box[A][B]: . { pub mk; pub get } }";
    fs::create_dir(case)?;
    fs::create_dir(case.join("src"))?;
    fs::write(
        case.join("src/origin.kio"),
        format!("mod origin;\n{decl}\n"),
    )?;
    fs::write(
        case.join("probe.pkg.kio"),
        PACKAGE.replace("bridge { api }", "bridge { api; origin; }"),
    )?;
    let file = case.join("src/api.kio");
    for [route, a, b, outcome] in args {
        let (imports, head) = match route.as_str() {
            "local" => ("", "Box"),
            "import" => ("import origin { type Box }", "Box"),
            "rename" => ("import origin { type Box as Root }", "Root"),
            "qualify" => ("import origin as source;", "source.Box"),
            _ => unreachable!("validated forwarding route"),
        };
        let (owner, result, prefix, local) = if route == "local" {
            ("local", "Box", "", decl)
        } else {
            ("origin", "direct.Box", " import origin as direct;", "")
        };
        let source = format!(
            "mod api;{prefix}\n{imports}\n{local}\npub type Alias[A][B] = {head}[{a}][{b}];\n"
        );
        fs::write(&file, &source)?;
        observe(bin, case, CHECK, 0, "", &[])?;
        fs::write(
            &file,
            format!("{source}pub fn probe[A][B]() -> {result}[A][B] {{ Alias.mk[A][B](()) }}\n"),
        )?;
        if outcome == "reject" {
            observe(bin, case, CHECK, 14, "", &["Alias.mk"])?;
        } else if outcome == owner {
            observe(bin, case, CHECK, 0, "", &[])?;
        } else {
            return Err(format!("wrong owner {outcome} for {route}").into());
        }
    }
    Ok(())
}

fn aliases(dir: &Path, bin: &Path, bins: &Compilers<'_>) -> Result {
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("src"))?;
    let box_type = "pub type { Box[A][B] <X> <Y>: A & Y & B & X & Y { pub mk; pub get } }";
    let api = "import facade { type Wrap as Alias }
import origin as source;
pub fn seal[A][B][L][R](p: A & R & B & L & R) -> source.Box[A][B] {
  Alias.mk[A][B](p)
}
pub fn open[A][B](box: source.Box[A][B]) -> B {
  Alias.get[A][B](box)[B](.[X][Y](_a: A, _y: Y, b: B, _x: X, _z: Y) { b })
}
";
    let middle = "import origin as selected; pub type Wrap[A][B] = selected.Box[A][B];";
    let facade = "import middle { type Wrap as Root } pub type Wrap[P][Q] = Root[P][Q];";
    let write = |owner: &str, body: &str| {
        fs::write(
            dir.join(format!("src/{owner}.kio")),
            format!("mod {owner};\n{body}\n"),
        )
    };
    for (owner, body) in [
        ("origin", box_type),
        ("other", box_type),
        ("middle", middle),
        ("facade", facade),
        ("api", api),
    ] {
        write(owner, body)?;
    }
    let bridge = |owners: &str| {
        fs::write(
            dir.join("probe.pkg.kio"),
            PACKAGE.replace("bridge { api }", &format!("bridge {{ api; {owners} }}")),
        )
    };
    let accepted = || -> Result {
        observe(bin, dir, BUILD, 0, "", &[])?;
        let out = dir.join("out/prime");
        observe(bins.prime, &out, CHECK, 0, "", &[])?;
        split(
            &read(out.join("src/api.kio"))?
                .split_whitespace()
                .collect::<String>(),
            "Alias.mk[A][B][L][R](p)",
        )?;
        Ok(())
    };
    bridge("origin;")?;
    accepted()?;
    let grown = format!("import other as decoy;\n{api}");
    write("api", &grown)?;
    accepted()?;
    if bin == bins.full {
        let claim="
host type L;
host type R;
host type Result;
equiv open_alias(observe: [U][V] . -> Result, x: L, y: R) {
  source.Box.get[.][.](seal[.][.][L][R](((), y, (), x, y)))[Result](.[X][Y](_a: ., _y: Y, _b: ., _x: X, _z: Y) {
    observe[X][Y](())
  });
  observe[L][R](());
}
";
        write("api", &format!("{grown}{claim}"))?;
        observe(bin, dir, TEST, 0, "pass equiv `open_alias`", &[])?;
        write(
            "api",
            &format!("{grown}{}", once(claim, "observe[L][R]", "observe[R][L]")?),
        )?;
        observe(bin, dir, TEST, 50, "fail equiv `open_alias`", &[])?;
        write("api", &grown)?;
    }
    for (name, body, old, new, status, diag) in [
        ("origin", box_type, "pub mk", "mk", 14, "Alias.mk"),
        ("origin", box_type, "pub get", "get", 14, "Alias.get"),
        ("facade", facade, "pub type", "type", 12, "Wrap"),
        ("middle", middle, "Box[A][B]", "Box[B][A]", 14, "Alias.mk"),
        (
            "middle",
            middle,
            "import origin",
            "import other",
            14,
            "type mismatch",
        ),
    ] {
        write(name, &once(body, old, new)?)?;
        observe(bin, dir, CHECK, status, "", &[diag])?;
        write(name, body)?;
    }
    write("api", &grown.replace("source.Box", "Alias"))?;
    for (names, missing) in [
        ("origin;", "facade.Wrap"),
        ("origin; facade;", "middle.Wrap"),
        ("facade; middle;", "origin.Box"),
    ] {
        bridge(names)?;
        observe(bin, dir, CHECK, 20, "", &["bridge-error", missing])?;
    }
    bridge("origin; middle; facade;")?;
    accepted()
}
