//! The JS, TypeScript and Python examples use the facade just emitted into
//! their own package. Keep type checking independent of execution.
use super::{Client, Output, Page, Path, Result, expect, write};
use crate::checks::artifact::python_checker;

const GREETING: &str = "hello from kio\n";

impl Client<'_> {
    pub(super) fn javascript(&self, page: &Page, dir: &Path) -> Result<()> {
        let mut runs = 0;
        for example in &page.examples {
            let code = &example.text;
            write(dir, "example.mjs", code)?;
            self.compile(dir, &["--check", "example.mjs"])
                .map_err(|e| format!("line {}: {e}", example.line))?;
            if code
                .lines()
                .any(|l| l.starts_with("import ") && l.contains("create"))
                && code
                    .lines()
                    .any(|l| l.starts_with("pkg.greeter.main.main();"))
            {
                let worked = format!(
                    "{code}\nif (pkg.greeter.main.main() !== null) throw new Error('expected Unit');\n"
                );
                write(dir, "example.mjs", &worked)?;
                let out = self.run(dir, self.env.command(), &["example.mjs"])?;
                expect(&out, &GREETING.repeat(2))?;
                runs += 1;
            }
        }
        if runs != 1 {
            return Err(format!(
                "expected one executable JavaScript greeting, found {runs}"
            ));
        }
        Ok(())
    }

    pub(super) fn typescript(&self, page: &Page, dir: &Path) -> Result<()> {
        write(
            dir,
            "host.d.ts",
            "declare const process: { stdout: { write(s: string): unknown } };\n",
        )?;
        let test = |code: &str| {
            write(dir, "example.ts", code)?;
            self.compile(dir, &["--strict", "--noEmit", "host.d.ts", "example.ts"])
        };
        let mut fragments = String::new();
        for example in &page.examples {
            let code = &example.text;
            if code.contains("export interface") && code.contains("export function create") {
                write(dir, "skin.d.ts", code)?;
                self.compile(dir, &["--strict", "--noEmit", "skin.d.ts"])?;
            } else if code.contains("create(host)") && code.contains("import ") {
                test(code)?;
            } else {
                fragments.push_str(code);
                fragments.push('\n');
            }
        }
        if !fragments.is_empty() {
            if !fragments
                .lines()
                .any(|line| line.starts_with("import ") && line.contains("greeter.js"))
            {
                fragments.insert_str(
                    0,
                    "import { create, Greeter, GreeterHost } from './out/ts/greeter.js';\n",
                );
            }
            test(&fragments)?;
        }
        Ok(())
    }

    fn strict_python(&self, dir: &Path, code: &str) -> Result<()> {
        write(
            dir,
            "pyrightconfig.json",
            r#"{ "typeCheckingMode": "strict", "pythonVersion": "3.10", "extraPaths": ["out/python/src"] }"#,
        )?;
        write(dir, "example.py", code)?;
        self.run(
            dir,
            python_checker(self.env)?,
            &["--project", "pyrightconfig.json", "example.py"],
        )?;
        Ok(())
    }

    fn run_python(&self, dir: &Path) -> Result<Output> {
        let mut python = self.env.command();
        python.env("PYTHONPATH", dir.join("out/python/src"));
        self.run(dir, python, &["-B", "example.py"])
    }

    pub(super) fn typed_python(&self, dir: &Path, code: &str) -> Result<Output> {
        self.strict_python(dir, code)?;
        self.run_python(dir)
    }

    pub(super) fn python(&self, page: &Page, dir: &Path) -> Result<()> {
        let (mut typed, mut dynamic, mut callbacks) = (0, 0, 0);
        for example in &page.examples {
            let code = &example.text;
            write(dir, "example.py", code)?;
            self.compile(dir, &["-m", "py_compile", "example.py"])
                .map_err(|e| format!("line {}: {e}", example.line))?;
            if code
                .lines()
                .any(|l| l.starts_with("from callback_probe import "))
            {
                let callback = dir.join("callback");
                self.build(
                    &callback,
                    "callback_probe",
                    "api",
                    page.callback.as_deref().ok_or("missing callback source")?,
                )?;
                self.typed_python(&callback, code)?;
                callbacks += 1;
            }
            let has = |text: &str| code.lines().any(|l| l == text);
            if has("host = types.SimpleNamespace(") && has("pkg = mod.create(host)") {
                expect(&self.run_python(dir)?, GREETING)?;
                dynamic += 1;
            } else if code.lines().any(|line| {
                let mut words = line.split_whitespace();
                matches!(words.next(), Some("import" | "from"))
                    && words
                        .next()
                        .is_some_and(|w| w == "greeter" || w.starts_with("greeter."))
            }) {
                // The standalone import illustrates the name without a use.
                let code = if code.trim() == "import greeter as mod" {
                    "import greeter as mod\n_ = mod\n"
                } else {
                    code
                };
                self.strict_python(dir, code)?;
                if code.lines().any(|line| line.starts_with("def run(host:")) && has("run(Host())")
                {
                    expect(&self.run_python(dir)?, GREETING)?;
                    typed += 1;
                }
            }
        }
        check_counts(typed, dynamic, callbacks)
    }
}

fn check_counts(typed: usize, dynamic: usize, callbacks: usize) -> Result<()> {
    if (typed, dynamic, callbacks) != (1, 1, 1) {
        return Err(format!(
            "expected one typed, one dynamic and one callback example, found {typed}, {dynamic}, {callbacks}"
        ));
    }
    Ok(())
}

#[test]
fn python_examples_cannot_disappear_or_be_counted_twice() {
    assert!(check_counts(1, 1, 1).is_ok());
    for count in [0, 2] {
        assert!(check_counts(count, 1, 1).is_err());
        assert!(check_counts(1, count, 1).is_err());
        assert!(check_counts(1, 1, count).is_err());
    }
}
