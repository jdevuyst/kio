//! Check the Python package produced by this build. Pyright checks
//! the language version of the generated stubs even on a newer runtime.
pub(in crate::checks) mod layout;
use super::Tool;
use crate::toolchain::Environment;
use kio_ci_scheduler::Work;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

pub(in crate::checks) struct Stubs {
    config: PathBuf,
    inputs: Vec<PathBuf>,
}

impl Stubs {
    pub fn prepare(root: &Path, package: &Path, version: &[u32]) -> Result<Self, String> {
        let [major, minor, ..] = version else {
            return Err("missing Python language version".into());
        };
        let src = package.parent().expect("package in src");
        let entry = package.join("__init__.pyi");
        for file in [package.join("__init__.py"), entry.clone()] {
            super::regular(&file, "Python")?;
        }
        let exports =
            fs::read_to_string(&entry).map_err(|e| format!("{}: {e}", entry.display()))?;
        let mut inputs = vec![entry];
        for item in fs::read_dir(package).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            let name = item.file_name();
            let Some(module) = name
                .to_str()
                .and_then(|s| s.strip_suffix(".pyi"))
                .filter(|s| s.starts_with("_kio_stub_"))
            else {
                continue;
            };
            super::regular(&item.path(), "Python")?;
            let import = format!("from .{module} import *");
            if !exports.lines().any(|line| line == import) {
                return Err(format!(
                    "{} does not re-export {module}",
                    inputs[0].display()
                ));
            }
            inputs.push(item.path());
        }
        if inputs.len() == 1 {
            return Err(format!("no declaration shard in {}", package.display()));
        }
        inputs[1..].sort();
        // Round trips emit into a private target directory. Keep the
        // checker configuration outside both trees being compared.
        let out = root.join("out");
        fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        super::validate_tree(root, &out)?;
        let config = out.join("pyrightconfig.json");
        let settings = serde_json::json!({
            "typeCheckingMode":"strict",
            "pythonVersion":format!("{major}.{minor}"),
            "extraPaths":[src.to_str().ok_or("invalid Python source path")?],
        });
        fs::File::create_new(&config)
            .and_then(|mut file| file.write_all(settings.to_string().as_bytes()))
            .map_err(|e| format!("{}: {e}", config.display()))?;
        Ok(Self { config, inputs })
    }

    pub fn check(&self, work: &Work, root: &Path, tool: &Tool) -> Result<(), String> {
        let mut cmd = checker(&tool.environment)?;
        cmd.current_dir(root)
            .arg("--project")
            .arg(&self.config)
            .args(&self.inputs);
        let result = work.compiler_output(cmd)?;
        if !result.status.success() {
            return Err(format!(
                "pyright failed ({})\n{}{}",
                result.status,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        Ok(())
    }
}

pub(in crate::checks) fn checker(env: &Environment) -> Result<Command, String> {
    let path = env.companion("pyright")?;
    let mut cmd = if let Some(js) = npm_entry(&path) {
        let mut node = Command::new(env.companion("node")?);
        node.arg("--stack-size=4096").arg(js);
        node
    } else {
        Command::new(path)
    };
    env.apply(&mut cmd);
    Ok(cmd)
}

// Large stubs need a larger Node stack. Only bypass a launcher when
// it identifies the npm executable. Preserve custom checker wrappers.
fn npm_entry(path: &Path) -> Option<PathBuf> {
    let entry = path.canonicalize().ok()?;
    let suffix = "node_modules/pyright/index.js";
    if entry.ends_with(suffix) {
        return Some(entry);
    }
    if !entry.ends_with("node_modules/.bin/pyright") {
        return None;
    }
    let shim = fs::read_to_string(&entry).ok()?;
    let mut lines = shim.lines();
    if lines.next()? != "#!/bin/sh" {
        return None;
    }
    let target = Path::new(lines.next()?.strip_prefix("# aube-bin-shim v2 target=")?);
    if target.is_absolute() {
        return None;
    }
    let bin = entry.parent()?;
    let package = bin.parent()?.join("pyright");
    let data = fs::read(package.join("package.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&data).ok()?;
    let declared = package
        .join(manifest["bin"]["pyright"].as_str()?)
        .canonicalize()
        .ok()?;
    let target = bin.join(target).canonicalize().ok()?;
    (manifest["name"] == "pyright" && target == declared && target.ends_with(suffix))
        .then_some(target)
}
