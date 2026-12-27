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

// Lean reads decimal naturals. Preserve the exact spelling of numbered
// names and reject host integer syntax such as Go and Java octal literals.
pub(super) fn decimal(token: &str) -> Result<usize> {
    let value = token.parse::<usize>()?;
    require(
        token == value.to_string(),
        format!("expected decimal index, found {token:?}"),
    )?;
    Ok(value)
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
    fs::create_dir(path.join("src"))?;
    fs::write(path.join("src/api.kio"), source)?;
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
            "java/src/main/java/probe/Probe.java",
            "java/src/main/java/probe/KioRuntime.java",
            "haskell/probe.cabal",
            "haskell/Probe.hs",
            "haskell/Probe/Interface.hs",
            "haskell/Probe/Internal/Core.hs",
            "haskell/Probe/Internal/Types.hs",
            "haskell/Probe/Modules/Api.hs",
            "go/go.mod",
            "go/pkg.go",
            "swift/Package.swift",
            "swift/Sources/Probe/API.swift",
            "swift/Sources/Probe/HostRequirements.swift",
            "swift/Sources/Probe/Values.swift",
            "swift/Sources/Probe/Implementation.swift",
            "swift/Sources/Probe/KioRuntime.swift",
            "rust/Cargo.toml",
            "rust/src/lib.rs",
            "rust-shared/Cargo.toml",
            "rust-shared/src/lib.rs",
        ] {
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
    pub swift_api: &'a str,
    pub swift: &'a str,
    pub api: &'a str,
    pub core: &'a str,
}

// Follow the public Swift call into the instance. Checking the two bodies
// independently would miss a redirected method or reordered value arguments.
pub(super) fn swift_call<'a>(
    api: &str,
    instance: &'a str,
    name: &str,
    formals: &str,
    params: &str,
    ret: &str,
) -> Result<&'a str> {
    let method = format!("__kio_call__kio_mod_api_{name}");
    let mut arguments = params
        .split(", ")
        .map(|param| {
            param
                .strip_prefix("_ ")
                .and_then(|binding| binding.split_once(": "))
                .map(|(arg, _)| arg.to_owned())
                .ok_or("swift parameter")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut inputs = params.to_owned();
    for ty in formals.split(", ") {
        arguments.push(format!("{ty}.self"));
        inputs.push_str(&format!(", _: {ty}.Type"));
    }
    construction(
        api,
        "swift forwarding",
        &[&[
            &format!("public func {name}<{formals}>({params}) -> {ret} {{"),
            &format!(
                "return self.__kio_instance.{method}({})",
                arguments.join(", ")
            ),
            "}",
        ]],
    )?;
    let signature = format!("func {method}<{formals}>({inputs}) -> {ret}");
    let [call] = one(
        instance,
        &format!(r"^\t{} \{{\n\t\t(.*)\n\t\}}$", escape(&signature)),
    )?;
    Ok(call)
}

fn haskell<'a>(files: &'a Files, names: &[String]) -> Result<(&'a str, &'a str)> {
    let cabal = files.get("haskell/probe.cabal");
    let [public] = one(cabal, r"^  exposed-modules: (.+)$")?;
    let [private] = one(cabal, r"^  other-modules: (.+)$")?;
    let public = public.split(", ").collect::<BTreeSet<_>>();
    let private = private.split(", ").collect::<BTreeSet<_>>();
    require(
        public.is_disjoint(&private)
            && ["Probe", "Probe.Interface", "Probe.Modules.Api"]
                .iter()
                .all(|m| public.contains(m))
            && ["Probe.Internal.Core", "Probe.Internal.Types"]
                .iter()
                .all(|m| private.contains(m)),
        "haskell exposure",
    )?;
    construction(
        files.get("haskell/Probe/Interface.hs"),
        "haskell interface",
        &[
            &["module Probe.Interface (Package, HostTypes, Product, Sum) where"],
            &[
                "import qualified Probe.Internal.Core as Core",
                "type Package h m = Core.Package h m",
                "type HostTypes h = (() :: Probe.KioStandardDataKind.Constraint)",
            ],
        ],
    )?;
    construction(
        files.get("haskell/Probe.hs"),
        "haskell create",
        &[
            &[
                "module Probe (Package, HostTypes, create) where",
                "import qualified Probe.Internal.Core as Core",
                "import Probe.Interface (Package, HostTypes)",
            ],
            &[
                "create :: (Monad m) => h -> Package h m",
                "create _ = Core.createProbe Core.ProbeHost {  }",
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
    construction(
        api,
        "haskell api imports",
        &[&[
            "import qualified Probe.Interface as Root",
            "import qualified Probe.Internal.Core as Core",
        ]],
    )?;
    let core = files.get("haskell/Probe/Internal/Core.hs");
    let [listing] = one(
        core,
        r"^module Probe\.Internal\.Core\n((?:  .*\n)+?)  \) where$",
    )?;
    one::<0>(listing, r"^  [,(] createProbe$")?;
    construction(
        core,
        "haskell package",
        &[&[
            "createProbe :: forall h m. (ProbeHostTypes h, Monad m) => ProbeHost h m -> Package h m",
            "createProbe h = Package { pkgHost = h }",
        ]],
    )?;
    // The probes require no host operations. The private instance supplies
    // createProbe's constraint and the imported equations force all inputs,
    // including the ones a projection does not return.
    construction(
        core,
        "haskell runtime import",
        &[&["import Probe.Internal.Types"]],
    )?;
    let types = files.get("haskell/Probe/Internal/Types.hs");
    construction(
        types,
        "haskell host instance",
        &[
            &["module Probe.Internal.Types where"],
            &["class ProbeHostTypes (h :: Probe.KioStandardDataKind.Type) where"],
            &["instance ProbeHostTypes h where"],
        ],
    )?;
    construction(
        types,
        "haskell demand",
        &[&[
            "kioBind :: forall a m b. Monad m => m a -> (a -> m b) -> m b",
            "kioBind = (>>=)",
            "kioEval :: forall a m b. Monad m => a -> (a -> m b) -> m b",
            r"kioEval value next = pure () >>= \() -> seq @a value (next value)",
            "kioPure :: forall a m. Monad m => a -> m a",
            "kioPure value = kioEval @a value (pure @m @a)",
        ]],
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
    require(
        !pom.contains("<sourceDirectory>") && !pom.contains("<compileSourceRoot>"),
        "java sources",
    )?;
    require(
        one(pom, r"<include>([^<]+)</include>")? == ["**/*.class"]
            && one(pom, r"<addDefaultExcludes>([^<]+)</addDefaultExcludes>")? == ["false"],
        "java classes",
    )?;
    let source = files.get("java/src/main/java/probe/Probe.java");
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
    let java = java_ir(
        w,
        source,
        files.get("java/src/main/java/probe/KioRuntime.java"),
    )?;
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
    let [list] = one(manifest, r#"\.target\(name: "Probe", sources: (\[.*\])\)"#)?;
    let sources: Vec<String> = serde_json::from_str(list)?;
    require(sources.len() == 5, "swift source")?;
    for file in [
        "API.swift",
        "HostRequirements.swift",
        "Values.swift",
        "Implementation.swift",
        "KioRuntime.swift",
    ] {
        require(
            sources.iter().filter(|s| *s == file).count() == 1,
            "swift source",
        )?;
    }
    let swift_api = files.get("swift/Sources/Probe/API.swift");
    let swift = files.get("swift/Sources/Probe/Implementation.swift");
    one::<0>(swift_api, r"^\s*public let api: Api$")?;
    methods(swift_api, r"^\t\tpublic func (\w+)", names, "swift")?;
    construction(
        swift_api,
        "swift package",
        &[
            &[
                "public func create<H: ProbeHost>(host: H) -> Package<H> {",
                "return Package<H>(__KioInstance(host: host))",
                "}",
            ],
            &[
                "init(_ instance: __KioInstance<H>) {",
                "self.__kio_instance = instance",
                "self.api = Api(instance)",
                "}",
            ],
            &[
                "public final class Api {",
                "private let __kio_instance: __KioInstance<H>",
                "init(_ instance: __KioInstance<H>) {",
                "self.__kio_instance = instance",
                "}",
            ],
        ],
    )?;
    construction(
        swift,
        "swift instance",
        &[&[
            "final class __KioInstance<H: ProbeHost> {",
            "let __kio_host: H",
            "init(host: H) {",
            "self.__kio_host = host",
            "}",
        ]],
    )?;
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
        swift_api,
        swift,
        api,
        core,
    })
}
