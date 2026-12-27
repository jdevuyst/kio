use super::*;
const MODULE: &str = r#"mod main;
import __comptime__;

pure fn pair_impl(_ct: __Comptime__, _a: __Type__, _b: __Type__, inputs: __Checked_term__)
    -> __Checked_term__ { inputs }
pub macro joined : [A][B] (A & B) -> (A & B) { block product; impl pair_impl }

pure fn keep[A](x: A) -> A { x }
pure fn pair[A](x: A, y: A) -> (A & A) { (x,y) }
pure fn triple[A](x: A, y: A, z: A) -> (A & A & A) { (x,y,z) }
pure fn later[A](x: A) -> A -> A { .(_y: A) -> A { x } }
pure fn family[A](_x: A) -> [B] B -> B { keep }
pure fn before[A](x: A, y: A) -> A -> (A & A & A) { .(z: A) -> A & A & A { (x,y,z) } }
pure fn after[A](x: A) -> (A & A) -> (A & A & A) { .(p: A & A) -> A & A & A { (x,p) } }
"#;
const BLOCKS: &str = r#"pub macro hold : [A][B] (A & (. -> B)) -> (A & (. -> B)) { block thunk; impl pair_impl }
pub macro steps : [S][T] (S & (S -> T)) -> (S & (S -> T)) { block sequence; impl pair_impl }

type { Box[A] : A { mk; get }; }
pure fn bind[A][B](v: Box[A], k: A -> Box[B]) -> Box[B] { k(Box.get(v)) }
pure fn run[S][T](p: S & (S -> T)) -> T { let .(s,f) = p; f(s) }
equiv lazy[A](a:A) { run(().>hold { let b = a; b }); a }
equiv seq[A](a:A,b:A) {
  run(bind.>steps { let x <- Box.mk(a); let z = b; let .(y: A) <- Box.mk(z); Box.mk((x,y)) });
  Box.mk((a,b))
}
type { Twin[A] : A & A { mk; get }; }
pure fn twice[A][B](v: Twin[A], k: A -> Twin[B]) -> Twin[B] {
  let .(x,y) = Twin.get(v);
  let .(l,_u) = Twin.get(k(x));
  let .(_v,r) = Twin.get(k(y));
  Twin.mk(l,r)
}
equiv many[A](a:A,b:A) {
  run(steps { Twin.mk((),()); let x <- Twin.mk(a,b); Twin.mk(x,x) }.<twice);
  Twin.mk(a,b)
}
equiv omitted() { run(().>hold {}); () }
equiv product[A](a:A,b:A) { ().>joined { a; b }; ((),(a,b)) }
host type Ticket;
type { Stop[A] : Ticket { mk; get }; }
pure fn skip[A][B](v: Stop[A], _k: A -> Stop[B]) -> Stop[B] { Stop.mk[B](Stop.get(v)) }
equiv never(a: Ticket, b: Ticket) {
  run(skip.>steps { let _x <- Stop.mk[.](a); Stop.mk[.](b) });
  Stop.mk[.](a)
}
"#;

fn claim(name: &str, call: &str, expected: &str) -> Result<String> {
    let text = format!("{call} {expected}");
    let mut args = Vec::new();
    for p in ["a", "b", "r"] {
        if fancy_regex::Regex::new(&format!(r"\b{p}\b"))?.is_match(&text)? {
            args.push(format!("{p}: A"));
        }
    }
    Ok(format!(
        "equiv {name}[A]({}) {{ {call}; {expected} }}\n",
        args.join(", ")
    ))
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let case = w.build.join("splice");
    fs::create_dir(case.join("src"))?;
    fs::write(
        case.join("probe.pkg.kio"),
        "pkg probe; build { cache (); } bridge { main; }\n",
    )?;
    let run = |claims: &str, status, msg: &str| -> Result<String> {
        fs::write(case.join("src/main.kio"), MODULE.to_owned() + claims)?;
        observe(bins.full, &case, TEST, status, msg, &[])
    };
    let mut text = String::new();
    let mut names = Vec::new();
    let arms = read(case.join("arms"))?;
    let rejected = read(case.join("reject"))?;
    for row in arms.lines() {
        let [name, call, expected]: [&str; 3] = row
            .split('|')
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "bad arm")?;
        names.push(name);
        text += &claim(name, call, expected)?;
    }
    if names.len() != 28 || rejected.lines().count() != 8 {
        return Err("unexpected splice case count".into());
    }
    let matches = |claims: &str, names: &[&str]| -> Result {
        let log = run(claims, 0, "pass equiv")?;
        for name in names {
            if !log.contains(&format!("pass equiv `{name}`")) {
                return Err(format!("missing {name}\n{log}").into());
            }
        }
        Ok(())
    };
    matches(&text, &names)?;
    run(
        &claim("wrong", "r.>>pair(a)", "(r,a)")?,
        50,
        "fail equiv `wrong`",
    )?;
    for call in rejected.lines() {
        run(
            &claim("bad", call, "r")?,
            11,
            "an explicitly empty UFCS argument list",
        )?;
    }
    matches(
        BLOCKS,
        &["lazy", "seq", "many", "omitted", "product", "never"],
    )?;
    for (bad, error) in [
        ("().>hold { let x <- (); x }", "only in a sequence block"),
        ("().>joined { let x = (); x }", "independent expressions"),
        (
            "bind.>steps {}",
            "sequence block requires a final expression",
        ),
        (
            "().>hold { let x = (); }",
            "thunk block requires a final expression",
        ),
    ] {
        run(&format!("{BLOCKS}equiv bad() {{ {bad}; () }}\n"), 14, error)?;
    }
    Ok(())
}
