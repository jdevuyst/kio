use super::{Client, Command, Output, Page, Path, Result, expect, write};

impl Client<'_> {
    fn cabal(&self, dir: &Path, target: &str) -> Result<Output> {
        let mut build = self.companion("cabal")?;
        let mut locate = self.companion("cabal")?;
        crate::toolchain::offline_cabal(dir, &mut [&mut build, &mut locate])?;
        self.run(dir, build, &["v2-build", "--offline", target])?;
        let out = self.run(dir, locate, &["list-bin", "--offline", target])?;
        let binary = std::str::from_utf8(&out.stdout)
            .map_err(|e| e.to_string())?
            .trim();
        if !Path::new(binary).is_absolute() {
            return Err(format!("unexpected Cabal path: {binary}"));
        }
        self.run(dir, Command::new(binary), &[])
    }

    pub(super) fn haskell(&self, page: &Page, dir: &Path) -> Result<()> {
        for (key, file) in [
            ("packages:", "cabal.project"),
            ("cabal-version:", "host/host.cabal"),
        ] {
            let mut found = page
                .text
                .iter()
                .filter(|s| s.lines().any(|l| l.starts_with(key)));
            let Some(body) = found.next().filter(|_| found.next().is_none()) else {
                return Err(format!("expected one {file} fence"));
            };
            write(dir, file, body)?;
        }
        write(dir, "cabal.project.local", "active-repositories: :none\n")?;
        for example in &page.examples {
            write(dir, "host/app/Main.hs", &example.text)?;
            let out = self.cabal(dir, "exe:greeter-host")?;
            if !out.stderr.is_empty() {
                return Err(String::from_utf8_lossy(&out.stderr).into());
            }
            expect(&out, "hello\n")?;
        }
        Ok(())
    }

    pub(super) fn haskell_contacts(&self, dir: &Path, text: &str) -> Result<Output> {
        write(dir, "host/Main.hs", text)?;
        write(
            dir,
            "cabal.project",
            "packages: out/haskell host\nactive-repositories: :none\n",
        )?;
        write(
            dir,
            "host/host.cabal",
            r#"cabal-version: 2.4
name: contacts-example-host
version: 0.0.0
build-type: Simple
executable contacts-example-host
  main-is: Main.hs
  build-depends: base, contacts
  default-language: Haskell2010
"#,
        )?;
        self.cabal(dir, "exe:contacts-example-host")
    }
}
