//! Check the two different uses of the dynamic loader. Interpreter cases
//! depend on adapter coverage. Scripted hosts compile the loader itself.
use super::{Verdict, report};
use crate::corpus::arguments;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

// Use the runner's actual protocol parser and support classification. The
// launcher needs neither its host fixtures nor its optional Rust adapter.
#[allow(dead_code, unexpected_cfgs)]
#[path = "../../../infra/kio-test-runner-rs/src/shared/protocol.rs"]
mod protocol;

const ENABLE: &str = "DYN_LOAD_PRIME";
const SKIP: &str = "SKIP_DYN_LOAD_PRIME";
const HOST: &str = "DYN_LOAD_HOST";

fn directories(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut result = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            result.push(entry.path());
        }
    }
    result.sort();
    Ok(result)
}

fn manifests(case: &Path) -> io::Result<Vec<PathBuf>> {
    let mut result = Vec::new();
    let root = case.join("workdir");
    if !root.try_exists()? {
        return Ok(result);
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry.file_name().as_encoded_bytes().ends_with(b".pkg.kio")
        {
            result.push(entry.path());
        }
    }
    Ok(result)
}

enum Eligibility {
    Excluded(String),
    Manifest(String),
}

fn eligibility(case: &Path) -> io::Result<Eligibility> {
    if !case.join("run.args").is_file()
        || case.join("run.sh").try_exists()?
        || case.join("run.stdin").try_exists()?
    {
        return Ok(Eligibility::Excluded("not a standard run.args case".into()));
    }
    if fs::read_to_string(case.join("expected.exit"))?.trim() != "0" {
        return Ok(Eligibility::Excluded("expected exit is not 0".into()));
    }
    let args = arguments(
        &fs::read_to_string(case.join("run.args"))?,
        "dyn-load-prime",
    )
    .map_err(io::Error::other)?;
    let (options, rest) = args.as_chunks::<2>();
    debug_assert!(rest.is_empty(), "parsed options have a name and value");
    let name = options
        .iter()
        .find(|[key, _]| key == "--protocol")
        .map_or(protocol::EMPTY_PROTOCOL_NAME, |[_, name]| name.as_str());
    match protocol::RunnerProtocol::parse(name) {
        Err(_) => {
            return Ok(Eligibility::Excluded(format!(
                "unknown runner protocol {name:?}"
            )));
        }
        Ok(p) if !p.supports_dyn_load_prime() => {
            return Ok(Eligibility::Excluded(format!(
                "no complete adapter for {name:?}"
            )));
        }
        Ok(_) => {}
    }
    let files = manifests(case)?;
    let [manifest] = files.as_slice() else {
        return Ok(Eligibility::Excluded(format!(
            "expected one root manifest, found {}",
            files.len()
        )));
    };
    let text = fs::read_to_string(manifest)?;
    if !text.lines().any(|line| line.starts_with("build {")) {
        return Ok(Eligibility::Excluded("no build block".into()));
    }
    Ok(Eligibility::Manifest(text))
}

pub(in crate::checks) fn marker(case: &Path) -> io::Result<bool> {
    let enabled = case.join(ENABLE).is_file();
    let skipped = case.join(SKIP).is_file();
    if enabled && skipped {
        return Err(io::Error::other(format!("both {ENABLE} and {SKIP}")));
    }
    match eligibility(case)? {
        Eligibility::Excluded(reason) if enabled || skipped => {
            Err(io::Error::other(format!("stale marker ({reason})")))
        }
        Eligibility::Excluded(_) => Ok(false),
        Eligibility::Manifest(_) if skipped => {
            if fs::read_to_string(case.join(SKIP))?.trim().is_empty() {
                return Err(io::Error::other(format!("{SKIP} requires a reason")));
            }
            Ok(false)
        }
        Eligibility::Manifest(_) if !enabled => Err(io::Error::other(format!(
            "missing {ENABLE} or a reasoned {SKIP}"
        ))),
        Eligibility::Manifest(text)
            if !text
                .lines()
                .any(|line| line.starts_with("  target kio-prime {")) =>
        {
            Err(io::Error::other(format!(
                "{ENABLE} requires a target kio-prime block"
            )))
        }
        Eligibility::Manifest(_) => Ok(true),
    }
}

pub(in crate::checks) fn coverage(root: &Path) -> Verdict {
    let goldens = root.join("test-data/goldens");
    let success = goldens.join("00_success");
    let cases = directories(&success).map_err(|e| format!("{}: {e}", success.display()))?;
    if cases.is_empty() {
        return Err("no success goldens".into());
    }
    let mut errors = Vec::new();
    let mut marked = 0;
    for case in &cases {
        match marker(case) {
            Ok(eligible) => marked += usize::from(eligible),
            Err(e) => errors.push(format!("{}: {e}", case.display())),
        }
    }
    // Look beyond indexed cases. A stray marker has no expected.exit.
    let mut pending = vec![goldens];
    while let Some(dir) = pending.pop() {
        if dir != success {
            for name in [ENABLE, SKIP, HOST] {
                if dir.join(name).is_file() {
                    errors.push(format!("{} outside 00_success", dir.join(name).display()));
                }
            }
            for path in directories(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                pending.push(path);
            }
        }
    }
    report(
        format!(
            "{marked} interpreter cases in {} success goldens",
            cases.len()
        ),
        errors,
    )
}

const BRIDGE: [&str; 8] = [
    "testapi",
    "testapi/arith",
    "testapi/fmt",
    "testapi/io",
    "testapi/iter",
    "testapi/main",
    "testapi/scalar",
    "testapi/text",
];

fn invokes_runner(script: &str) -> bool {
    let mut logical = String::new();
    for line in script.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let line = line.split_once(" #").map_or(line, |(s, _)| s).trim_end();
        if let Some(prefix) = line.strip_suffix('\\') {
            logical.push_str(prefix);
            logical.push(' ');
            continue;
        }
        logical.push_str(line);
        if logical.split(['|', ';']).any(|part| {
            let mut words = part.split_ascii_whitespace();
            if words.next() != Some("\"$KIO_RUNNER\"") {
                return false;
            }
            while let Some(word) = words.next() {
                let name = if word == "--protocol" {
                    words.next()
                } else {
                    word.strip_prefix("--protocol=")
                };
                if let Some(name) = name {
                    return name == protocol::TESTAPI_DYN_LOAD_PROTOCOL_NAME;
                }
            }
            false
        }) {
            return true;
        }
        logical.clear();
    }
    false
}

fn scripted_host(case: &Path, expected: &str) -> io::Result<bool> {
    let marked = match case.join(HOST).symlink_metadata() {
        Ok(m) if m.is_file() && m.len() == 0 => true,
        Ok(_) => {
            return Err(io::Error::other(format!(
                "{HOST} must be an empty regular file"
            )));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let script = match fs::read_to_string(case.join("run.sh")) {
        Ok(s) => s,
        Err(e) if !marked && e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io::Error::other(format!("run.sh: {e}"))),
    };
    // Check both directions. Losing the marker must not let a scripted host
    // escape the audit. The launcher still executes the entire script.
    let uses_loader = script.lines().any(|line| line.trim() == expected);
    let runs_host = invokes_runner(&script);
    if !marked {
        if uses_loader || runs_host {
            return Err(io::Error::other(format!("missing {HOST}")));
        }
        return Ok(false);
    }
    if !uses_loader {
        return Err(io::Error::other(format!("expected {expected}")));
    }
    if !runs_host {
        return Err(io::Error::other(
            "run.sh must invoke KIO_RUNNER with the testapi-dyn-load protocol",
        ));
    }
    let files = manifests(case)?;
    let [file] = files.as_slice() else {
        return Err(io::Error::other(format!(
            "expected exactly one root package manifest, found {}",
            files.len()
        )));
    };
    let manifest = fs::read_to_string(file)?;
    let mut lines = manifest
        .lines()
        .map(|s| s.split_once("//").map_or(s, |(s, _)| s).trim());
    if !lines.any(|s| s.strip_prefix("bridge").is_some_and(|t| t.trim() == "{")) {
        return Err(io::Error::other("missing bridge block"));
    }
    let mut entries = Vec::new();
    for line in lines {
        if line.starts_with('}') {
            entries.sort();
            return if entries == BRIDGE {
                Ok(true)
            } else {
                Err(io::Error::other(format!(
                    "bridge surface must exactly match testapi-dyn-load, found {entries:?}"
                )))
            };
        }
        if !line.is_empty() {
            entries.push(line.trim_end_matches(';').trim());
        }
    }
    Err(io::Error::other("unterminated bridge block"))
}

pub(in crate::checks) fn hosts(root: &Path) -> Verdict {
    let libraries = crate::poc::Libraries::read(root)?;
    let expected = format!(r#"PKG_SRC="$REPO_ROOT/{}/workdir""#, libraries.loader);
    let success = root.join("test-data/goldens/00_success");
    let mut count = 0;
    let mut errors = Vec::new();
    for case in directories(&success).map_err(|e| format!("{}: {e}", success.display()))? {
        match scripted_host(&case, &expected) {
            Ok(true) => count += 1,
            Ok(false) => (),
            Err(e) => errors.push(format!("{}: {e}", case.display())),
        }
    }
    if count == 0 && errors.is_empty() {
        return Err("found no scripted dynamic loader host cases".into());
    }
    let noun = if count == 1 { "host" } else { "hosts" };
    report(format!("checked {count} scripted {noun}"), errors)
}
