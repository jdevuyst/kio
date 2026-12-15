//! Read the compiler's per-invocation reports and compare them with
//! expected.warnings.json. Both direct jobs and script proxies use this code.
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

type Diagnostics = BTreeMap<String, Value>;
pub(crate) type Expectations = BTreeMap<String, Selection>;

#[derive(Deserialize, Default)]
pub(crate) struct Selection {
    reason: String,
    #[serde(default)]
    pub source: Vec<SourceKey>,
    pub created_by_script: Option<bool>,
    pub prime_parse_error: Option<String>,
    #[serde(default)]
    pub operations: BTreeMap<String, Outcomes>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Outcomes {
    One(Diagnostics),
    Several(Vec<Diagnostics>),
}

impl Outcomes {
    pub fn values(&self) -> &[Diagnostics] {
        match self {
            Self::One(op) => std::slice::from_ref(op),
            Self::Several(ops) => ops,
        }
    }
}

pub(crate) fn load(case: &Path) -> Result<Expectations, String> {
    let file = case.join("expected.warnings.json");
    let bytes = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Expectations::new()),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let mut entries: Expectations =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    for (name, entry) in &mut entries {
        if entry.reason.trim().is_empty() {
            return Err(format!("{name}: expected warnings need a reason"));
        }
        if entry.created_by_script.is_some()
            && (entry.created_by_script != Some(true)
                || entry.source.is_empty()
                || !case.join("run.sh").is_file())
        {
            return Err(format!(
                "{name}: created_by_script needs source warnings and a case script"
            ));
        }
        if let Some(diagnostic) = &entry.prime_parse_error
            && (!name.contains('/')
                || diagnostic.trim().is_empty()
                || !case.join(format!("{name}.pkg.kio")).is_file())
        {
            return Err(format!(
                "{name}: expected Prime parse error needs a scoped package and diagnostic"
            ));
        }
        if entry.source.is_empty() && entry.operations.is_empty() {
            return Err(format!("{name}: empty warning expectation"));
        }
        if let Some((command, _)) = entry.operations.iter().find(|(_, v)| v.values().is_empty()) {
            return Err(format!("{name}: expected warning sets for {command}"));
        }
        entry.source.sort_unstable();
    }
    Ok(entries)
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum FileName {
    Text(String),
    Native(Native),
}

#[derive(Deserialize, Debug)]
enum Native {
    #[cfg(unix)]
    Unix(Vec<u8>),
    #[cfg(windows)]
    Windows(Vec<u16>),
}

impl FileName {
    fn into_path(self) -> PathBuf {
        match self {
            Self::Text(path) => path.into(),
            #[cfg(unix)]
            Self::Native(Native::Unix(bytes)) => {
                use std::os::unix::ffi::OsStringExt;
                std::ffi::OsString::from_vec(bytes).into()
            }
            #[cfg(windows)]
            Self::Native(Native::Windows(units)) => {
                use std::os::windows::ffi::OsStringExt;
                std::ffi::OsString::from_wide(&units).into()
            }
        }
    }
}

#[derive(Deserialize)]
struct Warning {
    path: FileName,
    kind: String,
    span: Span,
    declaration: Option<String>,
}

#[derive(Deserialize)]
struct Span {
    start: usize,
    end: usize,
}

// Keep native paths intact. Lossy display can map two distinct files to
// the same text. The final field is absent for a local binding.
#[derive(Deserialize, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct SourceKey(
    PathBuf,
    String,
    usize,
    usize,
    #[serde(default)] Option<String>,
);

impl Warning {
    fn key(self) -> SourceKey {
        SourceKey(
            self.path.into_path(),
            self.kind,
            self.span.start,
            self.span.end,
            self.declaration,
        )
    }
}

#[derive(Deserialize)]
struct Record {
    root: FileName,
    package: String,
    arguments: Option<Vec<String>>,
    warnings: Vec<Warning>,
    operational: Diagnostics,
}

pub(crate) struct Observation {
    pub root: PathBuf,
    pub package: String,
    pub operation: String,
    pub diagnostics: Diagnostics,
}

fn populated(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

// Exact argument keys in the corpus use shlex.join spelling.
fn argument(word: &str) -> String {
    if !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}

pub(crate) fn resolve(path: PathBuf) -> PathBuf {
    // Temporary packages created by a script may already have disappeared.
    path.canonicalize().unwrap_or(path)
}

pub(crate) fn verify(
    case: &Path,
    expected: &Expectations,
    command: &str,
    file: &Path,
    emitted: bool,
) -> Result<Vec<Observation>, String> {
    let report = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut seen = Vec::new();
    let case = resolve(case.to_owned());
    for (i, line) in report.lines().enumerate() {
        let mut record: Record =
            serde_json::from_str(line).map_err(|e| format!("{}:{}: {e}", file.display(), i + 1))?;
        let root = resolve(record.root.into_path());
        let scoped = root.strip_prefix(&case).ok().and_then(|rel| {
            let name = rel.join(&record.package);
            let key = name.to_str()?;
            #[cfg(windows)]
            let key = &key.replace('\\', "/");
            expected.contains_key(key).then(|| key.to_string())
        });
        let package = scoped.unwrap_or(record.package);
        let empty = Selection::default();
        let entry = expected.get(&package).unwrap_or(&empty);
        let operation = record
            .arguments
            .filter(|args| !args.is_empty())
            .map(|args| {
                args.iter()
                    .map(|s| argument(s))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|exact| entry.operations.contains_key(exact))
            .unwrap_or_else(|| command.into());
        let wanted = entry.operations.get(&operation);
        record.operational.retain(|_, value| populated(value));
        let actual = record.operational;
        let mut source = Vec::new();
        if !emitted {
            source = record.warnings.into_iter().map(Warning::key).collect();
            source.sort_unstable();
        }
        if (!emitted && source != entry.source)
            || !wanted.map_or_else(|| actual.is_empty(), |w| w.values().contains(&actual))
        {
            let source_expected = if emitted { &[][..] } else { &entry.source };
            let ops = wanted.map(Outcomes::values).unwrap_or_default();
            return Err(format!(
                "{command} {package}: warning set differs\n  expected {source_expected:?} {ops:?}\n  actual {source:?} {actual:?}"
            ));
        }
        seen.push(Observation {
            root,
            package,
            operation,
            diagnostics: actual,
        });
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn native_paths_are_exact_and_platform_specific() {
        #[cfg(unix)]
        let (tag, first, second, bad, foreign) = ("Unix", 254, 255, 256, "Windows");
        #[cfg(windows)]
        let (tag, first, second, bad, foreign) = ("Windows", 0xd800, 0xd801, 65536, "Unix");
        let decode = |n: u32| {
            serde_json::from_value::<FileName>(json!({(tag):[n]})).map(FileName::into_path)
        };
        assert_ne!(decode(first).unwrap(), decode(second).unwrap());
        let key = |unit: u32| {
            let warning: Warning = serde_json::from_value(json!({
                "path": {(tag):[unit]}, "kind":"LocalBinding",
                "span":{"start":1,"end":2}
            }))
            .unwrap();
            warning.key()
        };
        assert_ne!(key(first), key(second));
        assert!(decode(bad).is_err());
        assert!(serde_json::from_value::<FileName>(json!({(foreign):[12]})).is_err());
        #[cfg(unix)]
        {
            let warning:Warning=serde_json::from_value(json!({"path":r"dir\file/path.kio","kind":"LocalBinding","span":{"start":1,"end":3}})).unwrap();
            assert_eq!(warning.key().0, Path::new(r"dir\file/path.kio"));
        }
    }

    #[test]
    fn exact_arguments_keep_empty_and_quoted_values() {
        assert_eq!(argument(""), "''");
        assert_eq!(argument("--package=demo"), "--package=demo");
        assert_eq!(argument("it's mine"), "'it'\"'\"'s mine'");
    }
}
