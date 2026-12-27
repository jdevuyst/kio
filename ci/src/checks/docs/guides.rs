//! Compile the host guides independently. Every native compiler, including
//! an interpreter checking a host program, uses the shared compiler limits.
//! Go aliases, Swift sums and TypeScript declaration examples use
//! self-contained illustrations. They do not exist in the greeter API.
pub(in crate::checks) mod controls;
mod dynamic;
mod go;
mod haskell;
mod native;
mod page;

use super::{Snapshot, Verdict, check};
use crate::{
    exec::schedule_root,
    toolchain::{CATALOG, Environment, Installation, local::Search, store, verified::Pin},
};
use kio_ci_scheduler::Work;
use page::Page;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

type Result<T> = std::result::Result<T, String>;

fn write(dir: &Path, name: &str, text: &str) -> Result<()> {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().ok_or("missing parent directory")?)
        .and_then(|_| fs::write(&path, text))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .map(|s| s.replace("\r\n", "\n"))
        .map_err(|e| format!("{}: {e}", path.display()))
}

struct Client<'a> {
    work: &'a Work,
    tools: &'a Snapshot,
    env: &'a Environment,
    lang: &'static str,
    baseline: &'static str,
}

impl Client<'_> {
    fn build(&self, dir: &Path, package: &str, module: &str, source: &str) -> Result<()> {
        let Self { lang, baseline, .. } = self;
        write(dir, &format!("src/{module}.kio"), source)?;
        write(
            dir,
            &format!("{package}.pkg.kio"),
            &format!(
                "pkg {package};\nbuild {{\n  target {lang} {{ out \"out/{lang}/\"; baseline {baseline} }}\n}}\nbridge {{ {module} }}\n"
            ),
        )?;
        check(self.work, self.tools, dir, &["build", self.lang])
    }

    fn companion(&self, name: &str) -> Result<Command> {
        let mut cmd = Command::new(self.env.companion(name)?);
        self.env.apply(&mut cmd);
        Ok(cmd)
    }

    fn run(&self, dir: &Path, mut cmd: Command, args: &[&str]) -> Result<Output> {
        cmd.current_dir(dir).args(args);
        let label = format!("{cmd:?}");
        let out = self
            .work
            .compiler_output(cmd)
            .map_err(|e| format!("{label}: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{label} failed ({})\n{}{}",
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(out)
    }

    fn compile(&self, dir: &Path, args: &[&str]) -> Result<()> {
        self.run(dir, self.env.command(), args).map(|_| ())
    }

    fn greeter(&self, page: &Page, dir: &Path) -> Result<()> {
        match self.lang {
            "js" => self.javascript(page, dir),
            "ts" => self.typescript(page, dir),
            "python" => self.python(page, dir),
            "rust" => self.rust(page, dir),
            "go" => self.go(page, dir),
            "java" => self.java(page, dir),
            "swift" => self.swift(page, dir),
            "haskell" => self.haskell(page, dir),
            _ => Err(format!("missing {} guide checks", self.lang)),
        }
    }

    fn contacts(&self, page: &Page, dir: &Path, source: &str) -> Result<()> {
        self.build(dir, "contacts", "contacts", source)?;
        let text = &page.contacts;
        let output = match self.lang {
            "js" => {
                write(dir, "host.mjs", text)?;
                self.run(dir, self.env.command(), &["host.mjs"])?
            }
            "ts" => {
                write(dir, "package.json", r#"{ "type": "module" }"#)?;
                write(dir, "host.ts", text)?;
                self.compile(
                    dir,
                    &[
                        "--strict",
                        "--target",
                        "es2020",
                        "--module",
                        "nodenext",
                        "--moduleResolution",
                        "nodenext",
                        "host.ts",
                    ],
                )?;
                self.run(dir, self.companion("node")?, &["host.js"])?
            }
            "python" => self.typed_python(dir, text)?,
            "rust" => self.rust_contacts(dir, text)?,
            "go" => self.go_contacts(dir, text)?,
            "java" => self.java_contacts(dir, text)?,
            "swift" => self.swift_contacts(dir, text)?,
            "haskell" => self.haskell_contacts(dir, text)?,
            _ => return Err(format!("missing {} contacts check", self.lang)),
        };
        expect(&output, "Ada <ada@example.test>\nContact not found\n")
    }
}

fn expect(out: &Output, expected: &str) -> Result<()> {
    if out.stdout != expected.as_bytes() {
        return Err(format!(
            "expected {expected:?}, got {:?}",
            String::from_utf8_lossy(&out.stdout)
        ));
    }
    Ok(())
}

struct Selection {
    baseline: &'static str,
    tool: Option<Installation>,
}

#[derive(Default)]
pub(in crate::checks) struct Tools(std::collections::BTreeMap<&'static str, Selection>);

impl Tools {
    pub(in crate::checks) fn prepare(&mut self, root: &Path, lang: &'static str) -> Result<()> {
        if let std::collections::btree_map::Entry::Vacant(slot) = self.0.entry(lang) {
            let search = Search::from_system(&store::resolve(root)?);
            slot.insert(select_tool(&search, lang, |host, range| {
                Pin::for_check(root, host, range, None)
            })?);
        }
        Ok(())
    }
}

fn select_tool(
    search: &Search,
    lang: &'static str,
    required_tool: impl FnOnce(
        &crate::toolchain::Host,
        &crate::toolchain::Support,
    ) -> Result<Installation>,
) -> Result<Selection> {
    let host = CATALOG
        .get(lang)
        .ok_or_else(|| format!("unknown host {lang}"))?;
    let [baseline] = host.baselines else {
        return Err(format!(
            "select the documented generation baseline for {lang}"
        ));
    };
    let mut tool = search
        .guide(lang)?
        .into_iter()
        .filter(|t| baseline.execution.host_tool().accepts(&t.version))
        .max_by(|a, b| a.version.cmp(&b.version));
    let required = matches!(lang, "js" | "ts" | "rust" | "python");
    if required && tool.is_none() {
        tool = Some(required_tool(host, baseline.execution.host_tool())?);
    }

    Ok(Selection {
        baseline: baseline.name,
        tool,
    })
}

pub(in crate::checks) fn guide(
    root: &Path,
    tools: &Snapshot,
    lang: &'static str,
    selected: &Tools,
) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let text = read(&root.join(format!("docs/hosts/{lang}.md")))?;
    let shared = read(&root.join("ci/fixtures/host-docs/contacts.kio"))?;
    let page = Page::parse(&text, lang, &shared)?;
    let Selection { baseline, tool } = &selected.0[lang];
    let dir = tools.directory().join(format!("guide-{lang}"));
    let package = dir.join("greeter");
    for (file, body) in &page.files {
        write(&package, file, body)?;
    }
    check(&work, tools, &package, &["build", lang])?;
    let Some(tool) = tool else {
        return Ok(format!(
            "built {lang} example. SKIP host fences and contacts (no compatible toolchain)"
        ));
    };
    let client = Client {
        work: &work,
        tools,
        env: tool.environment(),
        lang,
        baseline,
    };
    client
        .greeter(&page, &package)
        .map_err(|e| format!("{lang} greeter: {e}"))?;
    client
        .contacts(&page, &dir.join("contacts"), &shared)
        .map_err(|e| format!("{lang} contacts: {e}"))?;
    let level = match lang {
        "js" => "syntax checked, greeting and Unit result verified",
        "python" => {
            "syntax checked, typed imports checked, typed, dynamic and callback clients executed"
        }
        "haskell" => "Cabal build, greeting and Box round trip verified",
        _ => "compiled or type checked",
    };
    Ok(format!(
        "{} {lang} fences {level}. Contacts client executed with both results verified. Tool version {}",
        page.examples.len(),
        tool.version
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_core_tools_fail_and_optional_pages_still_build() {
        let empty = Search::from_directories(vec![]);
        for h in CATALOG.hosts() {
            let result = select_tool(&empty, h.name, |_, _| Err("missing tools".into()));
            if matches!(h.name, "rust" | "python" | "js" | "ts") {
                assert!(result.is_err(), "{}", h.name);
            } else {
                assert!(result.unwrap().tool.is_none());
            }
        }
    }

    #[test]
    fn every_host_has_exactly_one_guide_check() {
        let mut actual = crate::checks::selection::registered("host-docs-snippets")
            .map(|check| check.id.split_once('/').unwrap().1)
            .collect::<Vec<_>>();
        let mut expected = CATALOG.hosts().map(|h| h.name).collect::<Vec<_>>();
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected);
    }
}
