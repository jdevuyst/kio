use super::*;
use std::collections::BTreeSet;
const HEADER: &str = r#"mod main;
import __comptime__;
import __intrinsics__;

"#;
const LOCAL: &str = r#"type Twice[*F][A] = F[F[A]];
host type Pair[A][B];
type Wrap[T] = Pair[T];
type Dup[A] = Pair[A][A];
type Forget[_A] = .;
type Layer[X] = Twice[Wrap[.]][X];
"#;
const PROBE: &str = r#"type State = . | .;

pure fn probe_impl(ct: __Comptime__, _source: __Type__, _value: __Checked_term__) -> __Checked_term__ {
  __structural_recur__(ct)[__Type__][State][__Checked_term__](
    __reflect_type__(ct)[ROOT],
    __left__[.][.](()),
    .(recur: (__Type__ & State) -> __Checked_term__, _fuel: __Type__, input: State) -> __Checked_term__ {
      __either__[.][.][__Checked_term__](
        input,
        .(_first: .) -> __Checked_term__ {
          recur(__reflect_type__(ct)[NEXT], __right__[.][.](()))
        },
        .(_last: .) -> __Checked_term__ { __term_unit__(ct) }
      )
    }
  )
}

macro probe : [Source] Source -> . { impl probe_impl }
pub fn run() { probe(()) }
"#;
const ORIGIN: &str = r#"mod origin;
pub host type Outer[A][B];
"#;
const OPERATIONS: &str = r#"pub type Forward[A] = [T] A -> T;
pub type Twice[*F][X] = F[F[X]];
pub type Wrap[T] = Outer[T];
"#;
const PROVIDER: &str = r#"pub type T = . & .;
"#;
const OWN: &str = r#"pub type Own = T & T;
"#;
const MIDDLE: &str = r#"mod middle;
import origin { type Forward as Wrap }
import origin as src;
pub type Cross[T] = src.Twice[src.Wrap[T]][Wrap[T]];
"#;
const IMPORTS: &str = r#"import origin as ext;
import middle { type Cross as Derived }
import origin { type Forward as Forwarding }"#;
const CALLER: &str = r#"type T = . | (. & .);
type Local[T] = Forwarding[T];
"#;

fn matches(log: &str, root: usize, child: usize) -> bool {
    let measure = format!("(root={root}, current={root}, next={child})");
    log.lines()
        .any(|l| l.contains("error[totality-error]") && l.contains(&measure))
}
fn compare(dir: &Path, kio: &Path, template: &str, rows: &[(String, usize)]) -> Result {
    for (a, root) in rows {
        for (b, child) in rows {
            let source = once(&once(template, "ROOT", a)?, "NEXT", b)?;
            fs::write(dir.join("src/main.kio"), source)?;
            let out = Command::new(kio).args(CHECK).current_dir(dir).output()?;
            let status = if child < root { 0 } else { 16 };
            let log = String::from_utf8(out.stderr)?;
            if out.status.code() != Some(status) || (status == 16 && !matches(&log, *root, *child))
            {
                return Err(format!(
                    "alias {a} then {b}: expected {status} ({root}, {child}), got {}\n{log}",
                    out.status
                )
                .into());
            }
        }
    }
    Ok(())
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    if matches(
        "error[totality-error]: no descent (root=1, current=1, next=10)",
        1,
        1,
    ) {
        return Err("measure matched by prefix".into());
    }
    let dir = w.build.join("alias-measures");
    fs::create_dir(&dir)?;
    fs::create_dir(dir.join("src"))?;
    fs::write(
        dir.join("probe.pkg.kio"),
        "pkg probe;\nbuild { cache (); }\n",
    )?;
    let load = |name: &str, count, sep| -> Result<Vec<(String, usize)>> {
        let mut rows = Vec::new();
        let mut seen = BTreeSet::new();
        for line in read(w.table(name))?.lines() {
            let (key, n) = line.rsplit_once(sep).ok_or("bad alias row")?;
            rows.push((key.to_owned(), n.parse()?));
            if !seen.insert(key.to_owned()) {
                return Err(format!("duplicate alias {key}").into());
            }
        }
        if rows.len() != count {
            return Err(format!("incomplete {name} table").into());
        }
        Ok(rows)
    };
    compare(
        &dir,
        bins.full,
        &format!("{HEADER}{LOCAL}{PROBE}"),
        &load("aliases", 8, ' ')?,
    )?;
    let rows = load("imported-aliases", 12, '\t')?;
    fs::write(dir.join("src/middle.kio"), MIDDLE)?;
    for grown in [false, true] {
        let (provider, extra) = if grown {
            fs::write(dir.join("src/other.kio"), "mod other; pub type T = .;\n")?;
            (
                format!("{ORIGIN}{PROVIDER}{OPERATIONS}{OWN}pub type Extra = .;\n"),
                "import other as spare;\n",
            )
        } else {
            (format!("{ORIGIN}{OPERATIONS}{PROVIDER}{OWN}"), "")
        };
        fs::write(dir.join("src/origin.kio"), provider)?;
        compare(
            &dir,
            bins.full,
            &format!("{HEADER}{extra}{IMPORTS}\n{CALLER}{PROBE}"),
            &rows,
        )?;
    }
    println!("64 local and 144 imported descent pairs matched, including after growth");
    Ok(())
}
