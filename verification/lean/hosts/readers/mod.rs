//! Read real, independent host packages. Each check follows a published
//! entry point through its type and value adapters to the selected body.
use super::*;
use crate::once;
use fancy_regex::{Regex, escape};

mod adapters;
mod node;
mod stages;
mod wire;
pub(super) use stages::check_java_stages;

pub(super) use adapters::*;
pub(super) use node::{Node, node_factory};
pub(super) use wire::{Plan, Serialized, array, java_ir, number};

pub(super) fn require(ok: bool, why: impl Into<String>) -> Result {
    if ok { Ok(()) } else { Err(why.into().into()) }
}

// The projection and dispatch controls re-read the same declarations with
// one statement changed. Reuse the compiled patterns across those reads.
// Every result, including duplicate detection, comes from the current text.
fn reader_pattern(pattern: &str) -> Result<std::rc::Rc<Regex>> {
    use std::{cell::RefCell, rc::Rc};
    thread_local! {
        static PATTERNS: RefCell<BTreeMap<String,Rc<Regex>>> = const { RefCell::new(BTreeMap::new()) };
    }
    PATTERNS.with(|patterns| {
        let mut patterns = patterns.borrow_mut();
        if let Some(regex) = patterns.get(pattern) {
            return Ok(Rc::clone(regex));
        }
        let regex = Rc::new(Regex::new(&format!("(?m){pattern}"))?);
        patterns.insert(pattern.to_owned(), Rc::clone(&regex));
        Ok(regex)
    })
}

pub(super) fn one<'a, const N: usize>(source: &'a str, pattern: &str) -> Result<[&'a str; N]> {
    let m = crate::unique_match(source, reader_pattern(pattern)?.as_ref())?;
    require(
        m.len() == N + 1,
        format!("unexpected group count in {pattern}"),
    )?;
    Ok(std::array::from_fn(|i| {
        m.get(i + 1).expect("mandatory capture").as_str()
    }))
}

pub(super) fn groups<'a, const N: usize>(
    source: &'a str,
    pattern: &str,
) -> Result<Vec<[&'a str; N]>> {
    reader_pattern(pattern)?
        .captures_iter(source)
        .map(|m| {
            let m = m?;
            require(
                m.len() == N + 1,
                format!("unexpected group count in {pattern}"),
            )?;
            Ok(std::array::from_fn(|i| {
                m.get(i + 1).expect("mandatory capture").as_str()
            }))
        })
        .collect()
}

fn same_names<'a>(
    seen: impl IntoIterator<Item = &'a str>,
    expected: &[String],
    label: &str,
) -> Result {
    let mut seen = seen.into_iter().collect::<Vec<_>>();
    seen.sort_unstable();
    let mut expected = expected.iter().map(String::as_str).collect::<Vec<_>>();
    expected.sort_unstable();
    require(seen == expected, label)
}

fn methods(text: &str, pattern: &str, names: &[String], host: &str) -> Result {
    same_names(
        groups(text, pattern)?.into_iter().map(|[name]| name),
        names,
        &format!("{host} methods"),
    )
}

// Check complete runs of statements. Looking for individual lines would
// accept an intervening assignment which redirects a public entry point.
fn construction(source: &str, label: &str, blocks: &[&[&str]]) -> Result {
    let lines = source
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    for block in blocks {
        require(
            lines.windows(block.len()).filter(|w| w == block).count() == 1,
            label,
        )?;
    }
    Ok(())
}

pub(super) fn readers<'a>(hosts: &[String], seen: impl IntoIterator<Item = &'a str>) -> Result {
    let mut names = hosts.to_vec();
    names.push("rust-shared".into());
    same_names(seen, &names, "incomplete or extra host observations")
}

pub(super) fn inventory_controls(hosts: &[String]) -> Result {
    let row = "js\tes2020\tes2020";
    require(
        parse_hosts(&format!("{row}\njs\tes2022\tes2022"))? == ["js"],
        "multiple baselines",
    )?;
    for rows in [
        "",
        &format!("{row}\n{row}"),
        &format!("{row}\njs\tes2020\t-"),
        "\tes2020\t-",
        "js\t\t-",
        "js\tes2020\t",
    ] {
        require(
            parse_hosts(rows).is_err(),
            format!("accepted incorrect baseline inventory {rows:?}"),
        )?;
    }
    let mut observed = hosts.iter().map(String::as_str).collect::<Vec<_>>();
    readers(hosts, observed.iter().copied().chain(["rust-shared"]))?;
    for suffix in [
        &[][..],
        &["rust"],
        &["rust-shared", "rust-shared"],
        &["rust-shared", "unexpected"],
    ] {
        observed.truncate(hosts.len());
        observed.extend(suffix);
        require(
            readers(hosts, observed.iter().copied()).is_err(),
            "invalid reader inventory",
        )?;
    }
    Ok(())
}

pub(super) fn build(path: &Path, bin: &Path, source: &str, hosts: &[String]) -> Result<Files> {
    fs::create_dir(path)?;
    fs::write(path.join("api.kio"), source)?;
    rebuild(path, bin, hosts)
}

pub(super) fn rebuild(path: &Path, bin: &Path, hosts: &[String]) -> Result<Files> {
    for body in [
        targets(hosts),
        r#"target rust { out "out/rust-shared"; thread_safety send_sync; };"#.to_string(),
    ] {
        fs::write(
            path.join("probe.pkg.kio"),
            format!("pkg probe; build {{ {body} }} bridge {{ api; }}\n"),
        )?;
        success(
            Command::new(bin)
                .args(["build", "--no-cache"])
                .current_dir(path),
        )?;
    }
    Files::from_output(&path.join("out"))
}

pub(super) struct Files(BTreeMap<String, String>);

impl Files {
    fn from_output(out: &Path) -> Result<Self> {
        let mut files = BTreeMap::new();
        for file in [
            "js/package.json",
            "js/probe.js",
            "ts/package.json",
            "ts/probe.d.ts",
            "ts/probe.js",
            "python/pyproject.toml",
            "python/src/probe/py.typed",
            "python/src/probe/__init__.py",
            "python/src/probe/__init__.pyi",
            "python/src/probe/_kio_stub_0000.pyi",
            "java/pom.xml",
            "java/probe/Probe.java",
            "java/probe/KioRuntime.java",
            "haskell/probe.cabal",
            "haskell/Probe.hs",
            "haskell/Probe/Internal/Core.hs",
            "haskell/Probe/Modules/Api.hs",
            "go/go.mod",
            "go/pkg.go",
            "swift/Package.swift",
            "swift/pkg.swift",
            "rust/Cargo.toml",
            "rust/src/lib.rs",
            "rust-shared/Cargo.toml",
            "rust-shared/src/lib.rs",
            "swift/ffi.swift",
        ] {
            if file == "swift/ffi.swift" && !out.join(file).exists() {
                continue;
            }
            files.insert(
                file.to_owned(),
                read(out.join(file)).map_err(|e| format!("{file}: {e}"))?,
            );
        }
        Ok(Self(files))
    }

    pub(super) fn get(&self, path: &str) -> &str {
        &self.0[path]
    }

    pub(super) fn challenge<T>(
        &mut self,
        path: &str,
        before: &str,
        after: &str,
        inspect: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<String> {
        let changed = once(self.get(path), before, after)?;
        require(changed != self.get(path), "identical control")?;
        let original = self.0.insert(path.to_owned(), changed).unwrap();
        let tested = inspect(self);
        self.0.insert(path.to_owned(), original);
        match tested {
            Ok(_) => Err(format!("undetected change in {path}: {before:?} -> {after:?}").into()),
            Err(e) => Ok(e.to_string()),
        }
    }
}

pub(super) struct Entries<'a> {
    pub js: Node<'a>,
    pub ts: Node<'a>,
    pub decl: &'a str,
    pub py: Serialized,
    pub stub: &'a str,
    pub source: &'a str,
    pub java: Serialized,
    pub go: &'a str,
    pub rust: [(&'static str, &'a str, bool); 2],
    pub swift: &'a str,
    pub api: &'a str,
    pub core: &'a str,
}

fn haskell<'a>(files: &'a Files, names: &[String]) -> Result<(&'a str, &'a str)> {
    let cabal = files.get("haskell/probe.cabal");
    let [public] = one(cabal, r"^  exposed-modules: (.+)$")?;
    let [private] = one(cabal, r"^  other-modules: (.+)$")?;
    require(
        ["Probe", "Probe.Modules.Api"]
            .iter()
            .all(|&m| public.split(", ").any(|v| v == m))
            && private.split(", ").any(|v| v == "Probe.Internal.Core"),
        "haskell exposure",
    )?;
    construction(
        files.get("haskell/Probe.hs"),
        "haskell create",
        &[
            &[
                "module Probe (Package, HostTypes, create) where",
                "import qualified Probe.Internal.Core as Core",
            ],
            &[
                "create :: (Monad m) => h -> Package h m",
                "create h = Core.createProbe Core.ProbeHost {  }",
            ],
        ],
    )?;
    let api = files.get("haskell/Probe/Modules/Api.hs");
    let [exports] = one(api, r"^module Probe\.Modules\.Api \((.*)\) where$")?;
    same_names(
        exports.split(", "),
        &names
            .iter()
            .map(|n| format!("Probe.Modules.Api.{n}"))
            .collect::<Vec<_>>(),
        "haskell exports",
    )?;
    one::<0>(api, r"^import qualified Probe\.Internal\.Core as Core$")?;
    let core = files.get("haskell/Probe/Internal/Core.hs");
    let [listing] = one(
        core,
        r"^module Probe\.Internal\.Core\n((?:  .*\n)+?)  \) where$",
    )?;
    one::<0>(listing, r"^  [,(] createProbe$")?;
    construction(
        core,
        "haskell package",
        &[&["createProbe h = Package { pkgHost = h }"]],
    )?;
    for f in names {
        one::<0>(listing, &format!("^  [,(] export__api__{f}$"))?;
    }
    Ok((api, core))
}

pub(super) fn entries<'a>(
    w: &Workspace<'_>,
    files: &'a Files,
    names: &[String],
    structural: bool,
) -> Result<Entries<'a>> {
    let (js, _) = node::entry(w, files, "js", names, structural)?;
    let (ts, decl) = node::entry(w, files, "ts", names, structural)?;
    methods(decl, r"^    (\w+):", names, "ts")?;
    let (py, stub) = wire::python_entry(w, files, names)?;
    let pom = files.get("java/pom.xml");
    one::<0>(
        pom,
        r"<sourceDirectory>\$\{project.basedir\}</sourceDirectory>",
    )?;
    require(
        one(pom, r"<include>([^<]+)</include>")? == ["probe/**/*.java"],
        "java sources",
    )?;
    let source = files.get("java/probe/Probe.java");
    for pattern in [
        r"^package probe;$",
        r"^public final class Probe \{$",
        r"^  public final Api api;$",
        r"^  public static final class Api \{$",
    ] {
        one::<0>(source, pattern)?;
    }
    construction(
        source,
        "java namespace",
        &[&[
            "private Probe(KioRuntime.KioObject __exports) {",
            r#"this.api = new Api((KioRuntime.KioObject) __exports.get("api"));"#,
            "}",
        ]],
    )?;
    methods(source, r"^    public .*?\b(\w+)\(", names, "java")?;
    let java = java_ir(w, source, files.get("java/probe/KioRuntime.java"))?;
    same_names(
        java.functions.keys().map(String::as_str),
        names,
        "java definitions",
    )?;

    require(
        one(files.get("go/go.mod"), r"^module (\w+)$")? == ["probe"],
        "go module",
    )?;
    let go = files.get("go/pkg.go");
    one::<0>(go, r"^package probe$")?;
    one::<0>(go, r"^\s*Api\s+Api$")?;
    construction(
        go,
        "go package",
        &[&[
            "func New(host Host) *Package {",
            "pkg := &Package{host: host}",
            "pkg.Api.pkg = pkg",
            "return pkg",
            "}",
        ]],
    )?;
    methods(
        go,
        r"^func \(\w+ \*?Api\) (\w+)",
        &names
            .iter()
            .map(|n| format!("Choose{}", &n[6..]))
            .collect::<Vec<_>>(),
        "go",
    )?;
    let manifest = files.get("swift/Package.swift");
    one::<0>(
        manifest,
        r#"\.library\(name: "Probe", targets: \["Probe"\]\)"#,
    )?;
    let [list] = one(
        manifest,
        r#"\.target\(name: "Probe", path: "\.", sources: (\[.*\])\)"#,
    )?;
    let sources: Vec<String> = serde_json::from_str(list)?;
    require(
        sources.iter().any(|s| s == "pkg.swift")
            && (!structural
                || sources.iter().any(|s| s == "ffi.swift")
                    && files.0.contains_key("swift/ffi.swift")),
        "swift source",
    )?;
    let swift = files.get("swift/pkg.swift");
    one::<0>(swift, r"^\s*public let api: Api$")?;
    construction(
        swift,
        "swift package",
        &[
            &[
                "public func create<H: ProbeHost>(host: H) -> Package<H> {",
                "return Package<H>(host: host)",
                "}",
            ],
            &[
                "init(host: H) {",
                "self.__kio_host = host",
                "self.api = Api()",
                "self.api.__kio_pkg = self",
                "}",
            ],
        ],
    )?;
    methods(swift, r"^\tpublic func (\w+)", names, "swift")?;
    let rust = ["rust", "rust-shared"].map(|target| {
        (
            target,
            files.get(&format!("{target}/src/lib.rs")),
            target == "rust-shared",
        )
    });
    for (target, lib, shared) in rust {
        require(
            one(
                files.get(&format!("{target}/Cargo.toml")),
                r#"^\[lib\]\nname = "probe"\npath = "(.+)"$"#,
            )? == ["src/lib.rs"],
            format!("{target} entry"),
        )?;
        one::<0>(lib, r"^    pub api: crate::exports::Api<__KioHost>,$")?;
        let carrier = if shared {
            "::std::sync::Arc"
        } else {
            "::std::rc::Rc"
        };
        construction(
            lib,
            &format!("{target} create"),
            &[
                &[
                    "pub fn create<__KioHost: host::Host>(host: __KioHost) -> Package<__KioHost> {",
                    &format!("__kio_from_shared({carrier}::new(host))"),
                    "}",
                ],
                &[
                    &format!(
                        "fn __kio_from_shared<__KioHost: host::Host>(host: {carrier}<__KioHost>) -> Package<__KioHost> {{"
                    ),
                    "Package {",
                    "api: crate::exports::Api {",
                    "__host: host.clone(),",
                    "},",
                    "__host: host,",
                    "}",
                    "}",
                ],
            ],
        )?;
        methods(lib, r"^        pub fn (\w+)", names, target)?;
    }
    let (api, core) = haskell(files, names)?;
    Ok(Entries {
        js,
        ts,
        decl,
        py,
        stub,
        source,
        java,
        go,
        rust,
        swift,
        api,
        core,
    })
}
