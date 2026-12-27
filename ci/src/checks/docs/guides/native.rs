use super::{Client, Command, Output, Page, Path, Result, fs, read, write};

impl Client<'_> {
    fn rlib(&self, dir: &Path, package: &str) -> Result<()> {
        self.compile(
            dir,
            &[
                "out/rust/src/lib.rs",
                "--crate-type=rlib",
                "--crate-name",
                package,
                "--edition=2024",
                "-C",
                "debuginfo=0",
                "--out-dir",
                ".",
            ],
        )
    }

    pub(super) fn rust(&self, page: &Page, dir: &Path) -> Result<()> {
        self.rlib(dir, "greeter")?;
        for example in &page.examples {
            let text = &example.text;
            let first = text
                .lines()
                .map(str::trim_start)
                .find(|s| !s.is_empty() && !s.starts_with("//"))
                .unwrap_or_default();
            let item = matches!(
                first.split_whitespace().next(),
                Some(
                    "use"
                        | "impl"
                        | "struct"
                        | "enum"
                        | "trait"
                        | "pub"
                        | "fn"
                        | "type"
                        | "const"
                        | "mod"
                )
            ) || first.starts_with("#[");
            let statements = text.lines().any(|s| {
                ["let ", "assert!", "assert_eq!", "assert_ne!"]
                    .iter()
                    .any(|k| s.starts_with(k))
            });
            let kind = if text.contains("fn main") {
                write(dir, "example.rs", text)?;
                "bin"
            } else if item && !statements {
                write(dir, "example.rs", text)?;
                "lib"
            } else {
                let pkg = if text.contains("let pkg") {
                    ""
                } else {
                    "let pkg = greeter::create(MyHost);\nlet _ = &pkg;\n"
                };
                write(
                    dir,
                    "example.rs",
                    &format!(
                        "use greeter::host::greeter::Host;\n#[derive(Clone)] struct MyHost;\nimpl Host for MyHost {{ type String = String; fn print(&self, s: Self::String) {{ let _ = s; }} }}\nfn main() {{\n{pkg}{text}\n}}\n"
                    ),
                )?;
                "bin"
            };
            self.compile(
                dir,
                &[
                    "example.rs",
                    "--extern",
                    "greeter=libgreeter.rlib",
                    "--edition=2024",
                    "-C",
                    "debuginfo=0",
                    "--crate-type",
                    kind,
                    "--emit=metadata",
                ],
            )
            .map_err(|e| format!("line {}: {e}", example.line))?;
        }
        Ok(())
    }

    pub(super) fn rust_contacts(&self, dir: &Path, text: &str) -> Result<Output> {
        self.rlib(dir, "contacts")?;
        write(dir, "client.rs", text)?;
        let binary = format!("client{}", std::env::consts::EXE_SUFFIX);
        self.compile(
            dir,
            &[
                "client.rs",
                "--extern",
                "contacts=libcontacts.rlib",
                "--edition=2024",
                "-C",
                "debuginfo=0",
                "-o",
                &binary,
            ],
        )?;
        self.run(dir, Command::new(dir.join(binary)), &[])
    }

    fn javac(&self, dir: &Path, package: &str, name: &str, text: &str) -> Result<()> {
        let source = format!("{name}.java");
        write(dir, &source, text)?;
        let folder = dir.join("out/java").join(package);
        let mut files = fs::read_dir(&folder)
            .map_err(|e| format!("{}: {e}", folder.display()))?
            .map(|e| e.map(|f| f.path()))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        files.retain(|file| file.extension().is_some_and(|ext| ext == "java"));
        if files.is_empty() {
            return Err("no generated Java sources".into());
        }
        files.sort();
        let mut cmd = self.env.command();
        cmd.args(["-d", "classes"]).args(files);
        self.run(dir, cmd, &[&source])?;
        Ok(())
    }

    pub(super) fn java(&self, page: &Page, dir: &Path) -> Result<()> {
        let mut imports = std::collections::BTreeSet::new();
        let mut types = String::new();
        let mut body = String::new();
        for example in &page.examples {
            let text = &example.text;
            let words = text.split_whitespace().collect::<Vec<_>>();
            if words
                .windows(2)
                .any(|w| w[0] == "void" && (w[1] == "main" || w[1].starts_with("main(")))
            {
                let name = text
                    .lines()
                    .find_map(|line| {
                        let rest = line.trim_start().strip_prefix("public ")?;
                        let rest = rest.strip_prefix("final ").unwrap_or(rest);
                        rest.strip_prefix("class ")?.split([' ', '{', '<']).next()
                    })
                    .unwrap_or("Main");
                if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return Err("invalid public class name".into());
                }
                self.javac(dir, "greeter", name, text)?;
            } else {
                let output = if words
                    .iter()
                    .any(|w| matches!(*w, "class" | "interface" | "enum"))
                {
                    &mut types
                } else {
                    &mut body
                };
                for line in text.lines() {
                    if line.trim_start().starts_with("import ") {
                        imports.insert(line);
                    } else {
                        output.push_str(line);
                        output.push('\n');
                    }
                }
            }
        }
        if !(imports.is_empty() && types.is_empty() && body.is_empty()) {
            let preamble = imports.into_iter().collect::<Vec<_>>().join("\n");
            self.javac(dir,"greeter","Walkthrough",&format!("{preamble}\n{types}\npublic class Walkthrough {{ public static void main(String[] args) {{\n{body}\n}} }}\n"))?;
        }
        Ok(())
    }

    pub(super) fn java_contacts(&self, dir: &Path, text: &str) -> Result<Output> {
        self.javac(dir, "contacts", "Host", text)?;
        self.run(dir, self.companion("java")?, &["-cp", "classes", "Host"])
    }

    pub(super) fn swift(&self, page: &Page, dir: &Path) -> Result<()> {
        let source = read(&dir.join("out/swift/API.swift"))?;
        let module = source
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("// kio-swift-module:"))
            .map(str::trim)
            .filter(|m| !m.is_empty() && m.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .ok_or("missing Swift module header")?;
        self.compile(
            dir,
            &[
                "-emit-module",
                "-module-name",
                module,
                "-emit-module-path",
                &format!("{module}.swiftmodule"),
                "-module-cache-path",
                "mc",
                "out/swift/API.swift",
                "out/swift/HostRequirements.swift",
                "out/swift/Values.swift",
                "out/swift/Implementation.swift",
                "out/swift/KioRuntime.swift",
            ],
        )?;
        let test = |text: &str| {
            write(dir, "example.swift", text)?;
            self.compile(
                dir,
                &[
                    "-typecheck",
                    "-I",
                    ".",
                    "-module-name",
                    "hostcheck",
                    "-module-cache-path",
                    "mc",
                    "example.swift",
                ],
            )
        };
        let mut fragments = String::new();
        for example in &page.examples {
            let code = &example.text;
            if code.contains("switch result") {
                test(&format!(
                    "enum __Sum {{ case _0(Swift.String); case _1(Swift.Int) }}\nfunc use<T>(_ x: T) {{}}\nlet result: __Sum = ._0(\"x\")\n{code}"
                ))?;
            } else if code.contains("struct ") && code.contains("Greeter.create") {
                test(code)?;
            } else {
                fragments.push_str(code);
                fragments.push('\n');
            }
        }
        if !fragments.is_empty() {
            test(&fragments)?;
        }
        Ok(())
    }

    pub(super) fn swift_contacts(&self, dir: &Path, text: &str) -> Result<Output> {
        write(dir, "Sources/ContactClient/main.swift", text)?;
        write(
            dir,
            "Package.swift",
            r#"// swift-tools-version: 6.4
import PackageDescription
let package = Package(
    name: "ContactClient",
    dependencies: [.package(path: "out/swift")],
    targets: [
        .executableTarget(
            name: "ContactClient",
            dependencies: [.product(name: "Contacts", package: "swift")]
        )
    ]
)
"#,
        )?;
        self.run(
            dir,
            self.companion("swift")?,
            &["run", "--scratch-path", "build", "ContactClient"],
        )
    }
}
