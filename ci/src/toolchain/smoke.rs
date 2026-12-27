//! Compile and run independent, tiny host programs in an attested environment.
//! This exercises a development installation without building a Kio compiler.
use super::{Environment, local::Tool, managed::output, verified::Pin};
use crate::scratch::Scratch;
use std::{env, fs, path::Path, process::Command};

struct Trial<'a> {
    tools: &'a Environment,
    dir: &'a Path,
}

impl Trial<'_> {
    fn command(&self, name: &str) -> Result<Command, String> {
        let mut cmd = Command::new(self.tools.companion(name)?);
        self.tools.apply(&mut cmd);
        cmd.current_dir(self.dir);
        Ok(cmd)
    }

    fn write(&self, name: &str, body: &str) -> Result<(), String> {
        fs::write(self.dir.join(name), body).map_err(|e| format!("{name}: {e}"))
    }

    fn compile(&self, compiler: &str, args: &[&str]) -> Result<(), String> {
        let mut cmd = self.command(compiler)?;
        if compiler == "ghc" {
            cmd.env(
                "GHC_PACKAGE_PATH",
                output(self.command("ghc")?.arg("--print-global-package-db"))?,
            );
        }
        let exe = self.dir.join(format!("answer{}", env::consts::EXE_SUFFIX));
        cmd.args(args).arg("-o").arg(&exe);
        if compiler == "go" {
            cmd.arg("witness.go");
        }
        output(&mut cmd)?;
        let mut run = Command::new(exe);
        self.tools.apply(&mut run);
        answer(run.current_dir(self.dir))
    }

    fn selected(&self, name: &str) -> Result<(), String> {
        let expected = self.tools.companion(name)?;
        let actual = output(self.command("mise")?.args(["which", name]))?;
        if Path::new(&actual) != expected {
            return Err(format!(
                "mise chose {actual}, PATH selected {}",
                expected.display()
            ));
        }
        println!("{name}: {actual}");
        Ok(())
    }

    fn run(&self, host: &str) -> Result<(), String> {
        match host {
            "js" => answer(self.command("node")?.args(["-e", "console.log(20 + 22)"])),
            "ts" => {
                self.selected("node")?;
                self.selected("tsc")?;
                self.write(
                    "witness.ts",
                    "const answer: number = 20 + 22; console.log(answer);\n",
                )?;
                output(self.command("tsc")?.args([
                    "--strict",
                    "--target",
                    "es2020",
                    "--module",
                    "commonjs",
                    "witness.ts",
                ]))?;
                answer(self.command("node")?.arg("witness.js"))
            }
            "python" => {
                let python = Tool::for_host(host).unwrap().command;
                self.selected("pyright")?;
                let data = self
                    .tools
                    .variables
                    .get("MISE_DATA_DIR")
                    .and_then(|v| v.as_ref())
                    .ok_or("missing managed mise directory")?;
                let owner = Path::new(data)
                    .join("installs/npm-pyright")
                    .canonicalize()
                    .map_err(|e| format!("expected the owned Pyright installation: {e}"))?;
                super::locate::within(&self.tools.companion("pyright")?, &owner)?;
                self.write("witness.py", "answer: int = 20 + 22\nprint(answer)\n")?;
                output(
                    self.command("pyright")?
                        .arg("--pythonpath")
                        .arg(self.tools.companion(python)?)
                        .arg("witness.py"),
                )?;
                answer(self.command(python)?.arg("witness.py"))
            }
            "rust" => {
                let sysroot = output(self.command("rustc")?.args(["--print", "sysroot"]))?;
                let delegated = output(
                    self.command("mise")?
                        .args(["exec", "rust", "--", "rustc", "--print", "sysroot"]),
                )?;
                if sysroot != delegated {
                    return Err(format!(
                        "rustc sysroot {sysroot} differs from mise: {delegated}"
                    ));
                }
                println!("rustc sysroot: {sysroot}");
                self.write("witness.rs", "fn main() { println!(\"{}\", 20 + 22); }\n")?;
                self.compile("rustc", &["witness.rs"])
            }
            "go" => {
                self.write(
                    "witness.go",
                    "package main\nimport \"fmt\"\nfunc main() { fmt.Println(20 + 22) }\n",
                )?;
                self.compile("go", &["build"])
            }
            "java" => {
                self.write("Witness.java", "class Witness { public static void main(String[] args) { System.out.println(20 + 22); } }\n")?;
                output(self.command("javac")?.arg("Witness.java"))?;
                answer(self.command("java")?.args(["-cp", ".", "Witness"]))
            }
            "swift" => {
                self.write("witness.swift", "import Foundation\nprint(20 + 22)\n")?;
                self.compile("swiftc", &["witness.swift"])
            }
            "haskell" => {
                self.write(
                    "Main.hs",
                    "module Main where\nmain :: IO ()\nmain = print (20 + 22 :: Integer)\n",
                )?;
                self.compile(
                    "ghc",
                    &["-no-user-package-db", "-package-env", "-", "-v0", "Main.hs"],
                )?;
                self.write("kio-toolchain-witness.cabal", "cabal-version: 2.4\nname: kio-toolchain-witness\nversion: 0.1.0.0\nbuild-type: Simple\nexecutable witness\n  main-is: Main.hs\n  build-depends: base\n  default-language: Haskell2010\n")?;
                let mut cabal = self.command("cabal")?;
                super::offline_cabal(self.dir, &mut [&mut cabal])?;
                answer(cabal.args(["v2-run", "--offline", "-v0", "witness"]))
            }
            _ => Err(format!("missing native installer check for {host}")),
        }
    }
}

fn answer(cmd: &mut Command) -> Result<(), String> {
    let text = output(cmd)?;
    if text != "42" {
        return Err(format!(
            "expected 42 from {}, got {text:?}",
            cmd.get_program().to_string_lossy()
        ));
    }
    Ok(())
}

pub(super) fn check(repo: &Path, tools: &Environment, pins: &[Pin]) -> Result<(), String> {
    let scratch = Scratch::create(repo)?;
    for pin in pins {
        let tool = Tool::for_host(pin.host).ok_or("missing host tool")?;
        let mut selected = tools.clone();
        selected.program = tools.companion(tool.command)?;
        let version = tool
            .read_version(&selected)
            .ok_or_else(|| format!("cannot identify {}", selected.program.display()))?;
        println!("{} {version} {}", pin.host, selected.program.display());
        let dir = scratch.work().join(pin.host);
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        Trial { tools, dir: &dir }
            .run(pin.host)
            .map_err(|e| format!("{}: {e}", pin.host))?;
        println!("{}: 42", pin.host);
    }
    Ok(())
}
