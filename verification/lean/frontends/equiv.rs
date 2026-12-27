//! Pair the symbolic laws with controls that typecheck but compute a different value.
use super::*;
use std::{collections::BTreeSet, fmt::Write};

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let kio = bins.full;
    product_probes(w, kio)?;
    faults(&w.build.join("equiv-faults"), kio, &w.table("faults"))?;
    opening(&w.build.join("equiv-opening"), kio)?;
    replay(&w.build.join("equiv-replay"), kio)?;
    let root = w.build.join("residual-claims");
    fs::create_dir(&root)?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("law.pkg.kio"), "pkg law;\nbuild { cache (); }\n")?;
    fs::write(
        root.join("src/law.kio"),
        r#"mod law;
import __intrinsics__;
host type Bool role(bool);
equiv select[A](l: . -> A, r: . -> A) {
  __if_then_else__[Bool][A](.t[Bool], l, r);
  __if_then_else__[Bool][A](.f[Bool], r, l);
  l(())
}
equiv opposite[A](l: . -> A, r: . -> A) {
  __if_then_else__[Bool][A](.t[Bool], l, r);
  r(())
}
equiv invoke(r: . -> Bool) {
  __and__[Bool](.t[Bool], r);
  __or__[Bool](.f[Bool], r);
  r(())
}
equiv bypass(r: . -> Bool) {
  (__and__[Bool](.f[Bool], r), __or__[Bool](.t[Bool], r));
  (.f[Bool], .t[Bool])
}
equiv wrong(r: . -> Bool) {
  __and__[Bool](.f[Bool], r);
  r(())
}
fn swap[A](s: A | A) -> A | A {
  __either__[A][A][A | A](s, .(l) { __right__[A][A](l) }, .(r) { __left__[A][A](r) })
}
equiv twice[A](s: A | A) { swap[A](swap[A](s)); s }
equiv once[A](s: A | A) { swap[A](s); s }
equiv restore[A](p: A & A) {
  __pair__[A][A](__fst__[A][A](p), __snd__[A][A](p)); p
}
equiv different[A](p: A & A, q: A & A) {
  __pair__[A][A](__fst__[A][A](p), __snd__[A][A](q)); p
}
equiv closure[A](f: (A -> A) -> (A & A)) {
  .(x: A) { (__fst__(f(.(_z: A) { x })), __snd__(f(.(y: A) { y }))) };
  .(x: A) { f(.(_z: A) { x }) }
}
equiv weakened[A](f: (A -> A) -> (A & A)) {
  .(_u: A)(x: A) { (__fst__(f(.(_z: A) { x })), __snd__(f(.(y: A) { y }))) };
  .(_u: A)(x: A) { f(.(_z: A) { x }) }
}
equiv shared[A](f: (A -> A) -> (A & A)) {
  .(x: A) { (__fst__(f(.(_z: A) { x })), __snd__(f(.(_y: A) { x }))) };
  .(x: A) { f(.(_z: A) { x }) }
}
equiv triple[A](p: A & A & A) {
  (__fst__(p), __fst__(__snd__(p)), __snd__(__snd__(p))); p
}
equiv functions[A](p: (A -> A) & (A -> A)) {
  p; (.(x: A) { __fst__(p)(x) }, .(y: A) { __snd__(p)(y) })
}
equiv reassemble[A](s: (A & A) | A) {
  __either__[A & A][A][(A & A) | A](s,
    .(p) { __left__[A & A][A]((__fst__(p), __snd__(p))) },
    .(y) { __right__[A & A][A](y) }); s
}
equiv exchange[A](s: (A & A) | A) {
  __either__[A & A][A][(A & A) | A](s,
    .(p) { __left__[A & A][A]((__snd__(p), __fst__(p))) },
    .(y) { __right__[A & A][A](y) }); s
}
equiv delayed[A](s: (A -> A) | A) {
  __either__[A -> A][A][(A -> A) | A](s,
    .(f) { __left__[A -> A][A](.(x: A) { f(x) }) },
    .(y) { __right__[A -> A][A](y) }); s
}
host fn action();
fn step[A](s: A | A) -> A | A { action(); s }
equiv sequenced[A](s: A | A) {
  __either__(step[A](s), .(x) { __left__[A][A](x) }, .(y) { __right__[A][A](y) });
  step[A](s)
}
equiv discard[A](s: A | A) {
  __either__(step[A](s), .(x) { __left__[A][A](x) }, .(y) { __right__[A][A](y) });
  s
}
equiv opaque[A](p: A & A, f: (A & A) -> A) {
  f(p); f(__fst__(p), __snd__(p))
}
equiv nested[A](s: A | A, t: A | A) {
  __either__(s, .(x) { __either__(t, .(_a) { x }, .(b) { b }) }, .(y) { y });
  __either__(s, .(u) { __either__(t, .(_b) { u }, .(a) { a }) }, .(v) { v })
}
equiv capture[A](s: A | A, t: A | A) {
  __either__(s, .(x) { __either__(t, .(_a) { x }, .(b) { b }) }, .(y) { y });
  __either__(s, .(_u) { __either__(t, .(b) { b }, .(a) { a }) }, .(v) { v })
}
"#,
    )?;
    let result = observe(kio, &root, &["test"], 50, "", &[])?;
    let re = fancy_regex::Regex::new(r"(?m)^  (pass|fail) equiv `([a-z]+)` in law")?;
    let mut observed = Vec::new();
    for row in re.captures_iter(result.as_str()) {
        let row = row?;
        observed.push((row[1].to_string(), row[2].to_string()));
    }
    observed.sort();
    if observed
        != [
            ("fail", "capture"),
            ("fail", "closure"),
            ("fail", "different"),
            ("fail", "discard"),
            ("fail", "exchange"),
            ("fail", "once"),
            ("fail", "opaque"),
            ("fail", "opposite"),
            ("fail", "weakened"),
            ("fail", "wrong"),
            ("pass", "bypass"),
            ("pass", "delayed"),
            ("pass", "functions"),
            ("pass", "invoke"),
            ("pass", "nested"),
            ("pass", "reassemble"),
            ("pass", "restore"),
            ("pass", "select"),
            ("pass", "sequenced"),
            ("pass", "shared"),
            ("pass", "triple"),
            ("pass", "twice"),
        ]
        .map(|(a, b)| (a.into(), b.into()))
    {
        return Err(format!("incorrect residual verdicts\n{result}").into());
    }
    Ok(())
}

fn product_probes(w: &Workspace<'_>, kio: &Path) -> Result {
    let grouped = ".(x: A, y: A) { f(x, y) }";
    let unary = ".(p: A & A) { f(p) }";
    let rebuilt = ".(p: A & A) { f(__fst__(p), __snd__(p)) }";
    let reversed = ".(p: A & A) { f(__snd__(p), __fst__(p)) }";
    let head = "f: (A & A) -> A";
    let opaque = "f: (A & A) -> A, p: A & A";
    let mut source = String::from("mod api;\nimport __intrinsics__;\n");
    let mut expected = BTreeSet::new();
    for (label, params, arms, verdict) in [
        ("shape", head, [grouped, unary, rebuilt], "pass"),
        (
            "identity",
            "",
            [
                ".(p: A & A) { p }",
                ".(x: A, y: A) { (x,y) }",
                "__pair__[A][A]",
            ],
            "pass",
        ),
        (
            "result",
            "f: (A & A) -> (A & A)",
            [
                grouped,
                "f",
                ".(p: A & A) { (__fst__(f(__fst__(p),__snd__(p))), __snd__(f(p))) }",
            ],
            "pass",
        ),
        (
            "higher",
            "f: (A & A) -> A, k: ((A & A) -> A) -> A",
            [
                "k(f)",
                "k(.(x: A, y: A) { f(x,y) })",
                "k(.(p: A & A) { f(__fst__(p),__snd__(p)) })",
            ],
            "pass",
        ),
        (
            "nested",
            head,
            [
                ".(p: A & A & A) { f(__snd__(p)) }",
                ".(x: A, y: A, z: A) { f(y,z) }",
                ".(p: A & A & A) { f(__fst__(__snd__(p)), __snd__(__snd__(p))) }",
            ],
            "pass",
        ),
        (
            "tuple",
            head,
            [
                "(f,())",
                "(.(x: A, y: A) { f(x,y) },())",
                "(.(p: A & A) { f(__fst__(p),__snd__(p)) },())",
            ],
            "pass",
        ),
        ("eta", head, [grouped, "f", rebuilt], "pass"),
        ("swapped", head, [grouped, unary, reversed], "fail"),
        (
            "opaque",
            opaque,
            ["f(p)", "f(__fst__(p), __snd__(p))", "f(p)"],
            "fail",
        ),
    ] {
        for [i, j, k] in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let name = format!("{label}{i}{j}{k}");
            writeln!(
                source,
                "equiv {name}[A]({params}) {{ {}; {}; {} }}",
                arms[i], arms[j], arms[k],
            )?;
            expected.insert(format!("  {verdict} equiv `{name}` in api"));
        }
    }
    let case = program(w, "equiv-product-probes", &source)?;
    let result = observe(kio, &case, TEST, 50, "", &[])?;
    let observed = result
        .lines()
        .filter(|line| line.starts_with("  pass equiv ") || line.starts_with("  fail equiv "))
        .map(|line| line.split(':').next().unwrap().to_owned())
        .collect::<BTreeSet<_>>();
    if observed != expected {
        return Err(format!("product probe disagreement\n{result}").into());
    }
    Ok(())
}

fn faults(dir: &Path, kio: &Path, table: &Path) -> Result {
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("src"))?;
    fs::write(dir.join("app.pkg.kio"), "pkg app;\n")?;
    let header = r#"mod main;
import __comptime__;
pure fn narrow(ct: __Comptime__) {
  __structural_recur__(ct)[.][.][.](
    (), (), .(again: ((.) & .) -> ., _fuel: ., _state: .) -> . { again((), ()) }
  )
}
pure fn broad(ct: __Comptime__) {
  __structural_recur__(ct)[. & .][.][.](
    ((), ()), (), .(again: ((. & .) & .) -> ., _fuel: . & ., _state: .) -> . { again(((), ()), ()) }
  )
}
equiv timing(ct: __Comptime__) {
"#;
    let claim = header.lines().count();
    let mut seen = BTreeSet::new();
    for row in read(table)?.lines() {
        let (case, expected) = row.split_once(':').ok_or("bad fault row")?;
        if !(2..=3).contains(&case.len()) || !seen.insert(case.to_owned()) {
            return Err(format!("unexpected fault case {case}").into());
        }
        let mut source = header.to_owned();
        for c in case.chars() {
            let arm = match c {
                'a' => ".(_unit: .) { () }",
                'n' => ".(_unit: .) { narrow(ct) }",
                'b' => ".(_unit: .) { broad(ct) }",
                'N' => ".{ let _ignored = narrow(ct); .(_unit: .) { () } }()",
                'B' => ".{ let _ignored = broad(ct); .(_unit: .) { () } }()",
                _ => return Err(format!("unknown arm {c}").into()),
            };
            writeln!(source, "  {arm};")?;
        }
        fs::write(dir.join("src/main.kio"), source + "}\n")?;
        let out = Command::new(kio)
            .args(TEST)
            .current_dir(dir)
            .env("NO_COLOR", "1")
            .output()?;
        let log = String::from_utf8(out.stderr)?;
        let errors = log
            .lines()
            .filter(|l| l.contains("error["))
            .collect::<Vec<_>>();
        let ok = if expected == "pass" {
            out.status.success()
                && errors.is_empty()
                && String::from_utf8_lossy(&out.stdout).contains("pass equiv `timing`")
        } else {
            let (site, size) = split(expected, ":")?;
            let (line, col) = if site == "claim" {
                (claim, 1)
            } else {
                (claim + 1 + site.parse::<usize>()?, 3)
            };
            out.status.code() == Some(16)
                && errors.len() == 1
                && errors[0].starts_with(&format!(
                    "src/main.kio:{line}:{col}: error[totality-error]: "
                ))
                && errors[0].ends_with(&format!("(root={size}, current={size}, next={size})"))
        };
        if !ok {
            return Err(format!("fault trace {row}: {}\n{log}", out.status).into());
        }
    }
    if seen.len() != 5 * 5 + 5 * 5 * 5 {
        return Err("incomplete fault trials".into());
    }
    println!(
        "{} fault traces matched precedence, measure and source location",
        seen.len()
    );
    Ok(())
}

fn replay(dir: &Path, kio: &Path) -> Result {
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("src"))?;
    fs::write(
        dir.join("probe.pkg.kio"),
        "pkg probe;\nbuild { cache \"out/cache/\"; }\nbridge { client; provider; }\n",
    )?;
    fs::write(
        dir.join("src/client.kio"),
        r#"mod client;
import provider as q;
import provider { fn answer as renamed; fn delayed as callback }

equiv immediate() { renamed(); .t[q.Bool]; }
equiv qualified(q: .) { (q, q.answer()); (q, .t[q.Bool]); }
equiv invoke() { callback()(()); .t[q.Bool]; }
equiv delayed() { callback(); .(_x: .) -> q.Bool { .t[q.Bool] }; }
equiv shadow(renamed: .) { renamed; renamed; }
"#,
    )?;
    let event =
        fancy_regex::Regex::new(r"(?m)^equiv-cache: (hit|miss) [a-f0-9]{64} client\.(\w+)")?;
    for (flag, status) in [("t", 0), ("f", 50)] {
        fs::write(
            dir.join("src/provider.kio"),
            r#"mod provider;
host type Bool role(bool);
fn hidden() -> Bool { .%s[Bool] }
pub fn answer() -> Bool { hidden() }
pub fn delayed() -> . -> Bool { .(_x: .) -> Bool { hidden() } }
"#
            .replace("%s", flag),
        )?;
        for warm in [false, true] {
            let cached = Command::new(kio)
                .arg("test")
                .current_dir(dir)
                .env("KIO_DEBUG_EQUIV_CACHE", "1")
                .output()?;
            let fresh = Command::new(kio).args(TEST).current_dir(dir).output()?;
            if cached.status.code() != Some(status)
                || cached.status != fresh.status
                || cached.stdout != fresh.stdout
            {
                return Err(format!(
                    "replayed and fresh observations differ: {cached:?} {fresh:?}"
                )
                .into());
            }
            let log = String::from_utf8(cached.stderr)?;
            let mut events = Vec::new();
            for caps in event.captures_iter(log.as_str()) {
                let caps = caps?;
                events.push((caps[2].to_string(), caps[1].to_string()));
            }
            events.sort();
            let expected = ["delayed", "immediate", "invoke", "qualified", "shadow"].map(|name| {
                let hit = warm || (flag == "f" && name == "shadow");
                (name.to_owned(), if hit { "hit" } else { "miss" }.to_owned())
            });
            if events != expected {
                return Err(format!(
                    "unexpected replay events {events:?}, expected {expected:?}\n{log}"
                )
                .into());
            }
        }
    }
    Ok(())
}

fn opening(dir: &Path, kio: &Path) -> Result {
    fs::create_dir(dir)?;
    for change in ["none", "values", "witnesses", "unit", "unit-reversed"] {
        let unit = change.starts_with("unit");
        let mut code = "mod main;\nhost type Text role(str);\n".to_string();
        for i in 0..4 {
            writeln!(code, "host type H{i};")?;
        }
        let mut names = Vec::new();
        for width in 2..=4 {
            let types = &["A", "B", "C", "D"][..width];
            let binders = types.iter().map(|t| format!("[{t}]")).collect::<String>();
            let hidden = types
                .iter()
                .map(|t| format!("<{t}>"))
                .collect::<Vec<_>>()
                .join(" ");
            let local = if unit { "_v" } else { "v" };
            let args = types
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{local}{i}: {t}"))
                .collect::<Vec<_>>()
                .join(", ");
            let fields = types.join(" & ");
            let domain = if unit {
                ".".to_owned()
            } else {
                format!("({fields})")
            };
            let values = if unit {
                "()".to_owned()
            } else {
                (0..width)
                    .map(|i| format!("v{i}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let observer = format!("{binders} {domain} -> Text");
            for public in 0..3 {
                let name = format!("open{width}{public}");
                let owner = format!("Box{width}{public}");
                let prefix = &["", "[X]", "[X][Y]"][public];
                let layout = &["", "X & ", "X & Y & "][public];
                let fixed = "[.]".repeat(public);
                let skipped = (0..public)
                    .map(|i| format!("_tag{i}: ., "))
                    .collect::<String>();
                let mut slots = (0..width).map(|i| format!("H{i}")).collect::<Vec<_>>();
                let mut terms = (0..width).map(|i| format!("x{i}")).collect::<Vec<_>>();
                let params = terms
                    .iter()
                    .zip(&slots)
                    .map(|(x, t)| format!("{x}: {t}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let inputs = terms.join(", ");
                let partial = slots[..width - 1]
                    .iter()
                    .map(|t| format!("[{t}]"))
                    .collect::<String>();
                let packed = "(), ".repeat(public) + &inputs;
                if unit {
                    terms = vec!["()".into()];
                }
                if change == "values" {
                    terms[0] = "_second".into();
                }
                if matches!(change, "witnesses" | "unit-reversed") {
                    slots.reverse();
                }
                if change == "witnesses" {
                    terms.reverse();
                }
                let expected = slots.iter().map(|t| format!("[{t}]")).collect::<String>();
                writeln!(
                    code,
                    "type {{ {owner}{prefix} {hidden}: {layout}{fields} }}
fn reveal{width}{public}(observe: {observer}, {params}) -> Text {{
  let make = {owner}.mk{fixed}{partial};
  let pack = make[H{}](({packed}));
  {owner}.get{fixed}(pack)[Text](.{binders}({skipped}{args}) {{ observe{binders}({values}) }});
}}
equiv {name}(observe: {observer}, {params}, _second: H0) {{
  reveal{width}{public}(observe, {inputs});
  observe{expected}({});
}}",
                    width - 1,
                    terms.join(", ")
                )?;
                names.push(name);
            }
        }
        fs::write(dir.join("main.kio"), code)?;
        let (status, word) = if matches!(change, "none" | "unit") {
            (0, "pass")
        } else {
            (50, "fail")
        };
        let output = observe(
            kio,
            dir,
            &["test", "--no-cache", "main.kio"],
            status,
            "",
            &[],
        )?;
        for name in names {
            if !output.contains(&format!("{word} equiv `{name}` in main")) {
                return Err(format!("opening {change}: {name}\n{output}").into());
            }
        }
    }
    println!("Verified 18 openings and rejected 27 changes to witnesses or payloads");
    Ok(())
}
