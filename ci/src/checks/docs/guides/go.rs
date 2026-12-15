use super::{Client, Command, Output, Page, Path, Result, write};

impl Client<'_> {
    fn go_build(&self, dir: &Path, module: &str, package: &str, program: &str) -> Result<()> {
        let host = dir.join("host");
        let manifest = format!(
            "module example-host\n\ngo 1.27\n\nrequire {module} v0.0.0\n\nreplace {module} => ../{package}\n"
        );
        write(&host, "go.mod", &manifest)?;
        write(&host, "main.go", program)?;
        let mut go = self.env.command();
        go.env("GOFLAGS", "-mod=mod")
            .env("GOPROXY", "off")
            .env("GOWORK", "off")
            .env("GO111MODULE", "on")
            .env("GOENV", "off")
            .env("GOEXPERIMENT", "")
            .env("GOTOOLCHAIN", "local")
            .env("TEST_TELEMETRY_DIR", dir.join(".telemetry"))
            .env("GOCACHE", dir.join("gocache"))
            .env("GOMODCACHE", dir.join("gomodcache"));
        self.run(&host, go, &["build", "."])?;
        Ok(())
    }

    pub(super) fn go(&self, page: &Page, dir: &Path) -> Result<()> {
        let mut top = String::new();
        let mut statements = String::new();
        for example in &page.examples {
            let code = &example.text;
            if code.contains("PairResult") || code.contains("ChoiceResult") {
                write(dir, "illustration/go.mod", "module greeter\n\ngo 1.27\n")?;
                write(
                    dir,
                    "illustration/shapes.go",
                    include_str!("../../../../fixtures/host-docs/shapes.go"),
                )?;
                let program = format!(
                    "package main\n\nimport \"greeter\"\n\nfunc use(x any) {{ _ = x }}\n\nfunc main() {{\n{code}\n}}\n"
                );
                self.go_build(dir, "greeter", "illustration", &program)?;
            } else if code.contains("func main") {
                self.go_build(dir, "greeter", "out/go", code)?;
            } else if code.lines().any(|l| {
                matches!(
                    l.split_whitespace().next(),
                    Some("package" | "import" | "func" | "type" | "var" | "const")
                )
            }) {
                top.push_str(code);
                top.push('\n');
            } else {
                statements.push_str(code);
                statements.push('\n');
            }
        }
        if !(top.is_empty() && statements.is_empty()) {
            if !top
                .lines()
                .any(|line| line.trim_start().starts_with("package "))
            {
                top.insert_str(0, "package main\n\n");
            }
            let program = format!("{top}\nfunc main() {{\n{statements}\n}}\n");
            self.go_build(dir, "greeter", "out/go", &program)?;
        }
        Ok(())
    }

    pub(super) fn go_contacts(&self, dir: &Path, code: &str) -> Result<Output> {
        self.go_build(dir, "contacts", "out/go", code)?;
        self.run(
            dir,
            Command::new(dir.join(format!("host/example-host{}", std::env::consts::EXE_SUFFIX))),
            &[],
        )
    }
}
