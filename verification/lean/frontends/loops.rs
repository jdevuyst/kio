use super::*;
use std::{collections::BTreeMap, fmt::Write};

fn source(mask: usize, table: &BTreeMap<(usize, usize), String>) -> Result<(String, String)> {
    let mut code="mod api;\nimport __intrinsics__;\nhost type Token;\nhost fn expired[R]() -> R;\nfn drive0[S][R](_step: S -> (S | R), _s: S) -> R { expired[R]() }\n".to_owned();
    for i in 0..7 {
        writeln!(code, "host fn event{i}(v: Token) -> Token;")?;
        writeln!(
            code,
            "fn drive{}[S][R](step: S -> (S | R), s: S) -> R {{ __either__(step(s), .(u: S) {{ drive{i}[S][R](step,u) }}, .(r: R) {{ r }}) }}",
            i + 1
        )?;
    }
    let mut claims = String::new();
    for n in 0..8 {
        writeln!(code, "rec(drive{n}) {{")?;
        for i in 0..4 {
            let mut body = format!("event{i}(v)");
            if i < 3 {
                let save = (mask >> i) & 1 == 1;
                let call = if save { "recur(cont)" } else { "recur" };
                body = format!("{call} part{n}_at{}({body})", i + 1);
                if save {
                    body = format!("event{}({body})", i + 4);
                }
            }
            let public = if i == 0 { "pub " } else { "" };
            writeln!(
                code,
                "  {public}fn part{n}_at{i}(v: Token) -> Token {{ {body} }};"
            )?;
        }
        code += "}\n";
        let trace = table.get(&(mask, n)).ok_or("missing loop witness")?;
        let mut term = "expired[Token]()".to_owned();
        if trace != "expired" {
            term = "seed".into();
            for e in trace.split(',') {
                term = format!("event{}({term})", e.parse::<usize>()?);
            }
        }
        writeln!(
            claims,
            "equiv agrees{n}(seed: Token) {{ part{n}_at0(seed); {term} }}"
        )?;
    }
    claims += "equiv wrong(seed: Token) { part7_at0(seed); seed }\n";
    Ok((code, claims))
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let mut table = BTreeMap::new();
    for row in read(w.table("loop"))?.lines() {
        let fields = row.split_whitespace().collect::<Vec<_>>();
        let [m, n, events] = fields.as_slice() else {
            return Err(format!("bad loop row {row}").into());
        };
        let key = (m.parse()?, n.parse()?);
        if key.0 >= 8 || key.1 >= 8 || table.insert(key, events.to_string()).is_some() {
            return Err(format!("bad loop key {key:?}").into());
        }
    }
    let compare = |case: &Path| -> Result {
        let log = observe(bins.full, case, TEST, 50, "fail equiv `wrong`", &[])?;
        for limit in 0..8 {
            if !log.contains(&format!("pass equiv `agrees{limit}`")) {
                return Err(format!("expected loop {limit} to agree\n{log}").into());
            }
        }
        Ok(())
    };
    for mask in 0..8 {
        let (code, claims) = source(mask, &table)?;
        let case = program(w, &format!("loop-{mask}"), &(code + &claims))?;
        compare(&case)?;
        observe(bins.full, &case, BUILD, 0, "", &[])?;
        let emitted = case.join("out/prime");
        observe(bins.prime, &emitted, CHECK, 0, "", &[])?;
        let module = emitted.join("src/api.kio");
        fs::write(&module, read(&module)? + "\n" + &claims)?;
        compare(&emitted)?;
    }
    println!("64 recursive calls and resumptions matched on source and emitted Kio′");
    Ok(())
}
