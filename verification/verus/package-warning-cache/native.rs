//! Check cold and warm reports from both compilers against independently
//! computed source locations and warning records.
use crate::{Result, read};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const MANIFEST: &str = "pkg app;\nbridge { api }\nbuild { cache \"out/cache\" }\n";
const KEPT: &str =
    "mod api; host fn effect() -> .; pub fn run() -> . { let kept = effect(); () }\n";
const API: &str = "src/api.kio";
const SKIP_BINDING: &[&str] = &["check", "--ignore-warning", "unused-binding"];
const HIT: &str = "hit:";
const MISS: &str = "miss";
const WRITE: &str = "first-write:";
const REFRESH: &str = "refreshed warnings:";
const DISABLED: &str = "disabled";

#[derive(PartialEq, Debug)]
struct Report {
    stdout: String,
    stderr: String,
    record: Value,
}

impl Report {
    fn warnings(&self) -> Result<&[Value]> {
        self.record
            .get("warnings")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .ok_or_else(|| "missing warning array".into())
    }
    fn messages(&self) -> (&str, &str) {
        (&self.stdout, &self.stderr)
    }
}

#[derive(Default)]
struct Request {
    plain: bool,
    timing: bool,
    operational_only: bool,
    forbid_refresh: bool,
    write_failure: bool,
}

struct App<'a> {
    compiler: &'a Path,
    root: PathBuf,
}

impl<'a> App<'a> {
    fn new(compiler: &'a Path, root: PathBuf, api: &str) -> Result<Self> {
        fs::create_dir(&root)?;
        fs::create_dir(root.join("src"))?;
        fs::write(root.join("app.pkg.kio"), MANIFEST)?;
        fs::write(root.join(API), api)?;
        Ok(Self { compiler, root })
    }

    fn cache(&self) -> PathBuf {
        self.root.join("out/cache/package-check/app")
    }

    fn run(
        &self,
        args: &[&str],
        status: i32,
        event: &str,
        request: Request,
    ) -> Result<(Report, String)> {
        let mut cmd = Command::new(self.compiler);
        cmd.current_dir(&self.root)
            .args(args)
            .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT")
            .env_remove("KIO_DEBUG_CORPUS_WARNING_SCOPE")
            .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
            .env("KIO_DEBUG_PACKAGE_CHECK_CACHE", "1")
            .env(
                "KIO_DEBUG_FRONTEND_TIMING",
                if request.timing { "1" } else { "0" },
            );
        if request.operational_only {
            cmd.env("KIO_DEBUG_CORPUS_WARNING_SCOPE", "operational-only");
        }
        let path = self.root.with_extension("jsonl");
        if !request.plain {
            if path.try_exists()? {
                fs::remove_file(&path)?;
            }
            cmd.env("KIO_DEBUG_CORPUS_WARNING_REPORT", &path);
        }
        let out = cmd.output()?;
        let stdout = String::from_utf8(out.stdout)?.replace("\r\n", "\n");
        let trace = String::from_utf8(out.stderr)?.replace("\r\n", "\n");
        if out.status.code() != Some(status) {
            return Err(format!(
                "{cmd:?}: expected {status}, got {}\n{stdout}{trace}",
                out.status
            )
            .into());
        }
        let mut events = Vec::new();
        let mut metrics = String::new();
        let mut stderr = String::new();
        for line in trace.split_inclusive('\n') {
            if let Some(item) = line.strip_prefix("package-check-cache ") {
                events.push(item);
            } else if line.starts_with("frontend-") {
                metrics.push_str(line);
            } else {
                stderr.push_str(line);
            }
        }
        let matched = match event {
            "" => true,
            DISABLED => events.is_empty(),
            _ => events.iter().any(|observed| observed.starts_with(event)),
        };
        if !matched || request.forbid_refresh && events.iter().any(|ev| ev.starts_with(REFRESH)) {
            return Err(format!(
                "{args:?}: expected cache event {event:?}, forbid refresh = {}\n{trace}",
                request.forbid_refresh
            )
            .into());
        }
        let record = if request.plain {
            Value::Null
        } else {
            let data = read(path)?;
            if data.lines().count() != 1 {
                return Err("expected one warning record".into());
            }
            let mut record: Value = serde_json::from_str(&data)?;
            let args_seen = record
                .as_object_mut()
                .and_then(|map| map.remove("arguments"));
            if args_seen != Some(json!(args))
                || record["package"] != "app"
                || Path::new(record["root"].as_str().ok_or("missing package root")?)
                    .canonicalize()?
                    != self.root.canonicalize()?
            {
                return Err(format!("unexpected warning request {args:?}: {record}").into());
            }
            let mut operational = record["operational"].clone();
            operational
                .as_object_mut()
                .ok_or("missing operational inventory")?
                .retain(|_, v| {
                    !(v.is_null() || v == false || v.as_array().is_some_and(Vec::is_empty))
                });
            let wanted = if request.write_failure {
                json!({"cache_write":[{"package":"app"}]})
            } else {
                json!({})
            };
            if operational != wanted {
                return Err(
                    format!("{args:?}: unexpected operational inventory {operational}").into(),
                );
            }
            record
        };
        Ok((
            Report {
                stdout,
                stderr,
                record,
            },
            metrics,
        ))
    }

    fn plain(&self, args: &[&str], code: i32, event: &str) -> Result<Report> {
        Ok(self
            .run(
                args,
                code,
                event,
                Request {
                    plain: true,
                    ..Default::default()
                },
            )?
            .0)
    }

    fn check(&self, args: &[&str], code: i32, event: &str) -> Result<Report> {
        Ok(self.run(args, code, event, Request::default())?.0)
    }

    fn scoped(&self, args: &[&str], code: i32, event: &str) -> Result<Report> {
        Ok(self
            .run(
                args,
                code,
                event,
                Request {
                    operational_only: true,
                    ..Default::default()
                },
            )?
            .0)
    }

    fn compare(&self, wanted: &[Value], first: &str) -> Result<Report> {
        let code = if wanted.is_empty() { 0 } else { 90 };
        let cold = self.check(&["check", "--no-cache"], code, DISABLED)?;
        let cached = self.check(&["check"], code, first)?;
        let warm = self.check(&["check"], code, HIT)?;
        if cold != cached || cached != warm || warm.warnings()? != wanted {
            return Err(format!("cache changed the report or source inventory, wanted {wanted:?}\n{cold:?}\n{cached:?}\n{warm:?}").into());
        }
        let ordinary = self.plain(&["check"], 0, HIT)?;
        let strict = self.plain(&["check", "--deny-warnings"], code, HIT)?;
        if ordinary.messages() != warm.messages() || strict.messages() != warm.messages() {
            return Err("warning policy changed the human diagnostics".into());
        }
        Ok(warm)
    }

    fn selector(&self, baseline: &Report, event: &str, forced: u8, metric: &str) -> Result {
        let code = if baseline.warnings()?.is_empty() {
            0
        } else {
            90
        };
        let (checked, metrics) = self.run(
            &["check", "api"],
            code,
            event,
            Request {
                timing: true,
                ..Default::default()
            },
        )?;
        if &checked != baseline
            || !metrics
                .lines()
                .any(|l| l.contains(&format!("forced_modules={forced} ")) && l.contains(metric))
        {
            return Err(format!(
                "unexpected typed selector behavior for {metric}\n{metrics}\n{checked:?}"
            )
            .into());
        }
        Ok(())
    }

    fn location(&self, file: &str, spelling: &str, after: &str) -> Result<Value> {
        let text = fs::read_to_string(self.root.join(file))?;
        let prefix = text.find(after).ok_or("missing location prefix")? + after.len();
        let start = prefix + text[prefix..].find(spelling).ok_or("missing source text")?;
        let before = &text[..start];
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        Ok(
            json!({"path":Path::new(file),"span":{"start":start,"end":start+spelling.len()},
          "line":before.matches('\n').count()+1,"column":column}),
        )
    }

    fn binding(&self, file: &str, name: &str) -> Result<Value> {
        let mut record = self.location(file, name, "")?;
        record["documentation_link"] = Value::Null;
        record["kind"] = json!("LocalBinding");
        record["declaration"] = Value::Null;
        record["message"] = json!(format!("unused binding `{name}`"));
        record["hint"] = json!(format!("Prefix `{name}` with `_`"));
        Ok(record)
    }
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "bin") {
            files.push(path);
        }
    }
    Ok(files)
}

fn only(files: Vec<PathBuf>) -> Result<PathBuf> {
    if files.len() != 1 {
        return Err(format!("expected one cache entry, found {files:?}").into());
    }
    Ok(files.into_iter().next().unwrap())
}

fn partial_entry(cache: &Path, except: Option<&Path>) -> Result<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(cache)? {
        let path = entry?.path();
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("warnings-")
        {
            files.extend(
                entries(&path)?
                    .into_iter()
                    .filter(|p| Some(p.as_path()) != except),
            );
        }
    }
    only(files)
}

fn payload(path: &Path) -> Result<(String, Vec<u8>)> {
    let data = fs::read(path)?;
    let pos = data
        .iter()
        .position(|&v| v == b'\n')
        .ok_or("missing cache header")?;
    if pos + 1 >= data.len() {
        return Err("empty cache body".into());
    }
    Ok((
        String::from_utf8(data[..pos].to_vec())?,
        data[pos + 1..].to_vec(),
    ))
}

fn header_change(entry: &Path, key: &str, replacement: &str, truncate: bool) -> Result {
    let (header, body) = payload(entry)?;
    let field = crate::unique(&header, &format!(" {key}=([^ ]+)"))?;
    if truncate && (field[1].len() != 64 || !field[1].bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err("unexpected body digest".into());
    }
    let header = crate::once(&header, &field[0], &format!(" {key}={replacement}"))?;
    let mut bytes = format!("{header}\n").into_bytes();
    if !truncate {
        bytes.extend(body);
    }
    fs::write(entry, bytes)?;
    Ok(())
}

fn app_source(used: bool, shifted: bool) -> String {
    let note = if shifted { "  // café\n    " } else { "  " };
    let result = if used { "kept" } else { "()" };
    format!(
        "mod api;\nimport lib/provider {{ fn effect }};\npub fn run() -> . {{\n{note}let kept = effect();\n  {result}\n}}\n"
    )
}

fn cache_reuse(work: &Path, full: &Path, prime: &Path) -> Result {
    let app = App::new(full, work.join("app"), &app_source(false, false))?;
    let manifest = app.root.join("app.pkg.kio");
    let api = app.root.join(API);
    let provider = work.join("provider");
    fs::create_dir(&provider)?;
    fs::create_dir(provider.join("src"))?;
    fs::write(provider.join("provider.pkg.kio"), "pkg provider;\n")?;
    let module = provider.join("src/provider.kio");
    fs::write(&module, "mod provider;\npub fn effect() -> . { () }\n")?;
    fs::write(
        app.root.join("lib.dep.kio"),
        "dep lib;\nsource { path \"../provider/provider.pkg.kio\" }\n",
    )?;
    app.plain(&["dep", "fetch"], 0, "")?;
    let wanted = [app.binding(API, "kept")?];
    let baseline = app.compare(&wanted, WRITE)?;
    let entry = only(entries(&app.cache())?)?;
    let (_, warning_body) = payload(&entry)?;

    // A selector needs typed output even when the warning vector is cached.
    // Exercise loss of each cache independently, then a typed hit with no facts.
    app.selector(&baseline, MISS, 0, "package_check_skipped=0 ")?;
    fs::remove_file(&entry)?;
    app.selector(&baseline, WRITE, 0, "typed_hits=2 ")?;
    let typed = entries(&app.root.join("out/cache/typed"))?;
    if typed.is_empty() {
        return Err("missing typed entries".into());
    }
    for entry in typed {
        fs::remove_file(entry)?;
    }
    app.selector(&baseline, "", 2, "typed_misses=2 ")?;
    fs::remove_file(&entry)?;
    app.selector(&baseline, WRITE, 2, "typed_hits=2 ")?;

    fs::write(&api, app_source(true, false))?;
    let clean = app.compare(&[], MISS)?;
    app.selector(&clean, MISS, 0, "package_check_skipped=0 ")?;
    let (header, empty_body) = payload(&entry)?;
    if warning_body == empty_body {
        return Err("distinguishable warnings have identical payloads".into());
    }
    let mut stale = format!("{header}\n").into_bytes();
    stale.extend(warning_body);
    fs::write(&entry, stale)?;
    app.compare(&[], MISS)?;

    fs::write(&api, app_source(false, false))?;
    app.compare(&wanted, MISS)?;
    fs::write(&api, app_source(false, true))?;
    let moved = app.binding(API, "kept")?;
    for key in ["span", "line", "column"] {
        if moved[key] == wanted[0][key] {
            return Err(format!("offset control did not change {key}").into());
        }
    }
    app.compare(std::slice::from_ref(&moved), MISS)?;
    fs::write(
        &module,
        "mod provider;\npub fn effect() -> . { let unused = (); () }\n",
    )?;
    app.compare(std::slice::from_ref(&moved), HIT)?;
    fs::copy(&module, app.root.join("deps/orig/lib/provider.kio"))?;
    app.compare(std::slice::from_ref(&moved), HIT)?;
    app.plain(&["dep", "fetch"], 0, "")?;
    let wanted = [
        app.binding("deps/remapped/lib/provider.kio", "unused")?,
        moved,
    ];
    app.compare(&wanted, MISS)?;

    let old_header = payload(&entry)?.0;
    let changed = format!("{MANIFEST}// New manifest bytes.\n");
    fs::write(&manifest, &changed)?;
    app.compare(&wanted, MISS)?;
    let saved = fs::read(&entry)?;
    if payload(&entry)?.0 == old_header {
        return Err("manifest edit retained the cache key".into());
    }
    fs::write(&manifest, MANIFEST.replace("\"out/cache\"", "()"))?;
    app.check(&["check"], 90, DISABLED)?;
    if fs::read(&entry)? != saved {
        return Err("cache-disabled manifest rewrote the entry".into());
    }
    fs::write(&manifest, changed)?;
    for field in ["compiler_cache_id", "pipeline"] {
        header_change(&entry, field, "different", false)?;
        app.compare(&wanted, MISS)?;
    }
    App {
        compiler: prime,
        root: app.root.clone(),
    }
    .compare(&wanted, WRITE)?;
    if entries(&app.cache())?.len() != 2 {
        return Err("expected separate phase entries".into());
    }
    app.compare(&wanted, HIT)?;

    // A fresh error must neither consume nor overwrite the successful record.
    fs::write(
        &api,
        app_source(false, false) + "pub fn wrong() -> . { unknown }\n",
    )?;
    let saved = fs::read(&entry)?;
    let cold = app.plain(&["check", "--no-cache", "--deny-warnings"], 13, DISABLED)?;
    let fresh = app.plain(&["check", "--deny-warnings"], 13, "")?;
    if fresh != cold || fs::read(entry)? != saved {
        return Err("failed check consumed a success entry".into());
    }
    Ok(())
}

fn documentation(app: &App) -> Result {
    let provider = "src/api/lib.kio";
    let original = "mod api/lib;\npub(api) fn hidden() -> . { () }\n";
    fs::create_dir(app.root.join("src/api"))?;
    fs::write(app.root.join(provider), original)?;
    let source = "mod api;\nimport api/lib { fn hidden as renamed }\n\n/// Café [`renamed`], again [`renamed`].\npub fn guide() -> . { () }\n";
    let expected = |decl_note: &Value, import_note: &Value| -> Result<[Value; 2]> {
        let mut decl = app.location(provider, "hidden", "")?;
        decl["documentation_link"] = decl_note.clone();
        decl["kind"] = json!("UnusedScopedDeclaration");
        decl["declaration"] = json!("hidden");
        decl["message"] = json!("scoped-public function `hidden` is unused by package code");
        decl["hint"] = Value::Null;
        let mut import = app.location(API, "fn hidden as renamed", "")?;
        import["documentation_link"] = import_note.clone();
        import["kind"] = json!("UnusedImport");
        import["declaration"] = Value::Null;
        import["message"] = json!("unused import");
        import["hint"] = json!("If you remove this import, update any documentation that uses it");
        Ok([decl, import])
    };
    let client = app.root.join(API);
    for (text, first) in [
        (source.to_owned(), WRITE),
        (source.replace("/// Café", "/// Further café"), MISS),
    ] {
        fs::write(&client, text)?;
        let note = app.location(API, "renamed", "///")?;
        let wanted = expected(&note, &note)?;
        let result = app.compare(&wanted, first)?;
        let location = format!(
            "documentation links here at {API}:{}:{}",
            note["line"], note["column"]
        );
        if result.stderr.matches(&location).count() != 2 {
            return Err("expected both links to the first documentation reference".into());
        }
        for (args, warnings) in [
            (
                vec![
                    "check",
                    "--ignore-warning",
                    "unused-private-declaration",
                    "--ignore-warning",
                    "unused-scoped-declaration",
                ],
                &wanted[1..],
            ),
            (
                vec!["check", "--ignore-warning", "unused-import"],
                &wanted[..1],
            ),
        ] {
            for (extra, event) in [(Some("--no-cache"), DISABLED), (None, HIT)] {
                let mut args = args.clone();
                args.extend(extra);
                let subset = app.scoped(&args, 90, event)?;
                if subset.warnings()? != warnings || subset.stderr.matches(&location).count() != 1 {
                    return Err(
                        format!("{args:?}: filtered report lost its documentation link").into(),
                    );
                }
            }
        }
    }
    let note = app.location(API, "renamed", "///")?;
    fs::write(
        app.root.join(provider),
        format!("{original}/// See [`hidden`].\npub fn help() -> . {{ () }}\n"),
    )?;
    let first = app.location(provider, "hidden", "///")?;
    app.compare(&expected(&first, &note)?, MISS)?;
    fs::write(app.root.join(provider), original)?;
    fs::write(
        &client,
        source.replace("/// Café [`renamed`], again [`renamed`].", "/// Café."),
    )?;
    app.compare(&expected(&Value::Null, &Value::Null)?, MISS)?;
    fs::write(&client, source.replace("{ () }", "{ renamed() }"))?;
    app.compare(&[], MISS)?;
    Ok(())
}

fn policy(app: &App) -> Result {
    let wanted = [app.binding(API, "kept")?];
    let check = |args: &[&str], code, event, visible: &[&str], write_failure| -> Result {
        let (report, _) = app.run(
            args,
            code,
            event,
            Request {
                write_failure,
                ..Default::default()
            },
        )?;
        let codes = fancy_regex::Regex::new(r"warning\[([^\]]+)\]:")?
            .captures_iter(report.stderr.as_str())
            .map(|cap| Ok(cap?[1].to_owned()))
            .collect::<Result<Vec<_>>>()?;
        if codes != visible || report.warnings()? != wanted {
            return Err(format!(
                "{args:?}: unexpected visible or raw warnings {codes:?}\n{report:?}"
            )
            .into());
        }
        Ok(())
    };
    check(
        &[SKIP_BINDING, &["--no-cache"]].concat(),
        0,
        DISABLED,
        &[],
        false,
    )?;
    check(SKIP_BINDING, 0, WRITE, &[], false)?;
    check(SKIP_BINDING, 0, HIT, &[], false)?;
    check(&["check"], 90, HIT, &["unused-binding"], false)?;
    // Block cache publication independently of platform permissions.
    let cache = app.cache();
    fs::remove_file(only(entries(&cache)?)?)?;
    fs::remove_dir(&cache)?;
    fs::write(cache, "blocks cache publication")?;
    check(SKIP_BINDING, 90, "", &["cache-write-failed"], true)?;
    check(
        &["check", "--ignore-warning", "cache-write-failed"],
        90,
        "",
        &["unused-binding"],
        true,
    )?;
    check(
        &[SKIP_BINDING, &["--ignore-warning", "cache-write-failed"]].concat(),
        0,
        "",
        &[],
        true,
    )
}

fn requested_cache(app: &App) -> Result {
    let wanted = [app.binding(API, "kept")?];
    app.plain(SKIP_BINDING, 0, WRITE)?;
    let cache = app.cache();
    let subset = partial_entry(&cache, None)?;
    let valid = fs::read(&subset)?;
    // A valid checksum over an incomplete Postcard payload cannot establish
    // that the package checked. Use the BLAKE3 digest of the empty body.
    header_change(
        &subset,
        "body",
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        true,
    )?;
    let fresh = |args: &[&str]| -> Result<Report> {
        Ok(app
            .run(
                args,
                90,
                WRITE,
                Request {
                    forbid_refresh: true,
                    ..Default::default()
                },
            )?
            .0)
    };
    let clean = fresh(&["check"])?;
    if clean.warnings()? != wanted {
        return Err("invalid partial receipt blocked fresh collection".into());
    }
    let full = only(entries(&cache)?)?;
    fs::remove_file(&full)?;
    fs::write(&subset, valid)?;
    if fresh(&["check", "api"])? != clean {
        return Err("selector under a partial receipt changed the result".into());
    }
    fs::remove_file(&full)?;
    for (args, status, expected, event, scoped) in [
        (SKIP_BINDING, 0, &[][..], HIT, true),
        (SKIP_BINDING, 0, &wanted[..], REFRESH, false),
        (&["check"][..], 90, &wanted[..], HIT, false),
        (SKIP_BINDING, 0, &[][..], HIT, true),
    ] {
        let (report, _) = app.run(
            args,
            status,
            event,
            Request {
                operational_only: scoped,
                ..Default::default()
            },
        )?;
        if report.warnings()? != expected
            || report.stderr.contains("warning[unused-binding]") != (status == 90)
        {
            return Err(format!("wrong visible or raw warning selection {report:?}").into());
        }
    }
    fs::copy(&subset, &full)?;
    if app.check(SKIP_BINDING, 0, REFRESH)?.warnings()? != wanted {
        return Err("full key admitted a subset".into());
    }
    // The next request depends solely on a receipt that is itself a refresh.
    fs::remove_file(&full)?;
    let middle = app.scoped(&["check", "--ignore-warning", "unused-import"], 90, REFRESH)?;
    if middle.warnings()? != wanted {
        return Err("middle receipt lost its requested warning".into());
    }
    fs::remove_file(subset)?;
    let entry = partial_entry(&cache, None)?;
    let args = [
        SKIP_BINDING,
        &["--ignore-warning", "unused-private-declaration"],
    ]
    .concat();
    let cold = app.scoped(&[args.as_slice(), &["--no-cache"]].concat(), 0, DISABLED)?;
    let valid = fs::read(&entry)?;
    header_change(&entry, "source", "different", false)?;
    let (recovered, _) = app.run(
        &args,
        0,
        WRITE,
        Request {
            operational_only: true,
            forbid_refresh: true,
            ..Default::default()
        },
    )?;
    if recovered != cold {
        return Err("a stale middle receipt changed the result".into());
    }
    fs::remove_file(partial_entry(&cache, Some(&entry))?)?;
    fs::write(entry, valid)?;
    let last = app.scoped(&args, 0, REFRESH)?;
    if last != cold || !last.warnings()?.is_empty() {
        return Err("a chained refresh replayed the middle vector".into());
    }
    Ok(())
}

fn full_to_subset(app: &App) -> Result {
    let full = app.check(&["check"], 90, WRITE)?;
    let all = full.warnings()?;
    if all.len() != 3 {
        return Err(format!("expected mixed source warnings: {all:?}").into());
    }
    for (ignored, wanted) in [
        (
            "unused-private-declaration",
            vec![app.binding(API, "first")?, app.binding(API, "second")?],
        ),
        (
            "unused-binding",
            all.iter()
                .filter(|v| v["kind"] == "UnusedPrivateDeclaration")
                .cloned()
                .collect(),
        ),
    ] {
        let args = ["check", "--ignore-warning", ignored];
        let cold = app.scoped(&[&args[..], &["--no-cache"]].concat(), 90, "")?;
        let hit = app.scoped(&args, 90, HIT)?;
        if wanted.is_empty()
            || cold.warnings()? != wanted
            || hit.warnings()? != wanted
            || cold.stderr != hit.stderr
        {
            return Err(format!(
                "replay changed ordered diagnostics for {ignored}: {cold:?} {hit:?}"
            )
            .into());
        }
    }
    header_change(&only(entries(&app.cache())?)?, "body", "different", false)?;
    let recovered = app.scoped(&["check", "--ignore-warning", "unused-import"], 90, WRITE)?;
    if recovered.warnings()? != all {
        return Err("invalid full entry displaced fresh analysis".into());
    }
    Ok(())
}

pub(super) fn check(work: &Path) -> Result {
    let get = |key| {
        env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let (full, prime) = match (get("KIO"), get("KIO_PRIME")) {
        (None, None) => return Ok(()),
        (Some(full), Some(prime)) => (full.canonicalize()?, prime.canonicalize()?),
        _ => return Err("set both KIO and KIO_PRIME to check warning replay".into()),
    };
    cache_reuse(work, &full, &prime)?;
    for (label, compiler) in [("full", full), ("prime", prime)] {
        let new = |suffix: &str, api: &str| {
            App::new(&compiler, work.join(format!("{label}{suffix}")), api)
        };
        documentation(&new("-links", "")?)?;
        policy(&new("", KEPT)?)?;
        requested_cache(&new("-requests", KEPT)?)?;
        full_to_subset(&new(
            "-reuse",
            "mod api; host fn effect() -> .; fn spare(x: .) -> . { x }\npub fn run() -> . { let first = effect(); let second = effect(); () }\n",
        )?)?;
    }
    println!(
        "package warnings: cold and warm raw inventories, suppression, locations and exit policy agree"
    );
    Ok(())
}
