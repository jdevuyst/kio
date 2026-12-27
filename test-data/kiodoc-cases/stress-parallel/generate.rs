//! Generate a documentation package in a new directory for manual timings.
use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

const MANIFEST: &str = r#"pkg pkg;

build {
  cache ();

  docs {
    md_src "input";
  };
}
"#;

const HEADER: &str = r#"# Stress fixture

Synthetic corpus of trivially-valid kiodoc snippets used to compare wall-clock time across `RAYON_NUM_THREADS` settings. Not a byte-comparison golden — see this directory's README.

```kio {harness=h placeholder="__INSERT_CODE_HERE__"}
bridge {
  kiodoc;
}

mod kiodoc;

host type S role(str);
host type N role(i32);
host type B role(bool);
host fn id_s(value: S) -> S;
host fn id_n(value: N) -> N;
host fn id_b(value: B) -> B;

__INSERT_CODE_HERE__
```

"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (dir, n) = match args.as_slice() {
        [dir] => (dir, 200),
        [dir, n] => (
            dir,
            n.to_str()
                .ok_or("invalid snippet count")?
                .parse::<usize>()?,
        ),
        _ => return Err("usage: generate DIRECTORY [COUNT]".into()),
    };
    let dir = Path::new(dir);
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("input"))?;
    fs::write(dir.join("pkg.pkg.kio"), MANIFEST)?;
    let output = dir.join("input/all.md");
    let mut file = BufWriter::new(File::create_new(&output)?);
    file.write_all(HEADER.as_bytes())?;
    for i in 0..n {
        writeln!(file, "### Snippet {i}\n\n```kio {{@h}}")?;
        writeln!(
            file,
            "pub fn item{i}(s: S, n: N, b: B) -> S & N & B {{ (id_s(s), id_n(n), id_b(b)) }}"
        )?;
        writeln!(file, "```\n")?;
    }
    file.flush()?;
    println!("wrote {} with {n} snippets", output.display());
    Ok(())
}
