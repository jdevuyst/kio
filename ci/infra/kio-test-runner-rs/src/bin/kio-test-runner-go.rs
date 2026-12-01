//! `kio-test-runner-go` — pointed at a `kio build go` output directory,
//! compiles the emitted Go package together with a synthesized driver
//! and reports the exit code.
//!
//! The package layout the emitter produces (see `specs/backends/go.md`
//! § Output layout) is a flat Go package directory: `pkg.go`,
//! `host.go`, `shapes.go`, `ffi.go`, `kio_runtime.go` — each declaring
//! the package's namespace as its `package` clause. The runner drops a
//! `go.mod` and a `main` driver beside them in a temp build dir and
//! runs `go build` + the binary.
//!
//! The dependency and import path comes from the artifact's public go.mod.
//! The driver binds each module to its own import alias. The selected
//! protocol is the sole semantic authority: it supplies the exact host types
//! and functions, their native fixtures and bodies, the export driver, and
//! whether the artifact is compiled, constructed, or invoked. The runner
//! never reads emitted source to discover or filter members. It renders the
//! contract as a `StubHost` and links that against the emitted package; any
//! FFI drift therefore fails at `go build`.
//!
//! Ordinary products use the public `Product[T, U]` shape with native
//! host bindings. Contextual record and sum aliases use their public fields,
//! constructors, and case types. The runner derives these names from the
//! protocol without scraping emitted source.
//!
//! Pipeline (the [`TestRunner`] implementation):
//!
//!  1. `host_api` — renders the protocol's exact [`HostApi`] for Go.
//!  2. `execute_artifact` — synthesize the Go `StubHost` + `main`
//!     driver, assemble the build tree's file set (the emitted package
//!     `.go` files + the driver + the `go.mod` wiring), resolve the
//!     binary through the shared content-addressed build cache
//!     ([`go_cache`], a one-level adapter over [`build_cache`]) —
//!     `go build -trimpath` on a miss, a cache hit on a warm run — then
//!     spawn it and capture the exit.
//!
//! The harness supplies `KIO_TEST_RUNNER_BUILD_CACHE_DIR` as the
//! reusable build-artifact cache root; the binary is keyed by `{go
//! identity, build flags, all build-tree source bytes}`. `-trimpath`
//! makes the artifact path-neutral so a populated cache stays valid
//! across worktrees. `KIO_TEST_RUNNER_CACHE_DISABLE=1` uses a fresh temp
//! cache for one invocation.
//!
//! Exits 0 on success, 1 on a `go build` / runtime error; the CLI tier
//! is 2 per `specs/exit-codes.md`. A module call to host `exit(n)`
//! propagates `n` through the spawned process's exit code (clamped to
//! 0..=125 per `specs/exit-codes.md`).

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

#[path = "../shared/artifact_identity.rs"]
mod artifact_identity;
#[path = "../shared/build_cache/mod.rs"]
mod build_cache;
#[path = "../shared/canonical.rs"]
mod canonical;
#[path = "../shared/compiler_failure.rs"]
mod compiler_failure;
#[path = "../shared/compiler_observer.rs"]
mod compiler_observer;
use kio_ci_scheduler as compiler_admission;
#[path = "../go/bin_cache/mod.rs"]
mod go_cache;
#[path = "../shared/host_api.rs"]
mod host_api;
#[path = "../shared/opt_profile.rs"]
mod opt_profile;
#[path = "../shared/path_display.rs"]
mod path_display;
#[path = "../shared/protocol.rs"]
mod protocol;
#[path = "../shared/runner.rs"]
mod runner;
#[path = "../shared/runner_cache_env.rs"]
mod runner_cache_env;

use artifact_identity::ArtifactIdentityArgs;
use canonical::{ArrayOp, CanonicalKind};
use compiler_observer::CompilerObserver;
use go_cache::{GoBuildTree, GoCache, go_identity};
use host_api::{
    AssocType, HostApi, TraitMethod, go_host_member, go_nested_module_selector,
    go_type_handle_selector,
};
use opt_profile::OptProfile;
use protocol::{
    ExportDriver, HostFnBinding, HostFnBodyKind, HostRoleRef, HostTypeBinding, HostTypeFixture,
    HostTypeIdentity, NUMERIC_LITERAL_SAMPLES, NumericLiteralExpected, ProtocolContract,
    ProtocolExecution, RoleFixture, RunnerProtocol, WIDE_CALLABLE_SLOT_COUNT,
};
use runner::{EXIT_RUNTIME_FAILURE, EXIT_USAGE, TestRunner};
use runner_cache_env::RunnerCacheConfig;

const USAGE: &str = "\
Usage: kio-test-runner-go [--protocol <name>] [--profile <name>] <output-dir>

Compile and run the Go package emitted by `kio build go` and report
the exit code.

Arguments:
  <output-dir>      Directory containing the emitted Go package
                    (`pkg.go`, `host.go`, `shapes.go`, `ffi.go`,
                    `kio_runtime.go`) per `specs/backends/go.md`. The
                    runner copies the files into a temp build dir
                    alongside a synthesized driver. Artifact identity
                    is supplied independently by the corpus harness.

Environment:
  KIO_TEST_RUNNER_BUILD_CACHE_DIR
                    Required. Directory where reusable runner-built
                    binaries live. Must persist across invocations for
                    warm-cache benefits, unless
                    KIO_TEST_RUNNER_CACHE_DISABLE=1.

  KIO_TEST_RUNNER_BUILD_CACHE_SIZE
                    Optional. Maximum persistent cache size. Accepts
                    bytes or K/M/G/T suffixes.

  KIO_TEST_RUNNER_COMPILER_WRAPPER
                    Optional Rust compiler cache wrapper. The Go runner
                    ignores it because sccache does not wrap `go`.

  KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER
                    Optional internal debug executable placed outermost
                    around each actual `go build`. The value is one
                    opaque executable, not shell syntax.

  KIO_TEST_RUNNER_CACHE_DISABLE
                    Optional. Set to 1 to disable persistent runner
                    cache behavior and compiler wrappers; the runner
                    uses a fresh temporary cache for the invocation. The
                    debug compiler observer remains active. Empty, unset,
                    or 0 means enabled; any other value is an error.

  KIO_TEST_RUNNER_PROFILE
                    Optional. Optimization profile (`unoptimized`,
                    `default`, `optimized`). Validated for parity with
                    the other runners but a no-op for Go, which has no
                    optimization levels. Defaults to `default`.

Other options:
  --package-name <name>
                    Kio source package name supplied by the corpus harness.
                    Repeat exactly twice for `--protocol coexist`.
  --artifact-namespace <namespace>
                    Effective namespace of the preceding package
                    artifact.
  --protocol <name>
                    Host/Kio interaction protocol to run. Defaults to
                    `empty-main`, the exact empty-host contract. See the
                    runner README for the catalogue.
                    `coexist` takes exactly two <output-dir> arguments
                    and hosts both packages in one driver program.
  --profile <name>
                    Optimization profile: `unoptimized`, `default`, or
                    `optimized`. A no-op for Go (no optimization levels);
                    accepted for cross-runner parity.
  -h, --help        Show this help and exit.
";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    process::exit(run(&args));
}

fn run(args: &[String]) -> i32 {
    let mut positional: Vec<&str> = Vec::new();
    let mut protocol = RunnerProtocol::default();
    let mut protocol_seen = false;
    let mut profile_override: Option<OptProfile> = None;
    let mut profile_seen = false;
    let mut identity_args = ArtifactIdentityArgs::default();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        match identity_args.consume(a, &mut iter) {
            Ok(true) => continue,
            Ok(false) => {}
            Err(e) => {
                eprintln!("error: {e}");
                return EXIT_USAGE;
            }
        }
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return 0;
            }
            "--protocol" => {
                if protocol_seen {
                    eprintln!("error: --protocol specified more than once");
                    return EXIT_USAGE;
                }
                let Some(name) = iter.next() else {
                    eprintln!("error: --protocol requires a value");
                    return EXIT_USAGE;
                };
                protocol = match RunnerProtocol::parse(name) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return EXIT_USAGE;
                    }
                };
                protocol_seen = true;
            }
            s if s.starts_with("--protocol=") => {
                if protocol_seen {
                    eprintln!("error: --protocol specified more than once");
                    return EXIT_USAGE;
                }
                protocol = match RunnerProtocol::parse(&s["--protocol=".len()..]) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return EXIT_USAGE;
                    }
                };
                protocol_seen = true;
            }
            "--profile" => {
                if profile_seen {
                    eprintln!("error: --profile specified more than once");
                    return EXIT_USAGE;
                }
                let Some(name) = iter.next() else {
                    eprintln!("error: --profile requires a value");
                    return EXIT_USAGE;
                };
                profile_override = match OptProfile::parse(name) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        eprintln!("error: {e}");
                        return EXIT_USAGE;
                    }
                };
                profile_seen = true;
            }
            s if s.starts_with("--profile=") => {
                if profile_seen {
                    eprintln!("error: --profile specified more than once");
                    return EXIT_USAGE;
                }
                profile_override = match OptProfile::parse(&s["--profile=".len()..]) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        eprintln!("error: {e}");
                        return EXIT_USAGE;
                    }
                };
                profile_seen = true;
            }
            s if s.starts_with("--") => {
                eprintln!("error: unknown option: {s}");
                return EXIT_USAGE;
            }
            s => positional.push(s),
        }
    }

    // The coexist protocol is the one two-artifact protocol: exactly two
    // positional output dirs; every other protocol takes exactly one.
    let coexist = matches!(
        protocol.contract().execution,
        ProtocolExecution::Invoke(ExportDriver::Coexist)
    );
    let (dir, coexist_second) = match (coexist, positional.as_slice()) {
        (true, [a, b]) => (Path::new(*a), Some(Path::new(*b))),
        (true, _) => {
            eprintln!("error: --protocol coexist takes exactly two <output-dir> arguments");
            return EXIT_USAGE;
        }
        (false, [d]) => (Path::new(*d), None),
        _ => {
            eprintln!("{USAGE}");
            return EXIT_USAGE;
        }
    };
    let expected_packages = if coexist { 2 } else { 1 };
    if let Err(e) = identity_args.resolve("go", expected_packages) {
        eprintln!("error: {e}");
        return EXIT_USAGE;
    }

    let cache_config = match RunnerCacheConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };
    let compiler_observer = match CompilerObserver::from_env() {
        Ok(observer) => observer,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };
    let compiler_admission = match compiler_admission::CompilerAdmission::from_env() {
        Ok(admission) => admission,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };

    // Validate `--profile` / KIO_TEST_RUNNER_PROFILE for parity with the
    // other runners, then discard it: Go has no optimization levels
    // (`go build` takes none), so the profile is a no-op here — the
    // emitted binary and its cache key are profile-independent.
    if let Err(e) = OptProfile::resolve(profile_override) {
        eprintln!("error: {e}");
        return EXIT_USAGE;
    }

    let r = GoRunner {
        cache_config,
        compiler_observer,
        compiler_admission,
        protocol,
    };
    if let Some(second) = coexist_second {
        return match r.run_coexist(dir, second) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("error: executing coexist artifacts: {e}");
                EXIT_RUNTIME_FAILURE
            }
        };
    }
    r.run(dir, protocol)
}

struct GoRunner {
    cache_config: RunnerCacheConfig,
    compiler_observer: CompilerObserver,
    compiler_admission: compiler_admission::CompilerAdmission,
    protocol: RunnerProtocol,
}

impl TestRunner for GoRunner {
    fn host_api(&self) -> HostApi {
        let selection = GoHostBindingSelection::new(self.protocol.contract());
        go_host_api_for_protocol(self.protocol, GENERATED_PACKAGE, &selection)
    }

    fn execute_artifact(
        &self,
        output_dir: &Path,
        host: &HostApi,
        protocol: RunnerProtocol,
    ) -> Result<i32, String> {
        let artifact = GoArtifact::read(output_dir)?;
        let driver = build_driver(host, protocol, &artifact.module, GENERATED_PACKAGE);
        let files = assemble_driver_files(driver, &[("artifact", &artifact)])?;
        self.compile_and_run(files, output_dir)
    }
}

impl GoRunner {
    /// Link two native module paths into one driver and interleave their calls.
    fn run_coexist(&self, dir_a: &Path, dir_b: &Path) -> Result<i32, String> {
        let first = GoArtifact::read(dir_a)?;
        let second = GoArtifact::read(dir_b)?;
        if first.module == second.module {
            return Err(format!(
                "coexist requires distinct Go module paths; both artifacts declare `{}`",
                first.module
            ));
        }
        let driver = build_coexist_driver(&first.module, &second.module);
        let files = assemble_driver_files(driver, &[("first", &first), ("second", &second)])?;
        self.compile_and_run(files, dir_a)
    }

    /// Resolve the assembled build tree through the shared cache and
    /// run the produced binary. Shared by the one-artifact path and the
    /// coexist path; `context_dir` only labels errors.
    fn compile_and_run(
        &self,
        files: Vec<(PathBuf, Vec<u8>)>,
        context_dir: &Path,
    ) -> Result<i32, String> {
        // Resolve the binary through the shared cache. A warm hit skips
        // `go build` entirely; a miss compiles into a staging tempdir and
        // atomic-renames into place.
        //
        // `compiler_wrapper` (typically `sccache`) is deliberately
        // *not* threaded into the `go` invocation: sccache wraps
        // C/C++/rustc-shaped compilers and rejects `go` (it passes `-E`,
        // which `go` doesn't accept). Like the JS runner, the go runner
        // ignores the wrapper. The shared build cache is the runner's
        // acceleration layer here.
        let disabled_cache_temp;
        let (cache_dir, max_bytes, cache_label) = match &self.cache_config {
            RunnerCacheConfig::Persistent {
                cache_dir,
                compiler_wrapper: _,
                max_bytes,
            } => (cache_dir.clone(), *max_bytes, "go build cache"),
            RunnerCacheConfig::Disabled => {
                disabled_cache_temp = tempfile::TempDir::new()
                    .map_err(|e| format!("cannot create disabled-cache tempdir: {e}"))?;
                (
                    disabled_cache_temp.path().to_path_buf(),
                    None,
                    "disabled-cache temp go cache",
                )
            }
        };
        let cache = GoCache::open(
            cache_dir.clone(),
            None,
            self.compiler_observer.clone(),
            max_bytes,
            self.compiler_admission.clone(),
        )
        .map_err(|e| format!("cannot open {cache_label} at {}: {e}", cache_dir.display()))?;

        let go_id = go_identity(&cache_dir).map_err(|e| format!("probing go identity: {e}"))?;
        let tree = GoBuildTree {
            go_identity: go_id,
            go_directive: GO_DIRECTIVE.to_owned(),
            files,
            build_package: "driver".to_owned(),
        };

        let bin_path = cache
            .get_or_compile_bin(&tree)
            .map_err(|e| format!("building Go bin for {}: {e}", context_dir.display()))?;

        let status = Command::new(&bin_path)
            .status()
            .map_err(|e| format!("spawning driver bin {}: {e}", bin_path.display()))?;
        Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
    }
}

/// The host driver's baseline, included in the build cache key.
const GO_DIRECTIVE: &str = "go 1.27";
const GENERATED_PACKAGE: &str = "generated";

struct GoArtifact<'a> {
    dir: &'a Path,
    module: String,
    manifest: Vec<u8>,
}

impl<'a> GoArtifact<'a> {
    fn read(dir: &'a Path) -> Result<Self, String> {
        let path = dir.join("go.mod");
        let manifest = fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        let source = std::str::from_utf8(&manifest)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        let module = source.lines().find_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            match fields.next()? {
                "module" => fields.next(),
                _ => None,
            }
        });
        let module = module
            .filter(|module| {
                module.split('/').all(|segment| {
                    !segment.is_empty()
                        && !segment.starts_with('.')
                        && !segment.ends_with('.')
                        && segment
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b".-_~".contains(&byte))
                })
            })
            .ok_or_else(|| format!("no valid module path in {}", path.display()))?
            .to_owned();
        Ok(Self {
            dir,
            module,
            manifest,
        })
    }
}

/// Pick a requirement for a local replace using Go's module-path major suffix.
fn module_version(module: &str) -> String {
    let major = if module.starts_with("gopkg.in/") {
        module
            .strip_suffix("-unstable")
            .unwrap_or(module)
            .rsplit_once(".v")
            .map(|(_, major)| major)
    } else {
        module
            .rsplit_once("/v")
            .map(|(_, major)| major)
            .filter(|major| *major != "0" && *major != "1")
    };
    match major.filter(|major| !major.is_empty() && major.bytes().all(|b| b.is_ascii_digit())) {
        Some(major) => format!("v{major}.0.0"),
        None => "v0.0.0".to_owned(),
    }
}

fn driver_manifest(artifacts: &[(&str, &GoArtifact<'_>)]) -> String {
    // An import path containing internal restricts callers to its parent tree.
    // The longest parent also satisfies any enclosing internal scopes.
    let parent = artifacts
        .iter()
        .filter_map(|(_, artifact)| {
            artifact.module.strip_suffix("/internal").or_else(|| {
                artifact
                    .module
                    .rsplit_once("/internal/")
                    .map(|(parent, _)| parent)
            })
        })
        .max_by_key(|parent| parent.len());
    let mut driver_module =
        parent.map_or_else(|| "kiodriver".to_owned(), |p| format!("{p}/kiodriver"));
    while artifacts.iter().any(|(_, artifact)| {
        artifact.module == driver_module || artifact.module == format!("{driver_module}/driver")
    }) {
        driver_module.push('_');
    }
    let mut manifest = format!("module {driver_module}\n\n{GO_DIRECTIVE}\n");
    for (stage, artifact) in artifacts {
        let path = &artifact.module;
        let version = module_version(path);
        write!(
            manifest,
            "\nrequire {path} {version}\n\nreplace {path} => ./{stage}\n"
        )
        .expect("writing to a String");
    }
    manifest
}

fn assemble_driver_files(
    driver: String,
    artifacts: &[(&str, &GoArtifact<'_>)],
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let mut files = vec![
        (
            PathBuf::from("go.mod"),
            driver_manifest(artifacts).into_bytes(),
        ),
        (PathBuf::from("driver/main.go"), driver.into_bytes()),
    ];
    for (stage, artifact) in artifacts {
        collect_go_files(artifact.dir, stage, &mut files)?;
        files.push((Path::new(stage).join("go.mod"), artifact.manifest.clone()));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// Bind both imported modules to independent local names and prefix the hosts'
/// output by artifact order.
fn build_coexist_driver(module_a: &str, module_b: &str) -> String {
    let (qual_a, qual_b) = ("firstPackage", "secondPackage");
    let selection = GoHostBindingSelection::new(RunnerProtocol::Coexist.contract());
    let mut out = String::new();
    out.push_str("package main\n\nimport (\n\t\"fmt\"\n\n");
    out.push_str(&format!(
        "\t{qual_a} \"{module_a}\"\n\t{qual_b} \"{module_b}\"\n)\n\n"
    ));
    for (tag, prefix) in [("A", "first"), ("B", "second")] {
        out.push_str(&format!(
            "type host{tag} struct{{}}\n\nfunc (host{tag}) Print(arg0 string) {{\n\tfmt.Print(\"{prefix}: \" + arg0)\n}}\n\n"
        ));
        selection.render_role_adapters_for(&format!("host{tag}"), &mut out);
    }
    let root_arguments = selection.root_arguments();
    out.push_str("func main() {\n");
    out.push_str(&format!(
        "\tpa := {qual_a}.New{root_arguments}(hostA{{}})\n"
    ));
    out.push_str(&format!(
        "\tpb := {qual_b}.New{root_arguments}(hostB{{}})\n"
    ));
    // The structural-facade half of the witness: both packages export the
    // same `pair() -> (I32 & String)`, so both artifacts instantiate the
    // same generic positional product shape inside distinct package
    // namespaces; reading `.F0` / `.F1` from both proves they coexist.
    out.push_str(
        "\tpa.Greeter.Main.Main()\n\tpb.Greeter.Main.Main()\n\tpa.Greeter.Main.Main()\n\tqa := pa.Greeter.Main.Pair()\n\tfmt.Println(\"first pair:\", qa.F0, qa.F1)\n\tqb := pb.Greeter.Main.Pair()\n\tfmt.Println(\"second pair:\", qb.F0, qb.F1)\n\tqa = pa.Greeter.Main.Pair()\n\tfmt.Println(\"first pair:\", qa.F0, qa.F1)\n}\n",
    );
    out
}

/// Collect the emitted Go package's `*.go` files into `files`, each at
/// relative path `<rel_prefix>/<name>`. The runner reads them only as
/// opaque bytes to compile — never to discover the host API.
fn collect_go_files(
    src: &Path,
    rel_prefix: &str,
    files: &mut Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let entries = fs::read_dir(src).map_err(|e| format!("reading {}: {e}", src.display()))?;
    let mut copied = 0usize;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().is_some_and(|x| x == "go") {
            let name = path.file_name().unwrap();
            let bytes = fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
            files.push((PathBuf::from(rel_prefix).join(name), bytes));
            copied += 1;
        }
    }
    if copied == 0 {
        return Err(format!("no .go files in {}", src.display()));
    }
    Ok(())
}

// =========================================================================
// Host API construction (Go-typed).
// =========================================================================

type GoHostSelectors =
    std::collections::BTreeMap<(&'static str, &'static str, &'static str), String>;

struct GoHostBindingSelection<'a> {
    contract: ProtocolContract,
    roots: Vec<&'a HostTypeBinding>,
    host_selectors: GoHostSelectors,
}

impl<'a> GoHostBindingSelection<'a> {
    fn new(contract: ProtocolContract) -> Self {
        let mut roots = contract
            .host_types
            .iter()
            .filter(|binding| binding.type_arity == 0)
            .collect::<Vec<_>>();
        roots.sort_by(|left, right| {
            left.module
                .split('/')
                .cmp(right.module.split('/'))
                .then_with(|| left.leaf.cmp(right.leaf))
        });
        Self {
            contract,
            roots,
            host_selectors: go_protocol_host_selectors(contract),
        }
    }

    fn root_arguments(&self) -> String {
        self.arguments_matching(|_| true)
    }

    fn arguments_matching(&self, keep: impl Fn(&HostTypeBinding) -> bool) -> String {
        let arguments = self
            .roots
            .iter()
            .copied()
            .filter(|binding| keep(binding))
            .map(go_runner_host_type)
            .collect::<Vec<_>>();
        if arguments.is_empty() {
            String::new()
        } else {
            format!("[{}]", arguments.join(", "))
        }
    }

    fn arguments_for(&self, identities: &[HostTypeIdentity]) -> String {
        let bindings = identities
            .iter()
            .map(|id| self.binding(*id))
            .collect::<Vec<_>>();
        self.arguments_matching(|binding| bindings.contains(&binding))
    }

    fn testapi_arguments<const N: usize>(&self, leaves: [&'static str; N]) -> String {
        self.arguments_for(&leaves.map(|leaf| HostTypeIdentity::new("testapi", leaf)))
    }

    fn binding(&self, identity: HostTypeIdentity) -> &HostTypeBinding {
        self.contract
            .host_types
            .iter()
            .find(|binding| binding.module == identity.module && binding.leaf == identity.leaf)
            .unwrap_or_else(|| {
                unreachable!(
                    "Go protocol references undeclared host type `{}/{}`",
                    identity.module, identity.leaf
                )
            })
    }

    fn host_type(&self, identity: HostTypeIdentity) -> String {
        let binding = self.binding(identity);
        assert_eq!(
            binding.type_arity, 0,
            "a direct Go exact host binding is nullary"
        );
        go_runner_host_type(binding)
    }

    fn role_type(&self, role: HostRoleRef) -> String {
        go_runner_host_type(role.resolve(self.contract.host_types))
    }

    fn role_into_native(&self, role: HostRoleRef, expression: &str) -> String {
        match role.resolve(self.contract.host_types).fixture {
            HostTypeFixture::SelectedRole(fixture) => {
                format!("{}({expression})", go_native_role_type(fixture))
            }
            HostTypeFixture::Role(_) => expression.to_owned(),
            other => unreachable!("role reference resolved to non-role fixture {other:?}"),
        }
    }

    fn role_from_native(&self, role: HostRoleRef, expression: &str) -> String {
        match role.resolve(self.contract.host_types).fixture {
            HostTypeFixture::SelectedRole(_) => {
                format!("{}({expression})", self.role_type(role))
            }
            HostTypeFixture::Role(_) => expression.to_owned(),
            other => unreachable!("role reference resolved to non-role fixture {other:?}"),
        }
    }

    fn render_selected_types(&self, out: &mut String) {
        for binding in &self.roots {
            if let HostTypeFixture::SelectedRole(role) = binding.fixture {
                writeln!(
                    out,
                    "type {} {}\n",
                    go_runner_selected_type(binding),
                    go_native_role_type(role)
                )
                .expect("writing to String cannot fail");
            }
        }
    }

    fn render_role_adapters(&self, out: &mut String) {
        self.render_role_adapters_for("StubHost", out);
    }

    fn render_role_adapters_for(&self, receiver: &str, out: &mut String) {
        for binding in &self.roots {
            let role = match binding.fixture {
                HostTypeFixture::Role(role) | HostTypeFixture::SelectedRole(role) => role,
                _ => continue,
            };
            let into = &self.host_selectors[&(binding.module, binding.leaf, "ToKio")];
            let from = &self.host_selectors[&(binding.module, binding.leaf, "FromKio")];
            let selected = go_runner_host_type(binding);
            let native = go_native_role_type(role);
            let offset_i32 = self.contract.execution
                == ProtocolExecution::Invoke(ExportDriver::GenericNominalOpaqueRoundtrip)
                && binding.fixture == HostTypeFixture::SelectedRole(RoleFixture::I32);
            let into_native = if offset_i32 {
                format!("{native}(value - 1000)")
            } else if selected == native {
                "value".to_owned()
            } else {
                format!("{native}(value)")
            };
            let from_native = if offset_i32 {
                format!("{selected}(value) + 1000")
            } else if selected == native {
                "value".to_owned()
            } else {
                format!("{selected}(value)")
            };
            writeln!(
                out,
                "func ({receiver}) {into}(value {selected}) {native} {{ return {into_native} }}"
            )
            .expect("writing to String cannot fail");
            writeln!(
                out,
                "func ({receiver}) {from}(value {native}) {selected} {{ return {from_native} }}\n"
            )
            .expect("writing to String cannot fail");
        }
    }
}

fn go_host_type_frame(module: &str, leaf: &str) -> String {
    let segments = if module.is_empty() {
        Vec::new()
    } else {
        module.split('/').collect::<Vec<_>>()
    };
    let mut frame = format!("M{}_", segments.len());
    for segment in segments {
        let segment = go_escape_identity_component(segment);
        frame.push('C');
        frame.push_str(&segment.len().to_string());
        frame.push('_');
        frame.push_str(&segment);
    }
    let leaf = go_escape_identity_component(leaf);
    frame.push('N');
    frame.push_str(&leaf.len().to_string());
    frame.push('_');
    frame.push_str(&leaf);
    frame
}

fn go_escape_identity_component(component: &str) -> String {
    let component = host_api::host_name_core(component);
    let mut escaped = String::new();
    for byte in component.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => escaped.push(char::from(byte)),
            b'_' => escaped.push_str("_u"),
            _ => write!(&mut escaped, "_x{byte:02x}").expect("writing to String cannot fail"),
        }
    }
    escaped
}

fn go_runner_selected_type(binding: &HostTypeBinding) -> String {
    format!(
        "KioHostFixture_{}",
        go_host_type_frame(binding.module, binding.leaf)
    )
}

fn go_runner_host_type(binding: &HostTypeBinding) -> String {
    match binding.fixture {
        HostTypeFixture::Role(role) => go_native_role_type(role).to_owned(),
        HostTypeFixture::SelectedRole(_) => go_runner_selected_type(binding),
        HostTypeFixture::Token | HostTypeFixture::Scalar => "any".to_owned(),
        HostTypeFixture::Array | HostTypeFixture::Box => {
            unreachable!("a parameterized Go host fixture is not a package-root type argument")
        }
    }
}

fn go_native_role_type(role: RoleFixture) -> &'static str {
    match role {
        RoleFixture::I8 => "int8",
        RoleFixture::I16 => "int16",
        RoleFixture::I32 => "int32",
        RoleFixture::I64 => "int64",
        RoleFixture::I128 | RoleFixture::U128 => "*big.Int",
        RoleFixture::U8 => "uint8",
        RoleFixture::U16 => "uint16",
        RoleFixture::U32 => "uint32",
        RoleFixture::U64 => "uint64",
        RoleFixture::F32 => "float32",
        RoleFixture::F64 => "float64",
        RoleFixture::Bool => "bool",
        RoleFixture::String => "string",
    }
}

/// The protocol's exact [`HostApi`], rendered for Go.
fn go_host_api_for_protocol(
    protocol: RunnerProtocol,
    qualifier: &str,
    selection: &GoHostBindingSelection<'_>,
) -> HostApi {
    let contract = protocol.contract();
    host_api::project_host_api(
        contract,
        |binding| AssocType {
            name: binding.leaf.to_owned(),
            boundary_name: (!binding.module.is_empty())
                .then(|| go_host_member(binding.module, binding.leaf)),
            role: match binding.fixture {
                HostTypeFixture::Role(role) | HostTypeFixture::SelectedRole(role) => {
                    role.role().to_owned()
                }
                _ => String::new(),
            },
            type_params: (0..binding.type_arity)
                .map(|index| format!("T{index}"))
                .collect(),
        },
        |binding| {
            let mut method = go_method(binding, qualifier, selection);
            method.name = selection.host_selectors[&(binding.module, binding.leaf, "")].clone();
            method
        },
    )
}

// Unsigned protocols allocate ordinary host methods and conversion hooks in
// one native selector scope. A source method has priority over a generated
// adapter first preferred in the same generation.
fn go_protocol_host_selectors(contract: ProtocolContract) -> GoHostSelectors {
    use std::collections::BTreeSet;

    let mut candidates = contract
        .host_fns
        .iter()
        .map(|binding| (binding.module, binding.leaf, ""))
        .chain(
            contract
                .host_types
                .iter()
                .filter_map(|binding| {
                    matches!(
                        binding.fixture,
                        HostTypeFixture::Role(_) | HostTypeFixture::SelectedRole(_)
                    )
                    .then_some([
                        (binding.module, binding.leaf, "ToKio"),
                        (binding.module, binding.leaf, "FromKio"),
                    ])
                })
                .flatten(),
        )
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(module, leaf, suffix)| {
        (!suffix.is_empty(), format!("{module}.{leaf}:{suffix}"))
    });

    let mut allocated = GoHostSelectors::new();
    let mut occupied = BTreeSet::new();
    let mut collisions = Vec::new();
    for identity @ (_, leaf, suffix) in candidates {
        let preferred = format!("{}{suffix}", go_preferred_method(leaf));
        if occupied.insert(preferred.clone()) {
            allocated.insert(identity, preferred);
        } else {
            collisions.push((identity, preferred));
        }
    }
    for (identity @ (module, _, _), preferred) in collisions {
        let owner: String = module.split('/').map(go_preferred_method).collect();
        let mut alternative = format!("{owner}{preferred}");
        while !occupied.insert(alternative.clone()) {
            alternative.push('_');
        }
        allocated.insert(identity, alternative);
    }
    allocated
}

fn go_preferred_method(leaf: &str) -> String {
    let leaf = leaf.trim_start_matches('_');
    if leaf.is_empty() {
        return "Kio".to_owned();
    }
    host_api::go_export_capitalize(&host_api::host_name_core(leaf))
}

fn go_role_product(
    qualifier: &str,
    selection: &GoHostBindingSelection<'_>,
    first: HostRoleRef,
    second: HostRoleRef,
) -> String {
    format!(
        "{qualifier}.Product[{}, {}]",
        selection.role_type(first),
        selection.role_type(second)
    )
}

fn go_packed(ns: &str, number: &str) -> String {
    format!("{ns}.Product[{ns}.Value, func({ns}.Value) {number}]")
}

fn go_erased_host_carrier(ns: &str, identity: HostTypeIdentity) -> String {
    let name = go_preferred_method(identity.leaf);
    format!("{ns}.{name}[{ns}.KioErasedIndex_S]")
}

fn go_method(
    binding: &HostFnBinding,
    qualifier: &str,
    selection: &GoHostBindingSelection<'_>,
) -> TraitMethod {
    let stage = |slot| env_alias(qualifier, binding.leaf, slot, &selection.root_arguments());
    match binding.body {
        HostFnBodyKind::DirectSumForallEcho { .. } => {
            go_method_with_types(binding, vec![stage("arg0")], stage("ret"))
        }
        HostFnBodyKind::CallStep { i32, string, bool_ } => {
            let arguments =
                selection.arguments_for(&[i32.identity, string.identity, bool_.identity]);
            let callback = env_alias(qualifier, binding.leaf, "arg0", &arguments);
            let number = selection.role_type(i32);
            go_method_with_types(binding, vec![callback, number.clone()], number)
        }
        HostFnBodyKind::MakePairCallback { i32, string } => {
            let number = selection.role_type(i32);
            let pair = go_role_product(qualifier, selection, i32, string);
            go_method_with_types(
                binding,
                vec![format!("func({number}) {pair}"), number.clone()],
                number,
            )
        }
        HostFnBodyKind::StagedSecond { string } => {
            let string = selection.role_type(string);
            go_method_with_types(binding, vec![string.clone(), string.clone()], string)
        }
        HostFnBodyKind::MakePairStructural { i32, string } => go_method_with_types(
            binding,
            vec![selection.role_type(i32), selection.role_type(string)],
            go_role_product(qualifier, selection, i32, string),
        ),
        HostFnBodyKind::ProducePair { i32, string } => go_method_with_types(
            binding,
            Vec::new(),
            go_role_product(qualifier, selection, i32, string),
        ),
        HostFnBodyKind::MakeStep { i32 } => {
            let number = selection.role_type(i32);
            go_method_with_types(
                binding,
                vec![number.clone()],
                format!("func({number}) {number}"),
            )
        }
        HostFnBodyKind::ApplyPoly { string } => {
            go_method_with_types(binding, vec![stage("arg0")], selection.role_type(string))
        }
        HostFnBodyKind::SumToString { i32, string } => go_method_with_types(
            binding,
            vec![env_alias(
                qualifier,
                binding.leaf,
                "arg0",
                &selection.arguments_for(&[i32.identity, string.identity]),
            )],
            selection.role_type(string),
        ),
        HostFnBodyKind::BoxMake { box_type } => go_method_with_types(
            binding,
            vec![format!("{qualifier}.Value")],
            go_erased_host_carrier(qualifier, box_type),
        ),
        HostFnBodyKind::BoxGet { box_type } => go_method_with_types(
            binding,
            vec![go_erased_host_carrier(qualifier, box_type)],
            format!("{qualifier}.Value"),
        ),
        HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot => {
            go_method_with_types(binding, vec![stage("arg0")], stage("ret"))
        }
        HostFnBodyKind::NestedCurriedRoundtrip { string } => {
            let text = selection.role_type(string);
            let callback = format!("func({text}) func({text}) {text}");
            go_method_with_types(binding, vec![callback.clone()], callback)
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { text } => {
            let text = selection.role_type(text);
            go_method_with_types(
                binding,
                vec![format!("func({qualifier}.Unit) {text}")],
                text,
            )
        }
        HostFnBodyKind::ReturnedForallUnit | HostFnBodyKind::ForallStageEffects => {
            go_method_with_types(binding, Vec::new(), stage("ret"))
        }
        HostFnBodyKind::SupplyPacked => {
            go_method_with_types(binding, Vec::new(), go_packed(qualifier, "int32"))
        }
        HostFnBodyKind::ObservePacked { i32 } => {
            let number = selection.role_type(i32);
            let packed = go_packed(qualifier, &number);
            go_method_with_types(binding, vec![packed], number)
        }
        HostFnBodyKind::TraceUnit { .. } => {
            go_method_with_types(binding, Vec::new(), "()".to_owned())
        }
        HostFnBodyKind::StagedUnitCall => {
            go_method_with_types(binding, vec![format!("{qualifier}.Value")], "()".to_owned())
        }
        HostFnBodyKind::MakeToken { value_i32, token } => go_method_with_types(
            binding,
            vec![selection.role_type(value_i32)],
            selection.host_type(token),
        ),
        HostFnBodyKind::TokenValue { token, value_i32 } => go_method_with_types(
            binding,
            vec![selection.host_type(token)],
            selection.role_type(value_i32),
        ),
        HostFnBodyKind::UnreachableI32Print { i32 } => {
            go_method_with_types(binding, vec![selection.role_type(i32)], "()".to_owned())
        }
        _ => go_canonical_method(binding, qualifier, selection),
    }
}

fn go_method_with_types(
    binding: &HostFnBinding,
    arg_types: Vec<String>,
    ret_type: String,
) -> TraitMethod {
    let name = go_preferred_method(binding.leaf);
    TraitMethod {
        name,
        type_params: Vec::new(),
        arg_types,
        ret_type,
        where_clause: String::new(),
    }
}

/// Render canonical host operations with the native types selected by the
/// protocol and contextual aliases for the sum and callback slots that have
/// them.
fn go_canonical_method(
    binding: &HostFnBinding,
    qualifier: &str,
    selection: &GoHostBindingSelection<'_>,
) -> TraitMethod {
    match binding.body {
        HostFnBodyKind::Print { string } | HostFnBodyKind::Eprint { string } => {
            go_method_with_types(binding, vec![selection.role_type(string)], "()".to_owned())
        }
        HostFnBodyKind::PrintI32 { value } | HostFnBodyKind::InstanceMark { value } => {
            go_method_with_types(binding, vec![selection.role_type(value)], "()".to_owned())
        }
        HostFnBodyKind::ReadAsciiLine { string } => go_method_with_types(
            binding,
            Vec::new(),
            env_alias(
                qualifier,
                binding.leaf,
                "ret",
                &selection.arguments_for(&[string.identity]),
            ),
        ),
        HostFnBodyKind::StringConcat { string } => {
            let string = selection.role_type(string);
            go_method_with_types(binding, vec![string.clone(), string.clone()], string)
        }
        HostFnBodyKind::StringEq { string, bool_ } => {
            let string = selection.role_type(string);
            go_method_with_types(
                binding,
                vec![string.clone(), string],
                selection.role_type(bool_),
            )
        }
        HostFnBodyKind::StringCodeAt { string, index } => go_method_with_types(
            binding,
            vec![selection.role_type(string), selection.role_type(index)],
            env_alias(
                qualifier,
                binding.leaf,
                "ret",
                &selection.arguments_for(&[index.identity]),
            ),
        ),
        HostFnBodyKind::Arithmetic { number, .. }
        | HostFnBodyKind::FloatArithmetic { number, .. } => {
            let number = selection.role_type(number);
            go_method_with_types(binding, vec![number.clone(), number.clone()], number)
        }
        HostFnBodyKind::Compare { number, bool_, .. } => {
            let number = selection.role_type(number);
            go_method_with_types(
                binding,
                vec![number.clone(), number],
                selection.role_type(bool_),
            )
        }
        HostFnBodyKind::Loop | HostFnBodyKind::LoopReentry => {
            let value = format!("{qualifier}.Value");
            let step = env_alias(qualifier, binding.leaf, "arg0", "");
            go_method_with_types(binding, vec![step, value.clone()], value)
        }
        HostFnBodyKind::StringSlice { string, index } => go_method_with_types(
            binding,
            vec![
                selection.role_type(string),
                selection.role_type(index),
                selection.role_type(index),
            ],
            selection.role_type(string),
        ),
        HostFnBodyKind::Exit { status_i32 } => go_method_with_types(
            binding,
            vec![selection.role_type(status_i32)],
            format!("{qualifier}.Value"),
        ),
        HostFnBodyKind::NumericToString { value, string } => go_method_with_types(
            binding,
            vec![selection.role_type(value)],
            selection.role_type(string),
        ),
        HostFnBodyKind::BoolToString { bool_, string } => go_method_with_types(
            binding,
            vec![selection.role_type(bool_)],
            selection.role_type(string),
        ),
        HostFnBodyKind::StringLen { string, index } => go_method_with_types(
            binding,
            vec![selection.role_type(string)],
            selection.role_type(index),
        ),
        HostFnBodyKind::StringToInt { string, int } => go_method_with_types(
            binding,
            vec![selection.role_type(string)],
            env_alias(
                qualifier,
                binding.leaf,
                "ret",
                &selection.arguments_for(&[int.identity]),
            ),
        ),
        // dyn_load_prime's opaque-scalar surface. `Scalar` is a role-less
        // `host type` — an opaque host-owned box that erases to `any` at the
        // Go boundary (the runner boxes the native value directly; see
        // `render_go_body`). `make_scalar` / `scalar_of_*` build a `Scalar`;
        // `scalar_as_*` project a `. | <Kind>` sum (named via the ffi `ret`
        // alias); `scalar_is_true` tests an opaque bool.
        HostFnBodyKind::Array { .. } => go_array_method(binding, qualifier, selection),
        HostFnBodyKind::MakeScalar { string, scalar } => {
            let string = selection.role_type(string);
            go_method_with_types(
                binding,
                vec![string.clone(), string],
                selection.host_type(scalar),
            )
        }
        HostFnBodyKind::ScalarOf { value, scalar } => go_method_with_types(
            binding,
            vec![selection.role_type(value)],
            selection.host_type(scalar),
        ),
        HostFnBodyKind::ScalarAs { scalar, value } => go_method_with_types(
            binding,
            vec![selection.host_type(scalar)],
            env_alias(
                qualifier,
                binding.leaf,
                "ret",
                &selection.arguments_for(&[value.identity]),
            ),
        ),
        HostFnBodyKind::ScalarIsTrue { scalar, bool_ } => go_method_with_types(
            binding,
            vec![selection.host_type(scalar)],
            selection.role_type(bool_),
        ),
        HostFnBodyKind::MakeToken { .. }
        | HostFnBodyKind::TokenValue { .. }
        | HostFnBodyKind::BoxGet { .. }
        | HostFnBodyKind::BoxMake { .. }
        | HostFnBodyKind::CallStep { .. }
        | HostFnBodyKind::DirectSumForallEcho { .. }
        | HostFnBodyKind::MakePairCallback { .. }
        | HostFnBodyKind::MakeStep { .. }
        | HostFnBodyKind::ApplyPoly { .. }
        | HostFnBodyKind::MakePairStructural { .. }
        | HostFnBodyKind::ProducePair { .. }
        | HostFnBodyKind::SumToString { .. }
        | HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot
        | HostFnBodyKind::StagedSecond { .. }
        | HostFnBodyKind::NestedCurriedRoundtrip { .. }
        | HostFnBodyKind::InvokeSubstitutedUnitCallback { .. }
        | HostFnBodyKind::ReturnedForallUnit
        | HostFnBodyKind::ForallStageEffects
        | HostFnBodyKind::SupplyPacked
        | HostFnBodyKind::ObservePacked { .. }
        | HostFnBodyKind::TraceUnit { .. }
        | HostFnBodyKind::StagedUnitCall
        | HostFnBodyKind::UnreachableI32Print { .. } => {
            unreachable!(
                "bespoke Go host body `{}` reached canonical signature rendering",
                binding.leaf
            )
        }
    }
}

/// The host stores erased elements in its declaration-owned array carrier.
/// Index arguments use the exact protocol role. The pop result is a sum.
fn go_array_method(
    binding: &HostFnBinding,
    qualifier: &str,
    selection: &GoHostBindingSelection<'_>,
) -> TraitMethod {
    let HostFnBodyKind::Array {
        operation,
        array,
        index,
    } = binding.body
    else {
        unreachable!("an array method requires its declared carrier");
    };
    let array = || go_erased_host_carrier(qualifier, array);
    let index = || selection.role_type(index.expect("indexed array operation has an index role"));
    let value = || format!("{qualifier}.Value");
    let unit = || "()".to_owned();

    let (arguments, result) = match operation {
        "make-empty" => (Vec::new(), array()),
        "make-filled" => (vec![index(), value()], array()),
        "len" => (vec![array()], index()),
        "pop-back" => (vec![array()], env_alias(qualifier, binding.leaf, "ret", "")),
        "clone" => (vec![array()], array()),
        "get" => (vec![array(), index()], value()),
        "set" => (vec![array(), index(), value()], unit()),
        "push" => (vec![array(), value()], unit()),
        "swap" => {
            let index = index();
            (vec![array(), index.clone(), index], unit())
        }
        "clear" => (vec![array()], unit()),
        other => unreachable!("unknown protocol array operation `{other}`"),
    };
    go_method_with_types(binding, arguments, result)
}

/// Spell the public alias of a protocol slot that owns a contextual type.
fn env_alias(ns: &str, leaf: &str, slot: &str, arguments: &str) -> String {
    format!("{ns}.{}{arguments}", go_context_alias(leaf, slot))
}

fn go_context_alias(leaf: &str, slot: &str) -> String {
    let mut alias = go_preferred_method(leaf);
    for leg in slot.split('_') {
        match leg {
            "ret" | "result" => alias.push_str("Result"),
            "cbret" => alias.push_str("CallbackResult"),
            "selected" => alias.push_str("Selected"),
            "value" => alias.push_str("Value"),
            _ => {
                if let Some(index) = leg.strip_prefix("cbarg") {
                    alias.push_str("CallbackArg");
                    alias.push_str(index);
                } else if let Some(index) = leg.strip_prefix("typearg") {
                    alias.push_str("TypeArg");
                    alias.push_str(index);
                } else if let Some(index) = leg.strip_prefix("arg") {
                    alias.push_str("Arg");
                    alias.push_str(index);
                } else {
                    unreachable!("unknown Go protocol slot `{slot}`");
                }
            }
        }
    }
    alias
}

// =========================================================================
// Driver synthesis.
// =========================================================================

/// Build the Go `main` driver: a `StubHost` satisfying the emitted
/// `Host` interface (each method a canonical body) plus a `main` that
/// instantiates the package and runs the protocol.
fn needs_array_runtime(host_types: &[HostTypeBinding]) -> bool {
    host_types
        .iter()
        .any(|binding| binding.fixture == HostTypeFixture::Array)
}

fn build_driver(host: &HostApi, protocol: RunnerProtocol, module: &str, qual: &str) -> String {
    let contract = protocol.contract();
    let selection = GoHostBindingSelection::new(contract);
    if contract.execution == ProtocolExecution::CompileOnly {
        return format!("package main\n\nimport _ \"{module}\"\n\nfunc main() {{}}\n");
    }
    let mut out = String::new();
    out.push_str("// Generated by kio-test-runner-go — do not edit by hand.\n");
    out.push_str("package main\n\n");
    out.push_str("import (\n");
    out.push_str("\t\"bufio\"\n");
    out.push_str("\t\"fmt\"\n");
    out.push_str("\t\"math/big\"\n");
    if protocol == RunnerProtocol::NumericLiteralValues {
        out.push_str("\t\"math\"\n");
    }
    out.push_str("\t\"os\"\n");
    out.push_str("\t\"strconv\"\n");
    out.push_str("\t\"strings\"\n");
    out.push_str(&format!("\t{qual} \"{module}\"\n"));
    out.push_str(")\n\n");
    // Silence unused-import complaints — not every driver uses every pkg.
    out.push_str("var _ = bufio.NewReader\nvar _ = fmt.Sprintf\nvar _ = big.NewInt\nvar _ = os.Stdout\nvar _ = strconv.Itoa\nvar _ = strings.Repeat\n\n");

    if needs_array_runtime(contract.host_types) {
        out.push_str(KIO_ARRAY_DECL);
    }
    let needs_stdin = host
        .methods()
        .zip(contract.host_fns)
        .any(|(_, binding)| matches!(binding.body, HostFnBodyKind::ReadAsciiLine { .. }));
    if needs_stdin {
        out.push_str(STDIN_READER_DECL);
    }
    let needs_exit = host
        .methods()
        .zip(contract.host_fns)
        .any(|(_, binding)| matches!(binding.body, HostFnBodyKind::Exit { .. }));
    if needs_exit {
        out.push_str(CLAMP_EXIT_DECL);
    }
    // The 128-bit wrap helper, needed when any `*_i128` / `*_u128`
    // arithmetic method is present (those compute on big.Int and wrap).
    let needs_wrap128 = contract.host_fns.iter().any(|binding| {
        matches!(
            binding.body,
            HostFnBodyKind::Arithmetic {
                number: HostRoleRef {
                    fixture: RoleFixture::I128 | RoleFixture::U128,
                    ..
                },
                ..
            }
        )
    });
    if needs_wrap128 {
        out.push_str(WRAP128_DECL);
    }

    selection.render_selected_types(&mut out);
    if contract
        .host_types
        .iter()
        .any(|binding| binding.fixture == HostTypeFixture::Box)
    {
        out.push_str(&format!("type kioBox struct {{ value {qual}.Value }}\n\n"));
    }
    if contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit))
    {
        out.push_str(
            "var returnedForallProduced bool\n\n\
             func runReturnedForallAgain(run func()) {\n\
             \tdefer func() {\n\
             \t\trecovered := recover()\n\
             \t\tif recovered != \"produce failed\" { panic(recovered) }\n\
             \t\tfmt.Println(\"caught\")\n\
             \t}()\n\
             \trun()\n\
             \tpanic(\"produce did not panic\")\n\
             }\n\n",
        );
    }
    if protocol == RunnerProtocol::HostExistentialRoundtrip {
        let payload = go_packed(qual, "int32");
        out.push_str(&format!(
            "var observePacked func({payload}) int32\nvar existentialObservations int\nvar supplyPacked func() {ns}.Product[{ns}.Value, func({ns}.Value) int32]\nvar existentialSupplies, existentialReads int\n\n",
            ns = qual
        ));
    }
    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str("type StubHost struct { exchangeLabel string }\n\n");
    } else {
        out.push_str("type StubHost struct{}\n\n");
    }
    selection.render_role_adapters(&mut out);
    for (m, binding) in host.methods().zip(contract.host_fns) {
        let kind = canonical_kind(binding.body);
        out.push_str(&render_method(m, &kind, binding, qual, &selection));
        out.push('\n');
    }

    out.push_str("func main() {\n");
    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str(&format!("\tpkg := {qual}.New{0}(StubHost{{exchangeLabel: \"first\"}})\n\tpkgSecond := {qual}.New{0}(StubHost{{exchangeLabel: \"second\"}})\n", selection.root_arguments()));
    } else {
        out.push_str(&format!(
            "\tpkg := {qual}.New{}(StubHost{{}})\n",
            selection.root_arguments()
        ));
    }
    out.push_str(&render_main_body(contract, qual));
    out.push_str("\t_ = pkg\n");
    out.push_str("}\n");
    out
}

/// Render the `main` body that invokes the package for `protocol`.
///
/// A plain protocol calls the package's exported `main`. An
/// export-surface roundtrip instead drives the package's exported items
/// directly — calling each exported fn through its Go namespace struct
/// (`pkg.<Ns>.<Fn>(…)`) and printing the result — to exercise the FFI
/// export boundary the same way a host adopter would.
fn render_main_body(contract: protocol::ProtocolContract, ns: &str) -> String {
    let selection = GoHostBindingSelection::new(contract);
    let export_root = contract.testapi_conformed.then_some("testapi");
    // The exported-namespace prefix: `pkg.<Title(root)>` for a testapi
    // package, else bare `pkg`.
    let root_ns = match export_root {
        Some(root) => format!("pkg.{}", go_title(root)),
        None => "pkg".to_owned(),
    };
    match contract.execution {
        ProtocolExecution::CompileOnly | ProtocolExecution::ConstructOnly => String::new(),
        ProtocolExecution::Invoke(ExportDriver::Main { module }) => go_main_call(module),
        ProtocolExecution::Invoke(ExportDriver::Coexist) => {
            unreachable!("--protocol coexist dispatches through run_coexist")
        }
        ProtocolExecution::Invoke(driver) => {
            render_export_driver(driver, &root_ns, ns, export_root.is_some(), &selection)
                .unwrap_or_else(|| unreachable!("non-main Go export driver has no renderer"))
        }
    }
}

fn go_main_call(module: &str) -> String {
    let mut segments = module.split('/');
    let first = segments
        .next()
        .expect("a protocol main module is never empty");
    let mut access = format!("pkg.{}", go_title(first));
    for segment in segments {
        access.push('.');
        access.push_str(&go_nested_module_selector(segment));
    }
    format!("\t{access}.Main()\n")
}

/// The export-surface roundtrip drivers: each calls the package's
/// exported items through their Go namespace structs and prints the
/// results, matching the golden's `expected.stdout`. `root_ns` is the
/// exported root namespace access (`pkg.Testapi` / `pkg`). Returns `None`
/// for a non-export protocol (the caller falls back to the `main` call).
fn render_export_driver(
    driver: ExportDriver,
    root_ns: &str,
    ns: &str,
    modules_are_nested: bool,
    selection: &GoHostBindingSelection<'_>,
) -> Option<String> {
    let root_arguments = selection.root_arguments();
    let module = |source: &str| {
        let selector = if modules_are_nested {
            go_nested_module_selector(source)
        } else {
            go_title(source)
        };
        format!("{root_ns}.{selector}")
    };
    let api_ns = module("api");
    let second_api_ns = api_ns.replacen("pkg.", "pkgSecond.", 1);
    let type_handle =
        |module: &str, source: &str| format!("{module}.{}", go_type_handle_selector(source));

    let body = match driver {
        // `tag()` / `value()` / `echo` exported in `testapi/api`.
        ExportDriver::ModuleRoundtrip => {
            let api = module("api");
            format!(
                "\tfmt.Println({api}.Tag())\n\
                 \tfmt.Println({api}.Value())\n\
                 \tfmt.Println({api}.Echo(\"module-echo\"))\n"
            )
        }
        // `answer()` in `testapi/main`, `echo` in `testapi/utils`.
        ExportDriver::NamespaceRoundtrip => {
            let main = module("main");
            let utils = module("utils");
            format!(
                "\tfmt.Println({main}.Answer())\n\
                 \tfmt.Println({utils}.Echo(\"namespace-utils\"))\n"
            )
        }
        // These abstract values are selected solely by the host.
        ExportDriver::PolyRoundtrip => format!(
            "\tfmt.Println({ns}.NativeAtom[string]({root_ns}.PolyEcho({ns}.PrepareAtom(\"poly-string\")).Erase()))\n\
             \tfmt.Println({ns}.NativeAtom[int32]({root_ns}.PolyEcho({ns}.PrepareAtom(int32(42))).Erase()))\n\
             \tfmt.Println({ns}.NativeAtom[string]({root_ns}.KeepLeft({ns}.PrepareAtom(\"left\"), {ns}.PrepareAtom(int32(99))).Erase()))\n"
        ),
        // `apply_twice(step, seed)` and `make_step(delta)` in
        // `testapi/main`; the callback / returned closure are concrete
        // `func(int32) int32`.
        ExportDriver::CallbackRoundtrip => {
            let main = module("main");
            format!(
                "\tfmt.Println({main}.ApplyTwice(func(n int32) int32 {{ return n + 3 }}, 10))\n\
                 \tstep := {main}.MakeStep(4)\n\
                 \tfmt.Println(step(5))\n"
            )
        }
        // `make_pair(I32, String) -> (I32 & String)` exported in the flat
        // package's `main` module (`pkg.Main.MakePair`); read the returned
        // product's positional fields.
        ExportDriver::PositionalProductRoundtrip => {
            let main = module("main");
            format!("\tq := {main}.MakePair(7, \"hello\")\n\tfmt.Println(q.F0, q.F1)\n")
        }
        // Each written product parameter stays one native structural value.
        ExportDriver::MultilabelRoundtrip => {
            let main = module("main");
            let arguments = selection.testapi_arguments(["I32", "String"]);
            let a = type_handle(&main, "A");
            format!(
                "\t{main}.Say({ns}.SayArg0{arguments}{{A: 42, B: \"shown\\n\"}})\n\
                 \trow := {main}.EchoPair({ns}.EchoPairArg0{arguments}{{A: 88, B: \"99\"}})\n\
                 \tfmt.Println(row.A)\n\
                 \tfmt.Println(row.B)\n\
                 \tfmt.Println({a}.Get({main}.EchoA({a}.Mk(111))))\n"
            )
        }
        ExportDriver::RustCallbackAliases => {
            "\tpanic(\"rust-callback-aliases tests the Rust public naming contract only\")\n"
                .to_owned()
        }
        ExportDriver::IncomingCallableViews => {
            "\tpanic(\"this runner has no incoming-callable-views driver\")\n".to_owned()
        }
        ExportDriver::IncomingCallableStages => {
            "\tpanic(\"this runner has no incoming-callable-stages driver\")\n".to_owned()
        }
        ExportDriver::HostExistentialRoundtrip => {
            let main = module("main");
            let types = module("types");
            let payload = go_packed(ns, "int32");
            let packed = go_type_handle_selector("Packed");
            format!(
                r#"	openings := 0
	observePacked = func(value {payload}) int32 {{
		type packedBody = {payload}
		return {ns}.NativeAtom[int32]({types}.{packed}.Get(value, func() func(packedBody) {ns}.Value {{
			return func(pair packedBody) {ns}.Value {{
				openings++
				return {ns}.Atom(pair.F1(pair.F0))
			}}
		}}))
	}}
	type seed struct {{ text string }}
	supplyPacked = func() {ns}.Product[{ns}.Value, func({ns}.Value) int32] {{
		return {types}.{packed}.Mk({ns}.PackedMkArg0[int32, {ns}.AtomIndex[seed]]{{
			F0: {ns}.PrepareAtom(seed{{text: "host-only seed"}}),
			F1: func(value {ns}.Prepared[{ns}.AtomIndex[seed]]) int32 {{
				if {ns}.NativeAtom[seed](value.Erase()).text != "host-only seed" {{
					panic("wrong existential seed")
				}}
				existentialReads++
				return 97
			}},
		}})
	}}
	result := {main}.Exercise()
	if result.F0 != 37 || result.F1 != 83 || existentialObservations != 2 || openings != 2 {{ panic("existential host observations changed") }}
	fmt.Println("existential host opening ok")
	if {main}.ReadSupplied() != 97 || existentialSupplies != 1 || existentialReads != 1 {{ panic("existential package observations changed") }}
	fmt.Println("existential package opening ok")
"#
            )
        }
        ExportDriver::FunctorDictRoundtrip => {
            let main = module("main");
            let types = module("types");
            let box_type = type_handle(&types, "Box");
            let functor = type_handle(&types, "Functor");
            format!(
                r#"    type numberIndex = {ns}.Index_testapi__I32[int32]
    type textIndex = {ns}.Index_testapi__String[string]
    type boxIndex = {ns}.Index_testapi__types__Box
    type numberValue = {ns}.Prepared[numberIndex]
    type textValue = {ns}.Prepared[textIndex]
    type numberBox = {ns}.Product[numberValue, {ns}.Unit]
    type textBox = {ns}.Product[textValue, {ns}.Unit]
    integers := []int32{{}}
    texts := []string{{}}
    toText := func(value numberValue) textValue {{ number := pkg.Testapi.I32View().Unprepare(value); integers = append(integers, number); return pkg.Testapi.StringView().Prepare(fmt.Sprintf("v:%d", number)) }}
    toInteger := func(value textValue) numberValue {{ text := pkg.Testapi.StringView().Unprepare(value); texts = append(texts, text); return pkg.Testapi.I32View().Prepare(int32(len(text))) }}
    dict := {main}.EchoFunctor({main}.BoxFunctor())
    first := {main}.ApplyFunctor(dict, toText, {box_type}.Mk(numberBox{{F0: pkg.Testapi.I32View().Prepare(42), F1: {ns}.Unit{{}}}}))
    if pkg.Testapi.StringView().Unprepare({box_type}.Get(first).F0) != "v:42" {{ panic("functor integer input") }}
    second := {main}.ApplyFunctor(dict, toInteger, {box_type}.Mk(textBox{{F0: pkg.Testapi.StringView().Prepare("apple"), F1: {ns}.Unit{{}}}}))
    if pkg.Testapi.I32View().Unprepare({box_type}.Get(second).F0) != int32(5) {{ panic("functor text input") }}
    abstractDict := {functor}.View[boxIndex]().Native({main}.BoxFunctorResultView().Prepare(dict).Erase())
    mapping := {functor}.Get(abstractDict)
    numberMapping := {ns}.SelectFunctorResult[textIndex]({ns}.SelectFunctor[numberIndex](mapping))
    rawPayload := numberBox{{F0: pkg.Testapi.I32View().Prepare(7), F1: {ns}.Unit{{}}}}
    payloadView := {box_type}.PayloadView[numberIndex]()
    payload := payloadView.Unprepare(payloadView.Prepare(rawPayload))
    thirdValue := numberMapping({ns}.FunctorInput[boxIndex, numberIndex, textIndex]{{F0: toText, F1: {box_type}.View[numberIndex]().Prepare({box_type}.Mk(payload))}})
    third := {box_type}.View[textIndex]().Unprepare(thirdValue)
    if pkg.Testapi.StringView().Unprepare({box_type}.Get(third).F0) != "v:7" {{ panic("projected functor integer input") }}
    textMapping := {ns}.SelectFunctorResult[numberIndex]({ns}.SelectFunctor[textIndex](mapping))
    fourthValue := textMapping({ns}.FunctorInput[boxIndex, textIndex, numberIndex]{{F0: toInteger, F1: {box_type}.View[textIndex]().Prepare({box_type}.Mk(textBox{{F0: pkg.Testapi.StringView().Prepare("pear"), F1: {ns}.Unit{{}}}}))}})
    fourth := {box_type}.View[numberIndex]().Unprepare(fourthValue)
    if pkg.Testapi.I32View().Unprepare({box_type}.Get(fourth).F0) != int32(4) {{ panic("projected functor text input") }}
    starts := 0
    hostStage := {ns}.NewFunctorStage[int32, string, boxIndex](StubHost{{}}, func() func() func({ns}.Product[func({ns}.Value) {ns}.Value, {ns}.Value]) {ns}.Value {{
        starts++
        return mapping.Invoke()
    }})
    rebuilt := {functor}.Mk[boxIndex](hostStage)
    concrete := {main}.ApplyFunctorDictView().Native({functor}.View[boxIndex]().Prepare(rebuilt).Erase())
    if starts != 0 {{ panic("early dictionary specialization") }}
    fifth := {main}.ApplyFunctor(concrete, toText, {box_type}.Mk(numberBox{{F0: pkg.Testapi.I32View().Prepare(19), F1: {ns}.Unit{{}}}}))
    if starts != 1 || pkg.Testapi.StringView().Unprepare({box_type}.Get(fifth).F0) != "v:19" {{ panic("host-created dictionary") }}
    if len(integers) != 3 || integers[0] != 42 || integers[1] != 7 || integers[2] != 19 || len(texts) != 2 || texts[0] != "apple" || texts[1] != "pear" {{ panic("functor callback events") }}
    bound := []int32{{}}
    bind := func(value numberValue) textBox {{
        number := pkg.Testapi.I32View().Unprepare(value)
        bound = append(bound, number)
        return {box_type}.Mk(textBox{{F0: pkg.Testapi.StringView().Prepare(fmt.Sprintf("m:%d", number)), F1: {ns}.Unit{{}}}})
    }}
    nativeBinds := 0
    type abstractBox = {ns}.Product[{ns}.Value, {ns}.Unit]
    type bindArgs = {ns}.Product[abstractBox, func({ns}.Value) abstractBox]
    type abstractBind = func(bindArgs) abstractBox
    hostMonad := {ns}.NewApplyMonadDictStage[int32, string](StubHost{{}}, func() func() abstractBind {{
        return func() abstractBind {{
            return func(row bindArgs) abstractBox {{
                nativeBinds++
                return row.F1(row.F0.F0)
            }}
        }}
    }})
    input := {box_type}.Mk(numberBox{{F0: pkg.Testapi.I32View().Prepare(23), F1: {ns}.Unit{{}}}})
    checkBind := func(result textBox, calls int) {{
        if pkg.Testapi.StringView().Unprepare({box_type}.Get(result).F0) != "m:23" || nativeBinds != calls {{ panic("monad bind crossing") }}
    }}
    checkBind({main}.ApplyMonad({main}.BoxMonad(), input, bind), 0)
    checkBind({main}.ApplyMonad(hostMonad, input, bind), 1)
    if len(bound) != 2 || bound[0] != 23 || bound[1] != 23 {{ panic("monad continuation events") }}
    fmt.Println("functor dictionary ok")
"#
            )
        }
        ExportDriver::DirectSumForallBoundary => {
            let api = module("api");
            let input = format!("{ns}.RelayArg0{root_arguments}");
            let left = sum_constructor(&input, 0);
            let right = sum_constructor(&input, 1);
            let callback = format!("{ns}.ThroughCallbackArg1{root_arguments}");
            let relay_left = format!("{ns}.RelayResultCase1{root_arguments}");
            let relay_right = format!("{ns}.RelayResultCase2{root_arguments}");
            format!(
                r#"
    unit := {left}(func() int32 {{ fmt.Println("unit call"); return 17 }})
    poly := {right}({ns}.NewRelayValueCase2ValueStage{root_arguments}(StubHost{{}}, func() func({ns}.Value) {ns}.Value {{ return func(value {ns}.Value) {ns}.Value {{ fmt.Println("poly call"); return value }} }}))
    callback := {callback}(func(value {ns}.ThroughCallbackArg1CallbackArg0{root_arguments}) {ns}.ThroughCallbackArg1CallbackResult{root_arguments} {{ fmt.Println("callback"); return value }})
    for _, viaCallback := range []bool{{false, true}} {{
        returnedUnit := unit
        if viaCallback {{ returnedUnit = {api}.ThroughCallback(unit, callback) }} else {{ returnedUnit = {api}.Relay(unit) }}
        fmt.Println("unit ready")
        number := returnedUnit.Case().({relay_left}).Value()()
        if number != 17 {{ panic("Unit callback result changed") }}
        fmt.Println(number)
        returnedPoly := poly
        if viaCallback {{ returnedPoly = {api}.ThroughCallback(poly, callback) }} else {{ returnedPoly = {api}.Relay(poly) }}
        fmt.Println("poly ready")
        identity := returnedPoly.Case().({relay_right}).Value()
        integer := {ns}.NativeAtom[int32](identity.Invoke()({ns}.Atom(int32(23))))
        if integer != 23 {{ panic("polymorphic Number result changed") }}
        fmt.Println(integer)
        text := {ns}.NativeAtom[string](identity.Invoke()({ns}.Atom("identity")))
        if text != "identity" {{ panic("polymorphic Text result changed") }}
        fmt.Println(text)
    }}
"#
            )
        }
        ExportDriver::CallableSlotsRoundtrip => {
            let main = module("main");
            let arguments = selection.testapi_arguments(["I32"]);
            let input_sum = format!("{ns}.ApplySumArg0{arguments}");
            let input_callable = sum_constructor(&input_sum, 0);
            let echo_callable = format!("{ns}.EchoSumResultCase1{arguments}");
            let echo_scalar = format!("{ns}.EchoSumResultCase2{arguments}");
            let made_callable = format!("{ns}.MakeCallableSumResultCase1{arguments}");
            let made_scalar = format!("{ns}.MakeScalarSumResultCase2{arguments}");
            format!(
                "\tproductCalls := 0\n\
                 \tproductStep := func(value int32) int32 {{ productCalls++; return value + 5 }}\n\
                 \tif {main}.ApplyProduct({ns}.ApplyProductArg0{arguments}{{F0: productStep, F1: 11}}) != 16 {{ panic(\"product callback input\") }}\n\
                 \techoedProduct := {main}.EchoProduct({ns}.EchoProductArg0{arguments}{{F0: productStep, F1: 17}})\n\
                 \tif echoedProduct.F1 != 17 || echoedProduct.F0(echoedProduct.F1) != 22 {{ panic(\"product callback roundtrip\") }}\n\
                 \tmadeProduct := {main}.MakeProduct(23)\n\
                 \tif madeProduct.F1 != 23 || madeProduct.F0(29) != 29 {{ panic(\"package product callback\") }}\n\
                 \tsumCalls := 0\n\
                 \tsumStep := func(value int32) int32 {{ sumCalls++; return value + 7 }}\n\
                 \tsum := {input_callable}(sumStep)\n\
                 \tif {main}.ApplySum(sum, 31) != 38 {{ panic(\"sum callback input\") }}\n\
                 \techoedSum := {main}.EchoSum(sum).Case().({echo_callable})\n\
                 \tif echoedSum.Value()(37) != 44 {{ panic(\"sum callback roundtrip\") }}\n\
                 \tmadeSum := {main}.MakeCallableSum().Case().({made_callable})\n\
                 \tif madeSum.Value()(41) != 41 {{ panic(\"package sum callback\") }}\n\
                 \tscalar := {main}.MakeScalarSum(97)\n\
                 \tif scalar.Case().({made_scalar}).Value() != 97 || {main}.ApplySum(scalar, 43) != 97 {{ panic(\"scalar sum input\") }}\n\
                 \tif {main}.EchoSum(scalar).Case().({echo_scalar}).Value() != 97 {{ panic(\"scalar sum roundtrip\") }}\n\
                 \tif productCalls != 2 || sumCalls != 2 {{ panic(\"callback count changed\") }}\n\
                 \tfmt.Println(\"callable slots ok\")\n"
            )
        }
        ExportDriver::NumericLiteralValues => {
            let main = module("main");
            let mut script = String::new();
            for (leaf, expected) in NUMERIC_LITERAL_SAMPLES {
                let projected = host_api::host_name_core(leaf);
                let member = format!("{}{}", projected[..1].to_ascii_uppercase(), &projected[1..]);
                let call = format!("{main}.{member}()");
                let check = match expected {
                    NumericLiteralExpected::Integer(
                        RoleFixture::I128 | RoleFixture::U128,
                        value,
                    ) => format!(
                        "{{ want, ok := new(big.Int).SetString(\"{value}\", 10); if !ok || {call}.Cmp(want) != 0 {{ panic(\"{leaf}\") }} }}"
                    ),
                    NumericLiteralExpected::Integer(_, value) => {
                        format!("if {call} != {value} {{ panic(\"{leaf}\") }}")
                    }
                    NumericLiteralExpected::F32(bits) => format!(
                        "if math.Float32bits({call}) != 0x{bits:08x} {{ panic(\"{leaf}\") }}"
                    ),
                    NumericLiteralExpected::F64(bits) => format!(
                        "if math.Float64bits({call}) != 0x{bits:016x} {{ panic(\"{leaf}\") }}"
                    ),
                };
                script.push_str(&format!("\t{check}\n"));
            }
            script.push_str("\tfmt.Println(\"numeric literals ok\")\n");
            script
        }
        ExportDriver::ScalarRoundtrip => {
            let main = module("main");
            format!(
                "\tsigned, ok := new(big.Int).SetString(\"-1208925819614629174706299\", 10)\n\
                 \tif !ok {{ panic(\"invalid signed fixture\") }}\n\
                 \tunsigned, ok := new(big.Int).SetString(\"2417851639229258349412391\", 10)\n\
                 \tif !ok {{ panic(\"invalid unsigned fixture\") }}\n\
                 \tif {main}.EchoI128(new(big.Int).Set(signed)).Cmp(signed) != 0 || {main}.EchoU128(new(big.Int).Set(unsigned)).Cmp(unsigned) != 0 {{ panic(\"wide integer payload changed\") }}\n\
                 \tfor _, value := range []float32{{1.5, -2.25}} {{ if {main}.EchoF32(value) != value {{ panic(\"F32 payload changed\") }} }}\n\
                 \tfor _, value := range []float64{{1.0000000000000002, -3.125}} {{ if {main}.EchoF64(value) != value {{ panic(\"F64 payload changed\") }} }}\n\
                 \tfmt.Println(\"scalar payloads ok\")\n"
            )
        }
        ExportDriver::SameArtifactExchange => format!(
            "apiFirst := {api_ns}\napiSecond := {second_api_ns}\nresult0 := apiSecond.ReadHidden(apiFirst.MakeHidden(17))\nif result0 != 17 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"direct: %d\\n\", result0)\nresult1 := apiFirst.ReadHidden(apiSecond.MakeHidden(29))\nif result1 != 29 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"direct: %d\\n\", result1)\nresult2 := apiSecond.ReadBox(apiFirst.Boxed(apiFirst.MakeHidden(17)))\nif result2 != 17 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"box: %d\\n\", result2)\nresult3 := apiFirst.ReadBox(apiSecond.Boxed(apiSecond.MakeHidden(29)))\nif result3 != 29 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"box: %d\\n\", result3)\nresult4 := apiSecond.ReadPacked(apiFirst.MakePacked(23))\nif result4 != 23 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"packed: %d\\n\", result4)\nresult5 := apiFirst.ReadPacked(apiSecond.MakePacked(31))\nif result5 != 31 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"packed: %d\\n\", result5)\nresult6 := apiSecond.RunBox(apiFirst.BoxedLater(apiFirst.MakeHidden(17)))\nif result6 != 17 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"callback: %d\\n\", result6)\nresult7 := apiFirst.RunBox(apiSecond.BoxedLater(apiSecond.MakeHidden(29)))\nif result7 != 29 {{ panic(\"exchange payload changed\") }}\nfmt.Printf(\"callback: %d\\n\", result7)\n"
        ),
        ExportDriver::HostOwnedRoundtrip => {
            let main = module("main");
            let number_box = go_parametric_host_from_native_at(
                ns,
                HostTypeIdentity::new("testapi", "Box"),
                "int32",
            );
            let text_box = go_parametric_host_from_native_at(
                ns,
                HostTypeIdentity::new("testapi", "Box"),
                "string",
            );
            format!(
                "\tfor _, value := range []int32{{7, 19}} {{ if {main}.EchoToken(value).(int32) != value {{ panic(\"token payload changed\") }} }}\n\
                 \tinteger := {main}.EchoBox({number_box}(&kioBox{{value: {ns}.Atom(int32(42))}})).UnsafeNative().(*kioBox).value\n\
                 \tif {ns}.NativeAtom[int32](integer) != 42 {{ panic(\"integer box payload changed\") }}\n\
                 \ttext := {main}.EchoBox({text_box}(&kioBox{{value: {ns}.Atom(\"box-value\")}})).UnsafeNative().(*kioBox).value\n\
                 \tif {ns}.NativeAtom[string](text) != \"box-value\" {{ panic(\"string box payload changed\") }}\n\
                 \tfmt.Println(\"host-owned payloads ok\")\n"
            )
        }
        ExportDriver::GenericNominalOpaqueRoundtrip => {
            let main = module("main");
            let wrapped = type_handle(&main, "Wrapped");
            let number = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
            let number_index = format!("{ns}.Index_testapi__I32[{number}]");
            let nominal = format!("{ns}.Wrapped[{number_index}]");
            let boxed = go_parametric_host_from_native_at(
                ns,
                HostTypeIdentity::new("testapi", "Box"),
                &nominal,
            );
            format!(
                r#"
    var wrapped {nominal} = {wrapped}.Mk(pkg.Testapi.I32View().Prepare(1037))
    hostBox := {boxed}(&kioBox{{value: {wrapped}.View[{number_index}]().Prepare(wrapped).Erase()}})
    fmt.Println({main}.Read(hostBox) - 1000)
    made := {main}.Make(1061)
    fmt.Println({main}.Read(made) - 1000)
    extracted := made.UnsafeNative().(*kioBox).value
    fmt.Println({main}.Unwrap({wrapped}.View[{number_index}]().Native(extracted)) - 1000)
"#
            )
        }
        ExportDriver::OpaqueProductRoundtrip => {
            let main = module("main");
            let number = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
            let pair = format!("{ns}.Product[{number}, {number}]");
            let boxed = go_parametric_host_from_native_at(
                ns,
                HostTypeIdentity::new("testapi", "Box"),
                &pair,
            );
            format!(
                r#"
    pair := {pair}{{F0: 11, F1: 17}}
    hostBox := {boxed}(&kioBox{{value: {main}.DirectValueTypeArgument1View().Prepare(pair).Erase()}})
    for _, result := range []{pair}{{{main}.Direct(hostBox), {main}.Relayed(hostBox)}} {{ fmt.Println(result.F0, result.F1) }}
    kioBoxed := {main}.Make()
    native := {main}.DirectValueTypeArgument1View().Native(kioBoxed.UnsafeNative().(*kioBox).value)
    if native.F0 != 31 || native.F1 != 37 {{ panic("native product extraction changed") }}
    for _, result := range []{pair}{{{main}.Direct(kioBoxed), {main}.Relayed(kioBoxed)}} {{ fmt.Println(result.F0, result.F1) }}
"#
            )
        }
        ExportDriver::OpaqueCompoundRoundtrip => {
            let main = module("main");
            let number = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
            let sum = format!("{ns}.ReadSumArg0TypeArg0[{number}]");
            let boxed = |index: &str| {
                go_parametric_host_from_native_at(
                    ns,
                    HostTypeIdentity::new("testapi", "Box"),
                    index,
                )
            };
            let sum_box = boxed(&sum);
            let callback_box = boxed(&format!("{ns}.CallArg0TypeArg0[{number}]"));
            let pair = format!("{ns}.Product[{number}, {number}]");
            let nominal_box = boxed(&pair);
            let left = sum_constructor(&sum, 0);
            let right = sum_constructor(&sum, 1);
            let wrapped = type_handle(&main, "Wrapped");
            format!(
                r#"
    left := {left}({number}(19))
    right := {right}({ns}.Unit{{}})
    fmt.Println({main}.ReadSum({sum_box}(&kioBox{{value: {main}.ReadSumValueTypeArgument1View().Prepare(left).Erase()}})))
    fmt.Println({main}.ReadSum({sum_box}(&kioBox{{value: {main}.ReadSumValueTypeArgument1View().Prepare(right).Erase()}})))
    fmt.Println({main}.ReadSum({main}.MakeSum()))
    fmt.Println({main}.ReadSum({main}.MakeEmpty()))
    calls := 0
    step := func(value {number}) {number} {{ calls++; fmt.Println("call"); return value + 1 }}
    hostBox := {callback_box}(&kioBox{{value: {main}.CallValueCallbackView().Prepare(step).Erase()}})
    if calls != 0 {{ panic("callback ran during preparation") }}
    fmt.Println({main}.Call(hostBox, {number}(31)))
    fmt.Println({main}.Call(hostBox, {number}(43)))
    if calls != 2 {{ panic("callback invocation count changed") }}
    kioCallable := {main}.MakeCallable()
    nativeStep := {main}.CallValueCallbackView().Native(kioCallable.UnsafeNative().(*kioBox).value)
    if nativeStep({number}(61)) != {number}(61) {{ panic("native callable extraction changed") }}
    fmt.Println({main}.Call(kioCallable, {number}(47)))
    nativeNominal := {wrapped}.Mk({pair}{{F0: 41, F1: 43}})
    hostNominal := {nominal_box}(&kioBox{{value: {wrapped}.View().Prepare(nativeNominal).Erase()}})
    for _, value := range []{pair}{{{main}.ReadNominal(hostNominal), {main}.ReadNominal({main}.MakeNominal())}} {{ fmt.Println(value.F0, value.F1) }}
"#
            )
        }
        // Products use native positional fields. DispatchLeft accepts an
        // unnamed sum, while Classify and EchoSum share the source Wide_sum
        // alias and its constructors and case types.
        ExportDriver::StructuralRoundtrip => {
            let main = module("main");
            let number = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
            let text = selection.host_type(HostTypeIdentity::new("testapi", "String"));
            let dispatch = format!(
                "{ns}.DispatchLeftArg0{}",
                selection.testapi_arguments(["I32", "String"])
            );
            let wide_arguments = selection.testapi_arguments([
                "I8", "I16", "I32", "I64", "U8", "U16", "U32", "U64", "Bool", "String",
            ]);
            let wide_sum = format!("{ns}.WideSum{wide_arguments}");
            let dispatch_0 = sum_constructor(&dispatch, 0);
            let dispatch_1 = sum_constructor(&dispatch, 1);
            let classify_0 = sum_constructor(&wide_sum, 0);
            let classify_4 = sum_constructor(&wide_sum, 4);
            let classify_9 = sum_constructor(&wide_sum, 9);
            let samples = [
                (0, "int8(-101)"),
                (1, "int16(-12345)"),
                (2, "int32(-123456789)"),
                (3, "int64(-9007199254740993)"),
                (4, "uint8(201)"),
                (5, "uint16(54321)"),
                (6, "uint32(3456789012)"),
                (7, "uint64(18014398509481987)"),
                (8, "false"),
                (8, "true"),
                (9, "\"sum-value\""),
            ]
            .into_iter()
            .map(|(arm, value)| format!("{}({value})", sum_constructor(&wide_sum, arm)))
            .collect::<Vec<_>>()
            .join(", ");
            let payload_arms = (1..=10)
                .map(|case| {
                    format!(
                        "\t\tcase {ns}.WideSumCase{case}{wide_arguments}:\n\
                         \t\t\tpayload = value.Value()\n"
                    )
                })
                .collect::<String>();
            format!(
                "\tq := {main}.PairSwap({ns}.Product[{number}, {text}]{{F0: 42, F1: \"hello\"}})\n\
                 \tfmt.Println(q.F0, q.F1)\n\
                 \tfmt.Println({main}.DispatchLeft({dispatch_0}(7)))\n\
                 \tfmt.Println({main}.DispatchLeft({dispatch_1}(\"from-sum\")))\n\
                 \trotated := {main}.Rotate({ns}.RotateArg0[{number}]{{F0: 1, F1: 2, F2: 3, F3: 4, F4: 5, F5: 6, F6: 7, F7: 8, F8: 9, F9: 10, F10: 11, F11: 12}})\n\
                 \tfmt.Println(rotated.F0, rotated.F1, rotated.F11)\n\
                 \tfmt.Println({main}.Classify({classify_0}(int8(1))))\n\
                 \tfmt.Println({main}.Classify({classify_4}(uint8(5))))\n\
                 \tfmt.Println({main}.Classify({classify_9}(\"ten\")))\n\
                 \tfirst := {main}.ChooseFirst()\n\
                 \tfmt.Println({main}.Classify(first))\n\
                 \tmiddle := {main}.ChooseMiddle()\n\
                 \tfmt.Println({main}.Classify(middle))\n\
                 \tlast := {main}.ChooseLast()\n\
                 \tfmt.Println({main}.Classify(last))\n\
                 \tfor _, sample := range []{wide_sum}{{{samples}}} {{\n\
                 \t\treturned := {main}.EchoSum(sample)\n\
                 \t\tvar payload any\n\
                 \t\tswitch value := returned.Case().(type) {{\n{payload_arms}\
                 \t\tdefault:\n\
                 \t\t\tpanic(\"export-structural-roundtrip: foreign sum arm\")\n\
                 \t\t}}\n\
                 \t\tfmt.Println({main}.Classify(returned), payload)\n\
                 \t}}\n"
            )
        }
        // `pack(I32, String) -> Tagged` (Out) and `first_or(I32, Tagged) ->
        // I32` (In), exported in `testapi/main`, where `Tagged = Pr | .`
        // and `Pr` is a newtype over `(I32 & String)`. Chaining them
        // round-trips a sum-arm-over-a-newtype-over-a-product across the
        // boundary; the In conversion of `Tagged` reads the `Pr` arm's typed
        // product facade rather than an erased `any` payload. The
        // recovered first field prints as `7`.
        ExportDriver::NewtypeSumRoundtrip => {
            let main = module("main");
            format!("\tfmt.Println({main}.FirstOr(0, {main}.Pack(7, \"hi\")))\n")
        }
        // `bump(Wrap) -> Wrap` exported in `testapi/main`, where `Wrap`
        // is a bare scalar-payload newtype (`type { Wrap: I32 }`). The Go
        // facade exposes the bare scalar payload directly, so the
        // export takes / returns the raw `int32` payload directly
        // (`Bump(int32) int32`). Round-trip `7` through it; it prints as
        // `7`.
        ExportDriver::NewtypeScalarRoundtrip => {
            let main = module("main");
            format!("\tfmt.Println({main}.Bump(7))\n")
        }
        ExportDriver::NewtypeIgnoredArgumentRoundtrip => {
            let main = module("main");
            format!(
                "\tvar wrapped int32 = {main}.FromI32(7)\n\
                 \tfmt.Println({main}.ToI32(wrapped))\n"
            )
        }
        ExportDriver::RecursiveNewtypeBoundary => {
            let main = module("main");
            let root = type_handle(&main, "Root");
            format!(
                "\tpayload := {main}.BasePayload()\n\
                 \troot := {root}.Mk(payload)\n\
                 \tkept := {main}.Keep(root)\n\
                 \tprojected := {root}.Get(kept)\n\
                 \tfmt.Println({main}.AcceptPayload(projected))\n"
            )
        }
        ExportDriver::NewtypeVisibilityFacade => {
            let i32_type = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
            let types = module("types");
            let left = module("left");
            let right = module("right");
            let constructor_only = type_handle(&types, "Constructor_only");
            let projector_only = type_handle(&types, "Projector_only");
            let both_public = type_handle(&types, "Both_public");
            let left_shared = type_handle(&left, "Shared");
            let right_shared = type_handle(&right, "Shared");
            let constructor_pair = type_handle(&types, "Constructor_pair");
            let projector_pair = type_handle(&types, "Projector_pair");
            let constructor_generic = type_handle(&types, "Constructor_generic");
            let projector_generic = type_handle(&types, "Projector_generic");
            let packed_function = type_handle(&types, "Packed_function");
            let existential_unit = type_handle(&types, "Existential_unit");
            let existential_empty = type_handle(&types, "Existential_empty");
            let recursive_both = type_handle(&types, "Recursive_both");
            let recursive_constructor = type_handle(&types, "Recursive_constructor");
            let recursive_projector = type_handle(&types, "Recursive_projector");
            let constructor_spread = type_handle(&types, "Constructor_spread");
            let projector_spread = type_handle(&types, "Projector_spread");
            let existential_spread = type_handle(&types, "Existential_spread");
            let recursive_existential = type_handle(&types, "Recursive_existential_function");
            let visible_comptime_outer = type_handle(&types, "Visible_comptime_outer");
            let constructor_pair_arg = format!("{ns}.Product[{i32_type}, {i32_type}]");
            let packed_function_arg = format!("{ns}.Product[{i32_type}, {i32_type}]");
            let spread_pair = format!("{ns}.Product[{i32_type}, {ns}.Value]");
            let constructor_spread_stage =
                format!("{ns}.NewConstructorSpreadStage{root_arguments}");
            let existential_spread_arg =
                format!("func() func({ns}.Product[{ns}.Value, {ns}.Value]) {ns}.Value");
            format!(
                "\tvar inputA {i32_type} = 11\n\
             \ta := {types}.MakeA(inputA)\n\
             \tvar outA {i32_type} = {types}.ReadA(a)\n\
             \tfmt.Println(outA)\n\
             \tvar inputB {i32_type} = 22\n\
             \tb := {types}.MakeB(inputB)\n\
             \tvar outB {i32_type} = {types}.ReadB(b)\n\
             \tfmt.Println(outB)\n\
             \tvar inputC {i32_type} = 33\n\
             \tc := {constructor_only}.Mk(inputC)\n\
             \tvar outC {i32_type} = {types}.ReadConstructorOnlyValue(c)\n\
             \tfmt.Println(outC)\n\
             \tvar inputP {i32_type} = 44\n\
             \tp := {types}.MakeProjectorOnlyValue(inputP)\n\
             \tvar outP {i32_type} = {projector_only}.Get(p)\n\
             \tfmt.Println(outP)\n\
             \tvar inputBoth {i32_type} = 55\n\
             \tboth := {both_public}.Mk(inputBoth)\n\
             \tvar outBoth {i32_type} = {both_public}.Get(both)\n\
             \tfmt.Println(outBoth)\n\
             \tvar inputLeft {i32_type} = 66\n\
             \tleftValue := {left}.Make(inputLeft)\n\
             \tvar outLeft {i32_type} = {left_shared}.Get({left_shared}.Mk({left}.Read(leftValue)))\n\
             \tfmt.Println(outLeft)\n\
             \tvar inputRight {i32_type} = 77\n\
             \trightValue := {right}.Make(inputRight)\n\
             \tvar outRight {i32_type} = {right_shared}.Get({right_shared}.Mk({right}.Read(rightValue)))\n\
             \tfmt.Println(outRight)\n\
             \tconstructorPairValue := {constructor_pair}.Mk({constructor_pair_arg}{{F0: {i32_type}(81), F1: {i32_type}(82)}})\n\
             \tconstructorPairOut := {types}.ReadConstructorPairValue(constructorPairValue)\n\
             \tfmt.Println(constructorPairOut.F0, constructorPairOut.F1)\n\
             \tprojectorPairValue := {types}.MakeProjectorPairValue(constructorPairOut)\n\
             \tprojectorPairOut := {projector_pair}.Get(projectorPairValue)\n\
             \tfmt.Println(projectorPairOut.F0, projectorPairOut.F1)\n\
             \tconstructorGenericValue := {constructor_generic}.Mk(pkg.Testapi.I32View().Prepare(85))\n\
             \tfmt.Println(pkg.Testapi.I32View().Unprepare({types}.ReadConstructorGenericValue(constructorGenericValue)))\n\
             \tprojectorGenericValue := {types}.MakeProjectorGenericValue(pkg.Testapi.I32View().Prepare(86))\n\
             \tfmt.Println(pkg.Testapi.I32View().Unprepare({projector_generic}.Get(projectorGenericValue)))\n\
             \tpacked := {packed_function}.Mk(func(pair {packed_function_arg}) {i32_type} {{ return pair.F0 + pair.F1 }})\n\
             \tunpacked := {packed_function}.Get(packed)\n\
             \tfmt.Println(unpacked(constructorPairOut))\n\
             \texistential := {types}.MakeExistentialUnitValue()\n\
             \tfmt.Println({ns}.NativeAtom[int32]({existential_unit}.Get(existential, func() func({ns}.Value) {ns}.Value {{ return func(_ {ns}.Value) {ns}.Value {{ return {ns}.Atom(int32(89)) }} }})))\n\
             \texistentialEmptyValue := {types}.MakeExistentialEmptyValue()\n\
             \tfmt.Println({ns}.NativeAtom[int32]({existential_empty}.Get(existentialEmptyValue, func() func() {ns}.Value {{ return func() {ns}.Value {{ return {ns}.Atom(int32(90)) }} }})))\n\
             \trecursiveBothValue := {recursive_both}.Mk({types}.RecursiveBothBasePayload())\n\
             \tfmt.Println({types}.RecursiveBothPayloadIsBase({recursive_both}.Get(recursiveBothValue)))\n\
             \trecursiveConstructorValue := {recursive_constructor}.Mk({types}.RecursiveConstructorBasePayload())\n\
             \tfmt.Println({types}.RecursiveConstructorPayloadIsBase({types}.ReadRecursiveConstructorValue(recursiveConstructorValue)))\n\
             \trecursiveProjectorValue := {types}.MakeRecursiveProjectorBase()\n\
             \tfmt.Println({types}.RecursiveProjectorPayloadIsBase({recursive_projector}.Get(recursiveProjectorValue)))\n\
             \tinputs := []{i32_type}{{}}\n\
             \tconstructed := {constructor_spread}.Mk({constructor_spread_stage}(StubHost{{}}, func() func({spread_pair}) {i32_type} {{ return func(pair {spread_pair}) {i32_type} {{ inputs = append(inputs, pair.F0); return pair.F0 + 3 }} }}))\n\
             \tif {types}.InvokeConstructorSpreadI32(constructed, 101) != 104 || {types}.InvokeConstructorSpreadUnit(constructed, 102) != 105 || len(inputs) != 2 || inputs[0] != 101 || inputs[1] != 102 {{ panic(\"constructor callback changed\") }}\n\
             \tprojected := {projector_spread}.Get({types}.MakeProjectorSpreadValue())\n\
             \tif projected.Invoke()({spread_pair}{{F0: 111, F1: {ns}.Atom({i32_type}(1))}}) != 111 || projected.Invoke()({spread_pair}{{F0: 112, F1: {ns}.Atom({ns}.Unit{{}})}}) != 112 {{ panic(\"projector callback changed\") }}\n\
             \tspreadOpens, recursiveOpens := 0, 0\n\
             \topenedSpread := {existential_spread}.Get({types}.MakeExistentialSpreadValue(), func() func({existential_spread_arg}) {ns}.Value {{ return func(_ {existential_spread_arg}) {ns}.Value {{ spreadOpens++; return {ns}.Atom(int32(91)) }} }})\n\
             \topenedRecursive := {recursive_existential}.Get({types}.MakeRecursiveExistentialFunctionValue(), func() func(func({ns}.Value) {ns}.RecursiveExistentialFunction) {ns}.Value {{ return func(_ func({ns}.Value) {ns}.RecursiveExistentialFunction) {ns}.Value {{ recursiveOpens++; return {ns}.Atom(int32(92)) }} }})\n\
             \tif {ns}.NativeAtom[int32](openedSpread) != 91 || {ns}.NativeAtom[int32](openedRecursive) != 92 || spreadOpens != 1 || recursiveOpens != 1 {{ panic(\"existential continuation count changed\") }}\n\
             \tinner := {visible_comptime_outer}.Get({types}.MakeVisibleComptimeOuterBase())\n\
             \t_ = {visible_comptime_outer}.Get({visible_comptime_outer}.Mk(inner))\n"
            )
        }
        // `make(String, I32, I32) -> Outer` exported in `testapi/main`,
        // where the label-minted `Inner` wraps `(I32 & I32)` and `Outer`
        // wraps `(String & Inner)`. The Go facade instantiates one generic
        // product shell per nesting level, retaining positional `F<k>` fields
        // for the plain slots and the bare newtype name for the nested slot.
        // Read all three leaf slots; the nested named-product return is the
        // nested-binder regression shape.
        ExportDriver::CompoundInputOnce => {
            let main = module("main");
            let arguments = selection.testapi_arguments(["I32", "String"]);
            let callback_result = go_role_product(
                ns,
                selection,
                HostRoleRef::new("testapi", "I32", RoleFixture::I32),
                HostRoleRef::new("testapi", "String", RoleFixture::String),
            );
            format!(
                r#"    direct := {main}.Direct()
    fmt.Println(direct.F0)
    fmt.Println(direct.F1)
    callback := {main}.Callback(func() {callback_result} {{
        fmt.Println("callback")
        return {callback_result}{{F0: 9, F1: "callback-value"}}
    }})
    fmt.Println(callback.F0)
    fmt.Println(callback.F1)
    outer := {main}.EchoOuter({main}.MakeOuter("nest", 11, 13))
    fmt.Println(outer.F0)
    fmt.Println(outer.Inner.F0)
    fmt.Println(outer.Inner.F1)
    for _, choice := range []{ns}.EchoChoiceResult{arguments}{{{main}.First(17), {main}.Middle(19, 23), {main}.Last("choice", 29, 31)}} {{
        switch value := {main}.EchoChoice(choice).Case().(type) {{
        case {ns}.EchoChoiceResultCase1{arguments}:
            fmt.Println(value.Value())
        case {ns}.EchoChoiceResultInner{arguments}:
            inner := value.Value()
            fmt.Println(inner.F0)
            fmt.Println(inner.F1)
        case {ns}.EchoChoiceResultOuter{arguments}:
            outer := value.Value()
            fmt.Println(outer.F0)
            fmt.Println(outer.Inner.F0)
            fmt.Println(outer.Inner.F1)
        default:
            panic("compound-input-once: foreign sum arm")
        }}
    }}
    fmt.Println({main}.EchoText("atomic"))
"#
            )
        }
        ExportDriver::NestedProductRoundtrip => {
            let main = module("main");
            format!(
                "\to := {main}.Make(\"nest\", 7, 9)\n\
                 \tfmt.Println(o.F0)\n\
                 \tfmt.Println(o.Inner.F0)\n\
                 \tfmt.Println(o.Inner.F1)\n"
            )
        }
        ExportDriver::CurriedFacade => {
            let main = module("main");
            format!(
                "\tfmt.Println({main}.Pick(\"ku\", \"rz\"))\n\tfmt.Println({main}.Last(1, 2, 3))\n"
            )
        }
        ExportDriver::NestedCurriedRoundtrip => {
            let api = module("api");
            format!(
                "\tjoin := func(left string) func(string) string {{\n\
                 \t\treturn func(right string) string {{ return left + \"/\" + right }}\n\
                 \t}}\n\
                 \tviaHost := {api}.ViaHost(join)\n\
                 \tfmt.Println(\"via host:\", viaHost(\"env-left\")(\"env-right\"))\n\
                 \troundExport := {api}.RoundExport(join)\n\
                 \tfmt.Println(\"round export:\", roundExport(\"export-left\")(\"export-right\"))\n"
            )
        }
        ExportDriver::TypeOnlyRoundtrip => {
            let main = module("main");
            format!(
                r#"    fmt.Println("ready")
    direct := {main}.Direct[string]()
    fmt.Println("specialized")
    fmt.Println(direct("direct-string"))
    integer := {main}.Direct[int32]()
    fmt.Println("specialized-again")
    fmt.Println(integer(42))
    delayed := {main}.Delayed[string]()
    fmt.Println("unit-called")
    fmt.Println(delayed("unit-string"))
    fmt.Println({main}.Ordinary("ordinary-string"))
    {main}.Phantom[string]()
    fmt.Println("phantom-called")
    {main}.PhantomUnit[string]()
    fmt.Println("phantom-unit-called")
    poly := {main}.Poly[string]()
    fmt.Println("poly-returned")
    fmt.Println({ns}.NativeAtom[string](poly.Invoke()({ns}.Atom("poly-string"))))
    fmt.Println({ns}.NativeAtom[int32](poly.Invoke()({ns}.Atom(int32(73)))))
"#
            )
        }
        ExportDriver::HostSubstitutedUnitCallback => {
            let api = module("api");
            format!(
                "\tfmt.Println({api}.ViaHost(func(_ {ns}.Unit) string {{ return \"callback\" }}))\n"
            )
        }
        ExportDriver::ReturnedForallCallByValue => format!("\t{}.Main()\n", module("main")),
        ExportDriver::ReturnedForallHostFailure => {
            let main = module("main");
            format!(
                "\t{main}.Main()\n\
                 \trunReturnedForallAgain(func() {{ _ = {main}.Main() }})\n"
            )
        }
        ExportDriver::PublicWordNames => {
            let count = selection.host_type(HostTypeIdentity::new("word_api", "Count_value"));
            let word_api = format!("{root_ns}.WordApi");
            let word_nodes = format!("{word_api}.WordNodes");
            format!(
                "\tfmt.Println({word_api}.ReadWord___())\n\
                 \tfmt.Println({word_api}.ReadWord())\n\
                 \tfmt.Println({word_api}.ReadWord____())\n\
                 \tfmt.Println({word_api}.ReadWord_())\n\
                 \tfmt.Println({word_api}.ReadWord__())\n\
                 \tboxed := {word_nodes}.WordBox__.Mk(pkg.WordApi.CountValueView().Prepare(55))\n\
                 \tfmt.Println(pkg.WordApi.CountValueView().Unprepare({word_nodes}.WordBox__.Get(boxed)))\n\
                 \tfmt.Println(pkg.WordApi.CountValueView().Unprepare({word_nodes}.KeepWord(pkg.WordApi.CountValueView().Prepare(66))))\n\
                 \tpair := {word_api}.KeepPair({ns}.KeepPairArg0[{count}]{{KioKey_B13__uWordBox_u_u: 77, KioKey_Q2_M7_wordApiM10_otherNodesN13__uWordBox_u_u: 88}})\n\
                 \tfmt.Println(pair.KioKey_B13__uWordBox_u_u)\n\
                 \tfmt.Println(pair.KioKey_Q2_M7_wordApiM10_otherNodesN13__uWordBox_u_u)\n"
            )
        }
        ExportDriver::FacadeSelectorCollisions => {
            let api = module("api");
            let foo_module = module("foo");
            let foo_bar = module("foo_bar");
            let i = module("i");
            let host = module("host");
            let mod_api_value = module("mod_api_value");
            let bar_module = go_nested_module_selector("bar");
            let child_module = format!("{api}.{}", go_nested_module_selector("child"));
            let child_type = format!("{api}.Child__");
            format!(
                "\t{api}.Pkg()\n\
                 \t{api}.Value()\n\
                 \t{host}.Value()\n\
                 \t{mod_api_value}.Value()\n\
                 \tfmt.Println({foo_module}.{bar_module}.Value(9, 1))\n\
                 \tfmt.Println({foo_bar}.Value(10, 2))\n\
                 \tfmt.Println({i}.Value(41, 1))\n\
                 \t{api}.Child_()\n\
                 \tfmt.Println(\"api.child function\")\n\
                 \t{child_module}.Value()\n\
                 \tfmt.Println(\"api/child module\")\n\
                 \tchild := {child_type}.Mk(30)\n\
                 \t{child_type}.Get(child)\n\
                 \tfmt.Println(\"api.Child type\")\n"
            )
        }
        ExportDriver::ModuleAliasScopeCollision => {
            let a = module("a");
            let b = module("b");
            format!(
                "\taValue := {a}.Make()\n\
                 \t{a}.Consume(aValue)\n\
                 \tbValue := {b}.Make()\n\
                 \t{b}.Consume(bValue)\n"
            )
        }
        ExportDriver::WideCallable => {
            let main = module("main");
            let number = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
            let arguments = (0..WIDE_CALLABLE_SLOT_COUNT)
                .map(|index| index.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let fields = (0..WIDE_CALLABLE_SLOT_COUNT)
                .map(|index| format!("F{index}: {index}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "\tout := {main}.Select({arguments})\n\tfmt.Println(out.F0)\n\tfmt.Println(out.F1)\n\tfmt.Println(out.F2)\n\tcallbackOut := {main}.MakeSelect()({ns}.MakeSelectResultCallbackArg0[{number}]{{{fields}}})\n\tfmt.Println(callbackOut.F0)\n\tfmt.Println(callbackOut.F1)\n\tfmt.Println(callbackOut.F2)\n"
            )
        }
        // The driver selects opaque atoms for the abstract K and R slots.
        ExportDriver::PolyCallbackRoundtrip => {
            let main = module("main");
            format!(
                "\tfmt.Println({ns}.NativeAtom[string]({main}.ApplyVia(func(v {ns}.Prepared[{ns}.AtomIndex[string]]) {ns}.Prepared[{ns}.AtomIndex[string]] {{ return {ns}.PrepareAtom(\"via: \" + {ns}.NativeAtom[string](v.Erase())) }}, {ns}.PrepareAtom(\"apply\")).Erase()))\n\
                 \tfmt.Println({ns}.NativeAtom[int]({main}.ApplyVia(func(v {ns}.Prepared[{ns}.AtomIndex[int]]) {ns}.Prepared[{ns}.AtomIndex[int]] {{ return {ns}.PrepareAtom({ns}.NativeAtom[int](v.Erase()) + 8) }}, {ns}.PrepareAtom(7)).Erase()))\n"
            )
        }
        ExportDriver::TypeRoundtrip => {
            let types = module("types");
            let pair = type_handle(&types, "Pair");
            let text = format!("{ns}.Prepared[{ns}.AtomIndex[string]]");
            let input = format!("{ns}.Product[{text}, {text}]");
            format!(
                "\tboxed := {pair}.Mk({input}{{F0: {ns}.PrepareAtom(\"export-type-left\"), F1: {ns}.PrepareAtom(\"export-type-right\")}})\n\
                 \tout := {pair}.Get(boxed)\n\
                 \tfmt.Println({ns}.NativeAtom[string](out.F0.Erase()))\n\
                 \tfmt.Println({ns}.NativeAtom[string](out.F1.Erase()))\n"
            )
        }
        ExportDriver::Main { .. } | ExportDriver::Coexist => return None,
    };
    Some(body)
}

/// Render one `StubHost` method: the Go signature + a canonical body.
fn render_method(
    m: &TraitMethod,
    kind: &CanonicalKind,
    binding: &HostFnBinding,
    ns: &str,
    selection: &GoHostBindingSelection<'_>,
) -> String {
    let sig = render_method_sig(m);
    let body = render_go_body_for_binding(binding, kind, m, ns, selection);
    let receiver = if matches!(
        binding.body,
        HostFnBodyKind::InstanceMark { .. }
            | HostFnBodyKind::ReturnedForallUnit
            | HostFnBodyKind::ForallStageEffects
    ) {
        "host StubHost"
    } else {
        "StubHost"
    };
    format!("func ({receiver}) {sig} {{\n\t{body}\n}}\n")
}

fn canonical_kind(body: HostFnBodyKind) -> CanonicalKind {
    match body {
        HostFnBodyKind::Print { .. } => CanonicalKind::Print,
        HostFnBodyKind::Eprint { .. } => CanonicalKind::Eprint,
        HostFnBodyKind::Exit { .. } => CanonicalKind::Exit,
        HostFnBodyKind::ReadAsciiLine { .. } => CanonicalKind::ReadAsciiLine,
        HostFnBodyKind::StringConcat { .. } => CanonicalKind::StringConcat,
        HostFnBodyKind::StringEq { .. } => CanonicalKind::StringEq,
        HostFnBodyKind::StringLen { .. } => CanonicalKind::StringLen,
        HostFnBodyKind::StringSlice { .. } => CanonicalKind::StringSlice,
        HostFnBodyKind::StringCodeAt { .. } => CanonicalKind::StringCodeAt,
        HostFnBodyKind::Loop => CanonicalKind::Loop,
        HostFnBodyKind::LoopReentry => CanonicalKind::LoopReentry,
        HostFnBodyKind::NumericToString { value, .. } => CanonicalKind::NumericToString {
            kind: value.fixture.role().to_owned(),
        },
        HostFnBodyKind::BoolToString { .. } => CanonicalKind::BoolToString,
        HostFnBodyKind::PrintI32 { .. } => CanonicalKind::PrintI32,
        HostFnBodyKind::InstanceMark { .. } => CanonicalKind::Custom,
        HostFnBodyKind::StringToInt { .. } => CanonicalKind::StringToInt,
        HostFnBodyKind::Arithmetic { operation, number } => CanonicalKind::Arith {
            op: operation.to_owned(),
            kind: number.fixture.role().to_owned(),
        },
        HostFnBodyKind::FloatArithmetic { operation, number } => CanonicalKind::FloatArith {
            op: operation.to_owned(),
            kind: number.fixture.role().to_owned(),
        },
        HostFnBodyKind::Compare {
            operation, number, ..
        } => CanonicalKind::Cmp {
            cmp: operation.to_owned(),
            kind: number.fixture.role().to_owned(),
        },
        HostFnBodyKind::Array { operation, .. } => CanonicalKind::Array(match operation {
            "make-empty" => ArrayOp::MakeEmpty,
            "make-filled" => ArrayOp::MakeFilled,
            "len" => ArrayOp::Len,
            "get" => ArrayOp::Get,
            "set" => ArrayOp::Set,
            "push" => ArrayOp::Push,
            "pop-back" => ArrayOp::PopBack,
            "swap" => ArrayOp::Swap,
            "clear" => ArrayOp::Clear,
            "clone" => ArrayOp::Clone,
            other => unreachable!("unknown protocol array operation `{other}`"),
        }),
        HostFnBodyKind::MakeScalar { .. } => CanonicalKind::MakeScalar,
        HostFnBodyKind::ScalarOf { value, .. } => CanonicalKind::ScalarOf {
            kind: value.fixture.role().to_owned(),
        },
        HostFnBodyKind::ScalarAs { value, .. } => CanonicalKind::ScalarAs {
            kind: value.fixture.role().to_owned(),
        },
        HostFnBodyKind::ScalarIsTrue { .. } => CanonicalKind::ScalarIsTrue,
        HostFnBodyKind::MakeToken { .. }
        | HostFnBodyKind::TokenValue { .. }
        | HostFnBodyKind::BoxGet { .. }
        | HostFnBodyKind::BoxMake { .. }
        | HostFnBodyKind::CallStep { .. }
        | HostFnBodyKind::DirectSumForallEcho { .. }
        | HostFnBodyKind::MakePairCallback { .. }
        | HostFnBodyKind::MakeStep { .. }
        | HostFnBodyKind::ApplyPoly { .. }
        | HostFnBodyKind::MakePairStructural { .. }
        | HostFnBodyKind::ProducePair { .. }
        | HostFnBodyKind::SumToString { .. }
        | HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot
        | HostFnBodyKind::StagedSecond { .. }
        | HostFnBodyKind::NestedCurriedRoundtrip { .. }
        | HostFnBodyKind::InvokeSubstitutedUnitCallback { .. }
        | HostFnBodyKind::ReturnedForallUnit
        | HostFnBodyKind::ForallStageEffects
        | HostFnBodyKind::SupplyPacked
        | HostFnBodyKind::ObservePacked { .. }
        | HostFnBodyKind::TraceUnit { .. }
        | HostFnBodyKind::StagedUnitCall
        | HostFnBodyKind::UnreachableI32Print { .. } => CanonicalKind::Custom,
    }
}

/// Render the Go body for `m`, honoring the protocol's bespoke host fns
/// (`call_step`, `make_pair`, `make_step`, `apply_poly`, `box_make` /
/// `box_get`, `make_token` / `token_value`, `sum_to_string`) before the
/// canonical-kind dispatch. The bespoke bodies key on the binding's
/// structured body and mirror the Rust runner's semantics. Products are built
/// through their exact generic-struct aliases and named fields. Sums are built
/// through alias-local constructors and inspected through `Case()` plus the
/// exact positional case aliases.
fn render_go_body_for_binding(
    binding: &HostFnBinding,
    kind: &CanonicalKind,
    m: &TraitMethod,
    ns: &str,
    selection: &GoHostBindingSelection<'_>,
) -> String {
    match binding.body {
        HostFnBodyKind::InstanceMark { .. } => {
            "fmt.Printf(\"%s: %d\\n\", host.exchangeLabel, arg0)".to_owned()
        }
        HostFnBodyKind::Print { string } => format!(
            "os.Stdout.WriteString({})",
            selection.role_into_native(string, "arg0")
        ),
        HostFnBodyKind::Eprint { string } => format!(
            "os.Stderr.WriteString({})",
            selection.role_into_native(string, "arg0")
        ),
        HostFnBodyKind::NumericToString { value, string } => {
            let kind = match kind {
                CanonicalKind::NumericToString { kind } => kind,
                _ => unreachable!("numeric-to-string binding must retain its role kind"),
            };
            let value = selection.role_into_native(value, "arg0");
            let rendered = numeric_to_string_expression(kind, &value);
            format!("return {}", selection.role_from_native(string, &rendered))
        }
        HostFnBodyKind::DirectSumForallEcho { .. } => {
            "fmt.Println(\"echo\"); return arg0".to_owned()
        }
        // `call_step(step, seed)` takes a callback with one product parameter.
        HostFnBodyKind::CallStep { i32, string, bool_ } => {
            let arguments =
                selection.arguments_for(&[i32.identity, string.identity, bool_.identity]);
            let string = selection.role_from_native(string, "\"compound-callback\"");
            let bool_ = selection.role_from_native(bool_, "true");
            let input = env_alias(ns, binding.leaf, "arg0_cbarg0", &arguments);
            format!("return arg0({input}{{F0: arg1, F1: {string}, F2: {bool_}}})")
        }
        // `make_pair(build, seed)`: apply the callback (returns `(I32 &
        // String)`) and take the first field.
        HostFnBodyKind::MakePairCallback { .. } => "return arg0(arg1).F0".to_owned(),
        // `make_step(delta)`: return an `I32 -> I32` step closure.
        HostFnBodyKind::MakeStep { i32 } => {
            let number = selection.role_type(i32);
            format!("return func(n {number}) {number} {{ return n + arg0 }}")
        }
        // The package owns one declaration-keyed carrier for `Box(T)`. The
        // fixture keeps its native payload erased, but crosses the public
        // boundary through that exact carrier rather than through `any`.
        HostFnBodyKind::BoxMake { box_type } => format!(
            "return {}(&kioBox{{value: arg0}})",
            go_parametric_host_from_native(ns, box_type)
        ),
        HostFnBodyKind::BoxGet { .. } => "return arg0.UnsafeNative().(*kioBox).value".to_owned(),
        // `make_token(I32) -> Token`: the opaque `Token` erases to `any`,
        // so the token *is* its `I32` payload (boxed to `any` on return).
        HostFnBodyKind::MakeToken { value_i32, .. } => {
            format!("return {}", selection.role_into_native(value_i32, "arg0"))
        }
        // `token_value(Token) -> I32`: unbox the erased payload.
        HostFnBodyKind::TokenValue { value_i32, .. } => format!(
            "return {}",
            selection.role_from_native(value_i32, "arg0.(int32)")
        ),
        // A polymorphic-function newtype crosses as an erased function
        // carrier; hand the exact value back.
        HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot => "return arg0".to_owned(),
        HostFnBodyKind::SupplyPacked => "existentialSupplies++; return supplyPacked()".to_owned(),
        HostFnBodyKind::ObservePacked { .. } => {
            "existentialObservations++; return observePacked(arg0)".to_owned()
        }
        HostFnBodyKind::StagedSecond { .. } => "return arg1".to_owned(),
        HostFnBodyKind::NestedCurriedRoundtrip { .. } => {
            "fmt.Println(\"round host probe:\", arg0(\"host-left\")(\"host-right\"))\n\treturn arg0"
                .to_owned()
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { .. } => {
            format!("return \"host/\" + arg0({ns}.Unit{{}})")
        }
        HostFnBodyKind::ReturnedForallUnit => {
            let stage = format!("{ns}.New{}ResultStage", go_preferred_method(binding.leaf));
            format!(
                "if returnedForallProduced {{\n\t\tfmt.Println(\"throw\")\n\t\tpanic(\"produce failed\")\n\t}}\n\treturnedForallProduced = true\n\tfmt.Println(\"produce\")\n\treturn {stage}(host, func() {ns}.Unit {{ return {ns}.Unit{{}} }})"
            )
        }
        HostFnBodyKind::ForallStageEffects => {
            let stage = format!("{ns}.New{}ResultStage", go_preferred_method(binding.leaf));
            format!(
                "fmt.Println(\"create\")\n\treturn {stage}(host, func() {ns}.Unit {{ fmt.Println(\"apply\"); return {ns}.Unit{{}} }})"
            )
        }
        HostFnBodyKind::TraceUnit { text } => format!("fmt.Println({text:?})"),
        HostFnBodyKind::StagedUnitCall => "fmt.Println(\"staged Unit host call\")".to_owned(),
        // `apply_poly(f)`: feed the rank-n callback an erased `String`
        // carrier and return the (erased) result as a string.
        HostFnBodyKind::ApplyPoly { .. } => {
            format!("return {ns}.NativeAtom[string](arg0.Invoke()({ns}.Atom(\"rank-n\\n\")))")
        }
        // `make_pair(n, s)`: build the `(I32 & String)` product directly.
        HostFnBodyKind::MakePairStructural { i32, string } => {
            let ret = go_role_product(ns, selection, i32, string);
            format!("return {ret}{{F0: arg0, F1: arg1}}")
        }
        HostFnBodyKind::ProducePair { i32, string } => {
            let ret = go_role_product(ns, selection, i32, string);
            format!("fmt.Println(\"direct\")\n\treturn {ret}{{F0: 7, F1: \"direct-value\"}}")
        }
        // `sum_to_string(v)`: inspect the `(I32 | String)` carrier's exact
        // case; arm 0 stringifies the `I32`, arm 1 is the `String`.
        HostFnBodyKind::SumToString { i32, string } => {
            let alias = env_alias(
                ns,
                binding.leaf,
                "arg0",
                &selection.arguments_for(&[i32.identity, string.identity]),
            );
            let (case_0, case_1) = sum_cases(&alias);
            format!(
                "switch c := arg0.Case().(type) {{\n\tcase {case_0}:\n\t\treturn strconv.FormatInt(int64(c.Value()), 10)\n\tcase {case_1}:\n\t\treturn c.Value()\n\tdefault:\n\t\t_ = c\n\t\tpanic(\"sum_to_string: foreign variant\")\n\t}}"
            )
        }
        HostFnBodyKind::Array { array, .. } => match kind {
            CanonicalKind::Array(operation) => {
                let from_native = go_parametric_host_from_native(ns, array);
                render_array_body(operation, m, ns, Some(&from_native))
            }
            _ => unreachable!("array binding must classify as an array operation"),
        },
        HostFnBodyKind::Loop => {
            let cbret = env_alias(ns, binding.leaf, "arg0_cbret", "");
            render_loop_body(&cbret)
        }
        HostFnBodyKind::LoopReentry => {
            let alias = |slot| env_alias(ns, binding.leaf, slot, "");
            let (case_0, case_1) = sum_cases(&alias("arg0_cbret"));
            let pair = format!("{ns}.Product[func({ns}.Value) {ns}.Value, {ns}.Value]");
            let state = &m.arg_types[1];
            let result = &m.ret_type;
            format!(
                "var run func({state}) {result}\n\trun = func(state {state}) {result} {{\n\t\tfor {{\n\t\t\tswitch next := arg0({pair}{{F0: run, F1: state}}).Case().(type) {{\n\t\t\tcase {case_0}:\n\t\t\t\tstate = next.Value()\n\t\t\tcase {case_1}:\n\t\t\t\treturn next.Value()\n\t\t\tdefault:\n\t\t\t\tpanic(\"loop_reentry: foreign step result\")\n\t\t\t}}\n\t\t}}\n\t}}\n\treturn run(arg1)"
            )
        }
        HostFnBodyKind::UnreachableI32Print { .. } => {
            "panic(\"unreachable host function\")".to_owned()
        }
        _ => render_go_body(kind, m, ns),
    }
}

/// Render the Go method signature for `m`. Params are `arg0`, `arg1`, …;
/// a unit return (`()`) has no return clause. Every other type string comes
/// from either an exact declaration binding or a prepared emitted alias.
fn render_method_sig(m: &TraitMethod) -> String {
    let mut params = Vec::with_capacity(m.arg_types.len());
    for (i, ty) in m.arg_types.iter().enumerate() {
        params.push(format!("arg{i} {ty}"));
    }
    let ret_clause = if m.ret_type == "()" {
        String::new()
    } else {
        format!(" {}", m.ret_type)
    };
    format!("{}({}){ret_clause}", m.name, params.join(", "))
}

/// Render a Go expression body for one canonical kind. Mirrors the Rust
/// runner's `render_rust_body`, but emits Go and builds / matches shaped
/// returns through the emitted package's stable aliases.
fn render_go_body(kind: &CanonicalKind, m: &TraitMethod, ns: &str) -> String {
    match kind {
        CanonicalKind::Print => "os.Stdout.WriteString(arg0)".to_owned(),
        CanonicalKind::Eprint => "os.Stderr.WriteString(arg0)".to_owned(),
        CanonicalKind::Exit => {
            "os.Exit(int(clampExit(int64(arg0)))); panic(\"unreachable\")".to_owned()
        }
        CanonicalKind::ReadAsciiLine => render_read_ascii_line(m, ns),
        CanonicalKind::StringLen => "return int32(len(arg0))".to_owned(),
        CanonicalKind::StringSlice => render_string_slice(),
        CanonicalKind::StringCodeAt => render_string_code_at(m, ns),
        CanonicalKind::StringConcat => "return arg0 + arg1".to_owned(),
        CanonicalKind::StringEq => "return arg0 == arg1".to_owned(),
        CanonicalKind::StringToInt => render_string_to_int(m, ns),
        CanonicalKind::BoolToString => "return strconv.FormatBool(arg0)".to_owned(),
        CanonicalKind::PrintI32 => {
            "os.Stdout.WriteString(strconv.FormatInt(int64(arg0), 10))".to_owned()
        }
        CanonicalKind::NumericToString { kind } => numeric_to_string_body(kind),
        CanonicalKind::Arith { op, kind } => int_arith_body(op, kind),
        CanonicalKind::FloatArith { op, .. } => float_arith_body(op),
        CanonicalKind::Cmp { cmp, kind } => cmp_body(cmp, kind),
        CanonicalKind::Loop => unreachable!("loop uses its protocol-owned callback aliases"),
        CanonicalKind::LoopReentry => {
            unreachable!("re-entry uses its protocol-owned callback aliases")
        }
        CanonicalKind::Array(op) => render_array_body(op, m, ns, None),
        CanonicalKind::Custom => format!(
            "panic(\"kio-test-runner-go: no canonical impl for host fn `{}`\")",
            m.name
        ),
        // dyn_load_prime's opaque-scalar surface. The Go runner represents a
        // `Scalar` by boxing the native Go value directly in `any`
        // (`int32` / `float64` / `string` / `bool` are mutually distinct Go
        // types and no two scalar kinds share one, so the box is
        // unambiguous — the dynamic-boxing analogue of the JS runner and of
        // the Rust runner's `__Scalar` enum).
        CanonicalKind::MakeScalar => render_make_scalar_body(),
        // `scalar_of_<kind>(v) -> Scalar`: the typed param is already the
        // native Go value; boxing it to the `any` return *is* the scalar.
        CanonicalKind::ScalarOf { .. } => "return arg0".to_owned(),
        CanonicalKind::ScalarAs { kind } => render_scalar_as_body(kind, m, ns),
        // `scalar_is_true(s) -> Bool`: a bool-shaped scalar yields its
        // truth; any other shape is not true (a well-typed guest never asks).
        CanonicalKind::ScalarIsTrue => {
            "if b, ok := arg0.(bool); ok {\n\t\treturn b\n\t}\n\treturn false".to_owned()
        }
    }
}

/// `make_scalar(text, representation) -> Scalar`. The fixture host maps an
/// exact host-type descriptor to this representation key, which selects the
/// scalar shape used to parse the literal's raw text. Mirrors the Rust runner's
/// `render_make_scalar_body_rust` (`I32`/`Int` → i32, `F64`/`F32` → f64,
/// `String`/`Str` → string, `Bool` → `arg0 == "t"`).
fn render_make_scalar_body() -> String {
    "switch arg1 {\n\
     \tcase \"I32\", \"Int\":\n\
     \t\tn, err := strconv.ParseInt(arg0, 10, 32)\n\
     \t\tif err != nil {\n\t\t\tpanic(\"make_scalar: bad i32\")\n\t\t}\n\
     \t\treturn int32(n)\n\
     \tcase \"F64\", \"F32\":\n\
     \t\tf, err := strconv.ParseFloat(arg0, 64)\n\
     \t\tif err != nil {\n\t\t\tpanic(\"make_scalar: bad f64\")\n\t\t}\n\
     \t\treturn f\n\
     \tcase \"String\", \"Str\":\n\
     \t\treturn arg0\n\
     \tcase \"Bool\":\n\
     \t\treturn arg0 == \"t\"\n\
     \tdefault:\n\
     \t\tpanic(\"make_scalar: unknown representation key \" + arg1)\n\
     \t}"
    .to_owned()
}

/// `scalar_as_<kind>(s) -> . | <Kind>`. Project the boxed native value
/// out of the opaque `Scalar`, or the unit arm on a shape mismatch. The
/// sum is `. | <Kind>` — arm 0 (`_0`) is the absent unit value, arm 1 (`_1`)
/// the present value (the reverse spine order of `string_to_int`'s
/// `<Kind> | .`, so the present value is `_1` here, not `_0`).
fn render_scalar_as_body(kind: &str, m: &TraitMethod, ns: &str) -> String {
    let (new_0, new_1) = sum_constructors(&m.ret_type);
    let go_ty = match kind {
        "i32" => "int32",
        "f64" => "float64",
        "str" => "string",
        "bool" => "bool",
        other => return format!("panic(\"scalar_as_{other}: unsupported kind\")"),
    };
    format!(
        "if v, ok := arg0.({go_ty}); ok {{\n\t\treturn {new_1}(v)\n\t}}\n\treturn {new_0}({ns}.Unit{{}})"
    )
}

fn int_arith_body(op: &str, kind: &str) -> String {
    // i128 / u128 are `*big.Int` — no native operator; compute on big.Int
    // and wrap to the role's width to match the JS BigInt.asIntN /
    // asUintN model. Fixed-width Go integers already wrap on overflow.
    if kind == "i128" || kind == "u128" {
        let signed = kind == "i128";
        let bigop = match op {
            "add" => "Add",
            "sub" => "Sub",
            "mul" => "Mul",
            "div" => "Quo",
            "mod" => "Rem",
            _ => "Add",
        };
        return format!("r := new(big.Int).{bigop}(arg0, arg1)\n\treturn kioWrap128(r, {signed})");
    }
    match op {
        "add" => "return arg0 + arg1".to_owned(),
        "sub" => "return arg0 - arg1".to_owned(),
        "mul" => "return arg0 * arg1".to_owned(),
        "div" => "return arg0 / arg1".to_owned(),
        "mod" => "return arg0 % arg1".to_owned(),
        _ => "return arg0".to_owned(),
    }
}

fn float_arith_body(op: &str) -> String {
    match op {
        "add" => "return arg0 + arg1".to_owned(),
        "sub" => "return arg0 - arg1".to_owned(),
        "mul" => "return arg0 * arg1".to_owned(),
        "div" => "return arg0 / arg1".to_owned(),
        _ => "return arg0".to_owned(),
    }
}

fn cmp_body(cmp: &str, kind: &str) -> String {
    if kind == "i128" || kind == "u128" {
        // `*big.Int` comparison via `Cmp` (-1 / 0 / +1).
        let pred = match cmp {
            "eq" => "== 0",
            "lt" => "< 0",
            "leq" | "le" => "<= 0",
            "gt" => "> 0",
            "geq" | "ge" => ">= 0",
            _ => "== 0",
        };
        return format!("return arg0.Cmp(arg1) {pred}");
    }
    let g = match cmp {
        "eq" => "==",
        "lt" => "<",
        "leq" | "le" => "<=",
        "gt" => ">",
        "geq" | "ge" => ">=",
        _ => "==",
    };
    format!("return arg0 {g} arg1")
}

fn numeric_to_string_body(kind: &str) -> String {
    format!("return {}", numeric_to_string_expression(kind, "arg0"))
}

fn numeric_to_string_expression(kind: &str, value: &str) -> String {
    match kind {
        // f32 widens to f64 before formatting (the JS runner has no f32).
        "f32" => format!("strconv.FormatFloat(float64({value}), 'g', -1, 64)"),
        "f64" => format!("strconv.FormatFloat({value}, 'g', -1, 64)"),
        // i128 / u128 are `*big.Int` — format via its own decimal.
        "i128" | "u128" => format!("({value}).String()"),
        // u64 prints unsigned; the other widths fit int64.
        "u64" => format!("strconv.FormatUint(uint64({value}), 10)"),
        _ => format!("strconv.FormatInt(int64({value}), 10)"),
    }
}

fn render_string_slice() -> String {
    "if arg1 < 0 || arg1 > arg2 || int(arg2) > len(arg0) {\n\t\tfmt.Fprintf(os.Stderr, \"string_slice: invalid range [%d, %d) for len %d\\n\", arg1, arg2, len(arg0))\n\t\tos.Exit(1)\n\t}\n\treturn arg0[arg1:arg2]".to_owned()
}

fn render_string_code_at(m: &TraitMethod, ns: &str) -> String {
    // `Int | .` shaped return — `_0` = the byte value, `_1` = unit.
    let (new_0, new_1) = sum_constructors(&m.ret_type);
    format!(
        "if arg1 < 0 || int(arg1) >= len(arg0) {{\n\t\treturn {new_1}({ns}.Unit{{}})\n\t}}\n\treturn {new_0}(int32(arg0[arg1]))"
    )
}

fn render_string_to_int(m: &TraitMethod, ns: &str) -> String {
    let (new_0, new_1) = sum_constructors(&m.ret_type);
    format!(
        "n, err := strconv.ParseInt(arg0, 10, 32)\n\tif err != nil {{\n\t\treturn {new_1}({ns}.Unit{{}})\n\t}}\n\treturn {new_0}(int32(n))"
    )
}

fn render_read_ascii_line(m: &TraitMethod, ns: &str) -> String {
    let (new_0, new_1) = sum_constructors(&m.ret_type);
    format!(
        "line, ok := kioReadLine()\n\tif !ok {{\n\t\treturn {new_1}({ns}.Unit{{}})\n\t}}\n\treturn {new_0}(line)"
    )
}

/// `loop`: drive the step callback until it returns the exit arm. The
/// step's `s | r` return is the `arg0_cbret` sum; arm `_0` continues
/// (the new state), `_1` exits (the result). `cbret` is the callback
/// result's exact alias, derived from the binding identity.
fn render_loop_body(cbret: &str) -> String {
    let (case_0, case_1) = sum_cases(cbret);
    format!(
        "s := arg1\n\tfor {{\n\t\tswitch step := arg0(s).Case().(type) {{\n\t\tcase {case_0}:\n\t\t\ts = step.Value()\n\t\tcase {case_1}:\n\t\t\treturn step.Value()\n\t\tdefault:\n\t\t\t_ = step\n\t\t\tpanic(\"loop: foreign step result\")\n\t\t}}\n\t}}"
    )
}

/// The first two exact case aliases for a sum-typed boundary alias.
fn sum_cases(alias: &str) -> (String, String) {
    let (base, arguments) = split_go_type_arguments(alias);
    (
        format!("{base}Case1{arguments}"),
        format!("{base}Case2{arguments}"),
    )
}

/// Derive an alias-local sum constructor without naming the facade-global
/// semantic-key helper. `<qualifier>.<alias>` becomes
/// `<qualifier>.New<alias>_<index>`.
fn sum_constructor(alias: &str, index: usize) -> String {
    let (base, arguments) = split_go_type_arguments(alias);
    let case = index + 1;
    match base.rsplit_once('.') {
        Some((qualifier, local)) => {
            format!("{qualifier}.New{local}Case{case}{arguments}")
        }
        None => format!("New{base}Case{case}{arguments}"),
    }
}

fn split_go_type_arguments(alias: &str) -> (&str, &str) {
    alias
        .find('[')
        .map_or((alias, ""), |index| alias.split_at(index))
}

fn go_parametric_host_from_native(ns: &str, identity: HostTypeIdentity) -> String {
    go_parametric_host_from_native_at(ns, identity, &format!("{ns}.KioErasedIndex_S"))
}

fn go_parametric_host_from_native_at(ns: &str, identity: HostTypeIdentity, index: &str) -> String {
    let name = go_preferred_method(identity.leaf);
    format!("{ns}.Unsafe{name}FromNative[{index}]")
}

fn sum_constructors(alias: &str) -> (String, String) {
    (sum_constructor(alias, 0), sum_constructor(alias, 1))
}

fn render_array_body(op: &ArrayOp, m: &TraitMethod, ns: &str, from_native: Option<&str>) -> String {
    // The runner keeps Array's native payload in `*kioArray`. Exact public
    // boundaries wrap that payload in the declaration-keyed carrier; older
    // opaque-only paths can still call this helper without a wrapper.
    // `make_empty` / `make_filled` take no array receiver.
    let recv = if from_native.is_some() {
        "a := arg0.UnsafeNative().(*kioArray)\n\t"
    } else {
        "a := arg0.(*kioArray)\n\t"
    };
    let wrap = |expression: &str| match from_native {
        Some(constructor) => format!("{constructor}({expression})"),
        None => expression.to_owned(),
    };
    match op {
        ArrayOp::MakeEmpty => format!("return {}", wrap("&kioArray{}")),
        ArrayOp::MakeFilled => format!(
            "if arg0 < 0 {{ panic(\"array_make_filled: negative size\") }}\n\ta := &kioArray{{}}\n\tfor i := int32(0); i < arg0; i++ {{ a.v = append(a.v, arg1) }}\n\treturn {}",
            wrap("a")
        ),
        ArrayOp::Len => format!("{recv}return int32(len(a.v))"),
        ArrayOp::Get => format!(
            "{recv}if arg1 < 0 || int(arg1) >= len(a.v) {{ panic(\"array_get: out of bounds\") }}\n\treturn a.v[arg1].({ns}.Value)"
        ),
        ArrayOp::Set => format!(
            "{recv}if arg1 < 0 || int(arg1) >= len(a.v) {{ panic(\"array_set: out of bounds\") }}\n\ta.v[arg1] = arg2"
        ),
        ArrayOp::Push => format!("{recv}a.v = append(a.v, arg1)"),
        ArrayOp::PopBack => {
            let (new_0, new_1) = sum_constructors(&m.ret_type);
            format!(
                "{recv}if len(a.v) == 0 {{ return {new_1}({ns}.Unit{{}}) }}\n\tlast := a.v[len(a.v)-1].({ns}.Value)\n\ta.v = a.v[:len(a.v)-1]\n\treturn {new_0}(last)"
            )
        }
        ArrayOp::Swap => format!(
            "{recv}n := len(a.v)\n\tif arg1 < 0 || int(arg1) >= n || arg2 < 0 || int(arg2) >= n {{ panic(\"array_swap: out of bounds\") }}\n\ta.v[arg1], a.v[arg2] = a.v[arg2], a.v[arg1]"
        ),
        ArrayOp::Clear => format!("{recv}a.v = a.v[:0]"),
        ArrayOp::Clone => format!(
            "{recv}c := &kioArray{{}}\n\tc.v = append(c.v, a.v...)\n\treturn {}",
            wrap("c")
        ),
    }
}

/// Title-case a snake_case module/leaf segment for a Go-exported name
/// (`testapi` → `Testapi`, `my_mod` → `MyMod`). Mirrors the emitter's
/// `title_case`.
fn go_title(s: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for ch in s.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// The runner's backing for the canonical `host type Array[T];`: a
/// pointer-identity slice cell (reference semantics matching JS arrays).
const KIO_ARRAY_DECL: &str = "type kioArray struct{ v []any }\n\n";

/// Stdin line reader backing `read_ascii_line`.
const STDIN_READER_DECL: &str = "var kioStdin = bufio.NewReader(os.Stdin)\n\nfunc kioReadLine() (string, bool) {\n\tline, err := kioStdin.ReadString('\\n')\n\tif len(line) == 0 && err != nil {\n\t\treturn \"\", false\n\t}\n\tline = strings.TrimRight(line, \"\\n\")\n\tline = strings.TrimRight(line, \"\\r\")\n\tfor i := 0; i < len(line); i++ {\n\t\tif line[i] > 127 {\n\t\t\tfmt.Fprintln(os.Stderr, \"read_ascii_line: non-ASCII input\")\n\t\t\tos.Exit(1)\n\t\t}\n\t}\n\treturn line, true\n}\n\n";

/// Clamp an exit code into `0..=125` per `specs/exit-codes.md`.
const CLAMP_EXIT_DECL: &str = "func clampExit(n int64) int64 {\n\tif n < 0 {\n\t\treturn 0\n\t}\n\tif n > 125 {\n\t\treturn 125\n\t}\n\treturn n\n}\n\n";

/// Wrap a `*big.Int` into the 128-bit two's-complement (signed) or
/// modular (unsigned) range, matching JS `BigInt.asIntN(128, …)` /
/// `asUintN(128, …)`. `signed` selects i128 vs u128.
const WRAP128_DECL: &str = "var kioMod128 = new(big.Int).Lsh(big.NewInt(1), 128)\nvar kioHalf128 = new(big.Int).Lsh(big.NewInt(1), 127)\n\nfunc kioWrap128(v *big.Int, signed bool) *big.Int {\n\tr := new(big.Int).Mod(v, kioMod128)\n\tif r.Sign() < 0 {\n\t\tr.Add(r, kioMod128)\n\t}\n\tif signed && r.Cmp(kioHalf128) >= 0 {\n\t\tr.Sub(r, kioMod128)\n\t}\n\treturn r\n}\n\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returned_forall_stage_returns_the_public_unit_shape() {
        for protocol in [
            RunnerProtocol::ReturnedForallCallByValue,
            RunnerProtocol::ReturnedForallHostFailure,
        ] {
            let contract = protocol.contract();
            let selection = GoHostBindingSelection::new(contract);
            let binding = contract
                .host_fns
                .iter()
                .find(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit))
                .expect("returned-forall producer");
            let method = go_method(binding, "fixture", &selection);
            let body = render_go_body_for_binding(
                binding,
                &canonical_kind(binding.body),
                &method,
                "fixture",
                &selection,
            );
            assert!(
                body.contains(
                    "NewProduceResultStage(host, func() fixture.Unit { return fixture.Unit{} })"
                ),
                "{body}"
            );
            assert!(!body.contains("fixture.Value"), "{body}");
            assert!(!body.contains("fixture.Atom"), "{body}");
        }
    }

    #[test]
    fn main_call_uses_the_exact_declaring_module() {
        assert_eq!(go_main_call("main"), "\tpkg.Main.Main()\n");
        assert_eq!(go_main_call("testapi/main"), "\tpkg.Testapi.Main.Main()\n");
        assert_eq!(go_main_call("prog"), "\tpkg.Prog.Main()\n");
        assert_eq!(go_main_call("api"), "\tpkg.Api.Main()\n");
    }

    #[test]
    fn array_runtime_detection_uses_the_exact_fixture_not_the_leaf() {
        let renamed_array = [HostTypeBinding::opaque(
            "collections/internal",
            "Vector",
            1,
            HostTypeFixture::Array,
        )];
        assert!(needs_array_runtime(&renamed_array));

        let misleading_leaf = [HostTypeBinding::opaque(
            "tokens",
            "Array",
            0,
            HostTypeFixture::Token,
        )];
        assert!(!needs_array_runtime(&misleading_leaf));
    }

    #[test]
    fn array_index_slots_use_the_exact_root_binding_not_a_missing_alias() {
        let protocol = RunnerProtocol::parse("testapi-array").expect("known protocol");
        let contract = protocol.contract();
        let selection = GoHostBindingSelection::new(contract);
        let get = contract
            .host_fns
            .iter()
            .find(|binding| {
                matches!(
                    binding.body,
                    HostFnBodyKind::Array {
                        operation: "get",
                        ..
                    }
                )
            })
            .expect("array protocol has get");
        let get = go_array_method(get, "demo", &selection);
        assert_eq!(
            get.arg_types,
            ["demo.Array[demo.KioErasedIndex_S]", "int32"]
        );
        assert_eq!(get.ret_type, "demo.Value");

        let len = contract
            .host_fns
            .iter()
            .find(|binding| {
                matches!(
                    binding.body,
                    HostFnBodyKind::Array {
                        operation: "len",
                        ..
                    }
                )
            })
            .expect("array protocol has len");
        let len = go_array_method(len, "demo", &selection);
        assert_eq!(len.ret_type, "int32");
        assert!(!len.ret_type.contains("Result"));
    }

    #[test]
    fn parameterized_host_storage_uses_the_source_carrier_name() {
        assert_eq!(
            go_parametric_host_from_native("pkg", HostTypeIdentity::new("api", "Box")),
            "pkg.UnsafeBoxFromNative[pkg.KioErasedIndex_S]"
        );
    }

    #[test]
    fn selector_collision_host_pins_readable_and_fallback_role_adapters() {
        let protocol = RunnerProtocol::FacadeSelectorCollisions;
        let selection = GoHostBindingSelection::new(protocol.contract());
        let host = go_host_api_for_protocol(protocol, "fixture", &selection);
        let driver = build_driver(&host, protocol, "fixture", "fixture");

        assert_eq!(
            go_host_type_frame("api/foo_bar", "read_value"),
            "M2_C3_apiC6_fooBarN9_readValue"
        );
        assert_eq!(go_host_type_frame("api", "Box"), "M1_C3_apiN3_Box");

        for method in ["Read", "TestapiFooBarRead", "TestapiIRead"] {
            assert!(
                driver.contains(&format!("func (StubHost) {method}(")),
                "missing host method `{method}` in:\n{driver}"
            );
        }
        for adapter in [
            "I32ToKio",
            "I32FromKio",
            "TestapiFooBarI32ToKio",
            "TestapiFooBarI32ToKio_",
            "TestapiFooBarI32FromKio",
            "TestapiFooBarI32FromKio_",
            "TestapiII32ToKio",
            "TestapiII32FromKio",
        ] {
            assert!(
                driver.contains(&format!("func (StubHost) {adapter}(")),
                "missing role adapter `{adapter}` in:\n{driver}"
            );
        }
    }

    #[test]
    fn rejects_removed_main_entry_option() {
        assert_eq!(run(&["--main-entry=function".to_owned()]), EXIT_USAGE);
    }

    #[test]
    fn loop_signature_keeps_the_exact_function_identity() {
        let binding = HostFnBinding {
            module: "misleading/module",
            leaf: "not_loop",
            body: HostFnBodyKind::Loop,
        };

        let selection = GoHostBindingSelection::new(
            RunnerProtocol::parse("testapi-print")
                .expect("known protocol")
                .contract(),
        );
        let method = go_canonical_method(&binding, "demo", &selection);
        assert_eq!(method.name, "NotLoop");
        assert_eq!(
            method.arg_types,
            vec!["demo.NotLoopArg0".to_owned(), "demo.Value".to_owned(),]
        );
        assert_eq!(method.ret_type, "demo.Value");
        assert!(method.type_params.is_empty());
        assert!(method.where_clause.is_empty());

        let body =
            render_go_body_for_binding(&binding, &CanonicalKind::Loop, &method, "demo", &selection);
        assert!(body.contains("arg0(s).Case().(type)"), "{body}");
        let cbret = "demo.NotLoopArg0CallbackResult";
        let (case_0, case_1) = sum_cases(cbret);
        assert!(body.contains(&format!("case {case_0}:")), "{body}");
        assert!(body.contains(&format!("case {case_1}:")), "{body}");
        assert!(body.contains("step.Value()"), "{body}");

        let reentry = HostFnBinding {
            body: HostFnBodyKind::LoopReentry,
            ..binding
        };
        let method = go_canonical_method(&reentry, "demo", &selection);
        let body = render_go_body_for_binding(
            &reentry,
            &CanonicalKind::LoopReentry,
            &method,
            "demo",
            &selection,
        );
        assert!(
            body.contains(
                "demo.Product[func(demo.Value) demo.Value, demo.Value]{F0: run, F1: state}"
            ),
            "{body}"
        );
    }

    #[test]
    fn unit_host_return_omits_clause_and_uses_the_selected_exact_type() {
        let protocol = RunnerProtocol::parse("testapi-print").expect("known protocol");
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::Print { .. }))
            .expect("testapi-print has print");
        let selection = GoHostBindingSelection::new(contract);
        let method = go_method(binding, "demo", &selection);
        assert_eq!(method.arg_types, vec!["string"]);
        assert_eq!(method.ret_type, "()");
        assert_eq!(render_method_sig(&method), "Print(arg0 string)");
    }

    #[test]
    fn bottom_host_return_uses_erased_value() {
        let contract = RunnerProtocol::TestApiIo.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::Exit { .. }))
            .expect("testapi-io has exit");
        let selection = GoHostBindingSelection::new(contract);
        let method = go_method(binding, "demo", &selection);
        let ret = "demo.Value";

        assert_eq!(method.arg_types, vec!["int32"]);
        assert_eq!(method.ret_type, ret);
        assert_eq!(render_method_sig(&method), "Exit(arg0 int32) demo.Value");
        assert_eq!(
            render_go_body_for_binding(
                binding,
                &canonical_kind(binding.body),
                &method,
                "demo",
                &selection,
            ),
            "os.Exit(int(clampExit(int64(arg0)))); panic(\"unreachable\")"
        );
    }

    #[test]
    fn callback_product_uses_one_exact_product_argument() {
        let protocol = RunnerProtocol::parse("host-callback-roundtrip").expect("known protocol");
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::CallStep { .. }))
            .expect("host-callback-roundtrip has call_step");
        let selection = GoHostBindingSelection::new(contract);
        let method = go_method(binding, "demo", &selection);
        let body = render_go_body_for_binding(
            binding,
            &canonical_kind(binding.body),
            &method,
            "demo",
            &selection,
        );

        assert_eq!(
            method.arg_types[0],
            "demo.CallStepArg0[bool, int32, string]"
        );
        assert_eq!(method.arg_types[1], "int32");
        assert_eq!(method.ret_type, "int32");
        assert_eq!(
            body,
            "return arg0(demo.CallStepArg0CallbackArg0[bool, int32, string]{F0: arg1, F1: \"compound-callback\", F2: true})"
        );
    }

    #[test]
    fn interleaved_direct_roots_use_the_exact_selected_type() {
        let protocol =
            RunnerProtocol::parse("host-interleaved-stage-roundtrip").expect("known protocol");
        let contract = protocol.contract();
        let selection = GoHostBindingSelection::new(contract);
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::StagedSecond { .. }))
            .expect("interleaved protocol has staged_second");
        let method = go_method(binding, "demo", &selection);

        assert_eq!(method.arg_types, vec!["string", "string"]);
        assert_eq!(method.ret_type, "string");
    }

    #[test]
    fn versioned_module_requirement_matches_go_paths() {
        for (path, version) in [
            ("greeter", "v0.0.0"),
            ("example.com/acme/greeter/v2", "v2.0.0"),
            ("example.com/acme/greeter/v12", "v12.0.0"),
            ("example.com/acme/greeter/v2/preview", "v0.0.0"),
            ("gopkg.in/greeter.v1", "v1.0.0"),
            ("gopkg.in/greeter.v3-unstable", "v3.0.0"),
        ] {
            assert_eq!(module_version(path), version, "{path}");
        }
    }

    #[test]
    fn driver_requires_the_public_module_in_its_internal_scope() {
        let artifact = GoArtifact {
            dir: Path::new("unused"),
            module: "example.com/acme/internal/sample/v2".to_owned(),
            manifest: Vec::new(),
        };
        let manifest = driver_manifest(&[("artifact", &artifact)]);
        assert_eq!(
            manifest,
            "module example.com/acme/kiodriver\n\ngo 1.27\n\nrequire example.com/acme/internal/sample/v2 v2.0.0\n\nreplace example.com/acme/internal/sample/v2 => ./artifact\n"
        );
    }

    #[test]
    fn coexist_driver_selects_exact_roots_and_supplies_role_adapters() {
        let driver = build_coexist_driver("example.com/first/v2", "example.com/second");
        assert!(
            driver.contains("firstPackage \"example.com/first/v2\""),
            "{driver}"
        );
        assert!(
            driver.contains("secondPackage \"example.com/second\""),
            "{driver}"
        );

        assert!(
            driver.contains("firstPackage.New[int32, string](hostA{})"),
            "{driver}"
        );
        assert!(
            driver.contains("secondPackage.New[int32, string](hostB{})"),
            "{driver}"
        );
        for receiver in ["hostA", "hostB"] {
            assert!(
                driver.contains(&format!("func ({receiver}) I32ToKio")),
                "{driver}"
            );
            assert!(
                driver.contains(&format!("func ({receiver}) StringFromKio")),
                "{driver}"
            );
        }
    }

    #[test]
    fn forall_keeps_the_root_alias_prefix() {
        let protocol =
            RunnerProtocol::parse("host-poly-function-newtype-roundtrip").expect("known protocol");
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::RoundPicker))
            .expect("host-poly-function-newtype-roundtrip has round_picker");
        let selection = GoHostBindingSelection::new(contract);
        let method = go_method(binding, "demo", &selection);
        let root_arguments = selection.root_arguments();

        assert_eq!(
            method.arg_types,
            vec![env_alias("demo", binding.leaf, "arg0", &root_arguments)]
        );
        assert_eq!(
            method.ret_type,
            env_alias("demo", binding.leaf, "ret", &root_arguments)
        );
        assert!(!method.arg_types[0].contains("_result"));
        assert!(!method.ret_type.contains("_result"));
    }

    #[test]
    fn sum_api_is_derived_only_from_the_exact_alias() {
        let alias = "demo.ReadAsciiLineResult";
        assert_eq!(
            sum_cases(alias),
            (format!("{alias}Case1"), format!("{alias}Case2"))
        );
        assert_eq!(
            sum_constructors(alias),
            (
                "demo.NewReadAsciiLineResultCase1".to_owned(),
                "demo.NewReadAsciiLineResultCase2".to_owned(),
            )
        );
        let generic = "demo.ReadAsciiLineResult[string]";
        assert_eq!(
            sum_cases(generic),
            (
                "demo.ReadAsciiLineResultCase1[string]".to_owned(),
                "demo.ReadAsciiLineResultCase2[string]".to_owned(),
            )
        );
        assert_eq!(
            sum_constructors(generic),
            (
                "demo.NewReadAsciiLineResultCase1[string]".to_owned(),
                "demo.NewReadAsciiLineResultCase2[string]".to_owned(),
            )
        );

        let body = render_loop_body("demo.LoopArg0CallbackResult");
        assert!(body.contains(".Case().(type)"), "{body}");
        assert!(body.contains(".Value()"), "{body}");
    }

    #[test]
    fn structural_export_driver_uses_source_owned_wide_sum() {
        let selection =
            GoHostBindingSelection::new(RunnerProtocol::ExportStructuralRoundtrip.contract());
        let wide_arguments =
            "[bool, int16, int32, int64, int8, string, uint16, uint32, uint64, uint8]";
        let body = render_export_driver(
            ExportDriver::StructuralRoundtrip,
            "pkg.Testapi",
            "demo",
            true,
            &selection,
        )
        .expect("structural driver");

        assert!(
            body.contains("demo.NewDispatchLeftArg0Case1[int32, string](7)"),
            "{body}"
        );
        assert!(
            body.contains(&format!("demo.NewWideSumCase10{wide_arguments}(\"ten\")")),
            "{body}"
        );
        assert!(
            body.contains(&format!("range []demo.WideSum{wide_arguments}")),
            "{body}"
        );
        assert!(
            body.contains(&format!("case demo.WideSumCase10{wide_arguments}:")),
            "{body}"
        );
        assert!(
            body.contains(".PairSwap(demo.Product[int32, string]{F0: 42, F1: \"hello\"})"),
            "{body}"
        );
        assert!(
            body.contains(".Rotate(demo.RotateArg0[int32]{F0: 1, F1: 2, F2: 3, F3: 4, F4: 5, F5: 6, F6: 7, F7: 8, F8: 9, F9: 10, F10: 11, F11: 12})"),
            "{body}"
        );
    }

    #[test]
    fn public_word_names_driver_pins_affixes_and_nested_selectors() {
        let selection = GoHostBindingSelection::new(RunnerProtocol::PublicWordNames.contract());
        let body = render_export_driver(
            ExportDriver::PublicWordNames,
            "pkg",
            "demo",
            false,
            &selection,
        )
        .expect("driver");
        for literal in [
            "pkg.WordApi.ReadWord___()",
            "pkg.WordApi.ReadWord()",
            "pkg.WordApi.ReadWord____()",
            "pkg.WordApi.ReadWord_()",
            "pkg.WordApi.ReadWord__()",
            "pkg.WordApi.WordNodes.WordBox__.Mk(pkg.WordApi.CountValueView().Prepare(55))",
            "pkg.WordApi.WordNodes.WordBox__.Get(boxed)",
            "pkg.WordApi.WordNodes.KeepWord(pkg.WordApi.CountValueView().Prepare(66))",
            "pkg.WordApi.KeepPair(demo.KeepPairArg0",
            "pair.KioKey_B13__uWordBox_u_u",
            "pair.KioKey_Q2_M7_wordApiM10_otherNodesN13__uWordBox_u_u",
        ] {
            assert!(body.contains(literal), "{body}");
        }
    }

    #[test]
    fn type_roundtrip_driver_preserves_the_constructor_product_argument() {
        let selection = GoHostBindingSelection::new(RunnerProtocol::ExportTypeRoundtrip.contract());
        let body = render_export_driver(
            ExportDriver::TypeRoundtrip,
            "pkg.Testapi",
            "demo",
            true,
            &selection,
        )
        .expect("type roundtrip driver");

        assert_eq!(
            body,
            "\tboxed := pkg.Testapi.Types.Pair.Mk(demo.Product[demo.Prepared[demo.AtomIndex[string]], demo.Prepared[demo.AtomIndex[string]]]{F0: demo.PrepareAtom(\"export-type-left\"), F1: demo.PrepareAtom(\"export-type-right\")})\n\
             \tout := pkg.Testapi.Types.Pair.Get(boxed)\n\
             \tfmt.Println(demo.NativeAtom[string](out.F0.Erase()))\n\
             \tfmt.Println(demo.NativeAtom[string](out.F1.Erase()))\n"
        );
    }

    #[test]
    fn newtype_callback_product_uses_one_product_argument() {
        let selection =
            GoHostBindingSelection::new(RunnerProtocol::NewtypeVisibilityFacade.contract());
        let selected_i32 = selection.host_type(HostTypeIdentity::new("testapi", "I32"));
        let body = render_export_driver(
            ExportDriver::NewtypeVisibilityFacade,
            "pkg.Testapi",
            "demo",
            true,
            &selection,
        )
        .expect("newtype facade driver");

        assert!(
            body.contains(&format!(
                "{{F0: {selected_i32}(81), F1: {selected_i32}(82)}})"
            )),
            "{body}"
        );
        assert!(
            body.contains(&format!(") {selected_i32} {{ return pair.F0 + pair.F1 }}")),
            "{body}"
        );
        assert!(body.contains("unpacked(constructorPairOut)"), "{body}");
        assert!(
            body.contains("MakeProjectorPairValue(constructorPairOut)"),
            "{body}"
        );
        assert!(
            body.contains(&format!(
                "func(pair demo.Product[{selected_i32}, {selected_i32}])"
            )),
            "{body}"
        );
    }
}
