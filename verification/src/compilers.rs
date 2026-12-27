//! The standalone proof entry point builds both front ends in one Cargo
//! invocation. The CI entry point already supplies the two executables.
use crate::Result;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn string(v: &Value) -> Result<&str> {
    v.as_str()
        .ok_or_else(|| "expected a string from Cargo".into())
}

fn features(metadata: &Value, workspace: &Path) -> Result<String> {
    let Some([dist]) = metadata["packages"].as_array().map(Vec::as_slice) else {
        return Err("expected one distribution package".into());
    };
    let mut deps = dist["dependencies"]
        .as_array()
        .ok_or("distribution dependencies")?
        .iter()
        .filter(|d| d["name"] == "kio-lang" && d["kind"].is_null());
    let dep = deps
        .next()
        .ok_or("missing distribution dependency on kio-lang")?;
    let mut features = dep["features"]
        .as_array()
        .ok_or("missing distribution feature list")?
        .iter()
        .map(string)
        .collect::<Result<Vec<_>>>()?;
    if deps.next().is_some()
        || dep["uses_default_features"] != false
        || features.is_empty()
        || Path::new(string(&dep["path"])?).canonicalize()? != workspace.canonicalize()?
        || features.iter().any(|&f| matches!(f, "prime" | "default"))
    {
        return Err("expected explicit distribution features without prime or default".into());
    }
    features.push("prime");
    Ok(features.join(","))
}

fn artifacts(output: &str, workspace: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let manifest = workspace.join("Cargo.toml").canonicalize()?;
    let mut bins = BTreeMap::new();
    let mut package = None;
    for line in output.lines() {
        let msg: Value = serde_json::from_str(line)?;
        if msg["reason"] != "compiler-artifact"
            || msg["executable"].is_null()
            || msg["target"]["kind"] != serde_json::json!(["bin"])
            || Path::new(string(&msg["manifest_path"])?).canonicalize()? != manifest
        {
            continue;
        }
        let name = string(&msg["target"]["name"])?;
        let id = string(&msg["package_id"])?;
        if package.get_or_insert_with(|| id.to_owned()) != id
            || bins
                .insert(name.to_owned(), PathBuf::from(string(&msg["executable"])?))
                .is_some()
        {
            return Err("expected two distinct executables from one kio-lang build".into());
        }
    }
    if !bins.keys().map(String::as_str).eq(["kio", "kio-prime"]) {
        return Err("expected both kio and kio-prime from Cargo".into());
    }
    Ok(bins)
}

pub(super) fn build(root: &Path, work: &Path) -> Result {
    let workspace = root.join("kio-rs");
    let cargo = |args: &[&str]| -> Result<String> {
        let output = Command::new("cargo")
            .args(args)
            .current_dir(&workspace)
            .stderr(std::process::Stdio::inherit())
            .output()?;
        if !output.status.success() {
            return Err(format!("cargo {} failed: {}", args[0], output.status).into());
        }
        Ok(String::from_utf8(output.stdout)?)
    };
    let metadata = cargo(&[
        "metadata",
        "--locked",
        "--no-deps",
        "--format-version=1",
        "--manifest-path",
        "dist/Cargo.toml",
    ])?;
    let features = features(&serde_json::from_str(&metadata)?, &workspace)?;
    let output = cargo(&[
        "build",
        "--locked",
        "--target-dir",
        "target/kio-corpus-tools/compilers",
        "--no-default-features",
        "--features",
        &features,
        "--bin",
        "kio",
        "--bin",
        "kio-prime",
        "--message-format=json-render-diagnostics",
        "--config",
        "profile.dev.package.kio-lang.opt-level=2",
        "--config",
        "profile.dev.package.kio-lang.debug-assertions=true",
        "--config",
        "profile.dev.package.kio-lang.overflow-checks=true",
        "--config",
        "profile.dev.package.blake3.opt-level=2",
    ])?;
    for (name, path) in artifacts(&output, &workspace)? {
        fs::copy(path, work.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn require_one_workspace_and_feature_set() -> Result {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let manifest = root.join("Cargo.toml");
        fs::write(&manifest, "")?;
        let dep = json!({"name":"kio-lang","kind":null,"path":root,"features":["surface"],"uses_default_features":false});
        let dist = |deps: Vec<Value>| json!({"packages":[{"dependencies":deps}]});
        assert_eq!(features(&dist(vec![dep.clone()]), root)?, "surface,prime");
        assert!(features(&dist(vec![dep.clone(), dep.clone()]), root).is_err());
        for invalid in [json!([]), json!(["prime"]), json!(["default"])] {
            let mut dep = dep.clone();
            dep["features"] = invalid;
            assert!(features(&dist(vec![dep]), root).is_err());
        }
        let artifact = |name: &str, id: &str| {
            json!({"reason":"compiler-artifact","executable":root.join("nested").join(name),
            "target":{"kind":["bin"],"name":name},"package_id":id,"manifest_path":manifest})
            .to_string()
        };
        let kio = artifact("kio", "a");
        let prime = artifact("kio-prime", "a");
        let ok = format!("{kio}\n{prime}");
        assert_eq!(
            artifacts(&ok, root)?["kio-prime"],
            root.join("nested/kio-prime")
        );
        for invalid in [
            kio.clone(),
            format!("{ok}\n{kio}"),
            format!("{kio}\n{}", artifact("kio-prime", "b")),
        ] {
            assert!(artifacts(&invalid, root).is_err());
        }
        Ok(())
    }
}
