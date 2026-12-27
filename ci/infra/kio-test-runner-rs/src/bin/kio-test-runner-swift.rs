//! `kio-test-runner-swift` — pointed at a `kio build swift` output
//! directory, builds the emitted Swift package as a module plus a
//! synthesized host driver that imports it, and reports the exit code.
//!
//! The five module sources live under `Sources` in a SwiftPM package
//! or directly in the output directory for `output source`. The runner
//! synthesizes a `main.swift` driver and compiles in **two `swiftc`
//! steps**, the way a real host builds against a Kio package: the emitted
//! files into the package module `<Ns>` (a `.swiftmodule` + a static
//! `lib<Ns>.a`), then the driver — `import <Ns>` and static-linked
//! against it — into one statically-linked binary. That shape is
//! relocatable (it depends only on the fixed toolchain stdlib runpath,
//! never a tempdir-relative rpath), so it resolves through the shared
//! content-addressed build cache ([`swift_cache`], a one-level adapter
//! over [`build_cache`]): a warm run returns the cached binary, a miss
//! runs the two `swiftc` steps into a staging tempdir. Because the driver
//! is a *separate* module importing the package, an emitter
//! `public`/`internal` slip on any symbol the host reaches fails the
//! driver compile — a real host's fidelity, which the earlier same-module
//! compile could not enforce.
//!
//! The binary is keyed by `{swiftc identity, build flags, all `.swift`
//! source bytes}` — the build flags include the `--profile`-selected
//! `-O<suffix>` (so a `-Onone` binary never aliases a `-O` one) and the
//! `<Ns>` module name. Each `swiftc` step runs with
//! `-file-prefix-map <build-dir>=/kio-build` (swift's umbrella
//! source-path remap), the analogue of go's `-trimpath` / rust's
//! `--remap-path-prefix`; with no debug info swift embeds no build path
//! at any `-O` level, so the remap is belt-and-suspenders. swiftc does
//! stamp a per-invocation random module hash into the binary, so outputs
//! are not byte-reproducible — but the cache content-addresses by
//! *inputs*, so cross-worktree reuse holds. See [`swift_cache`]'s module
//! docs and the runner README § Runner build cache and compiler wrappers
//! for the residual.
//!
//! Artifact identity is supplied independently by the corpus harness. The
//! selected protocol is the sole semantic authority: it supplies the exact
//! host types and functions, native fixtures and bodies, export driver, and
//! execution mode. The runner never reads emitted source to discover or
//! filter semantic members.
//!
//! The driver builds a `StubHost` conforming to the emitted `<Ns>Host`
//! protocol; Swift conformance is checked at compile time, so if the
//! emitted FFI drifts, the `StubHost` stops conforming and `swiftc` fails.
//!
//! The driver uses source declarations under the package's module types
//! and the published Swift `Product` and `Sum` representations. Positional
//! sum alternatives use `._0` and `._1` at each binary level.
//!
//! Exits 0 on success, 1 on a `swiftc` / runtime error; the CLI tier is 2
//! per `specs/exit-codes.md`. A module call to host `exit(n)` propagates
//! `n` through the spawned process's exit code (clamped to 0..=125).

use std::env;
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
#[path = "../swift/bin_cache/mod.rs"]
mod swift_cache;

use artifact_identity::{ArtifactIdentity, ArtifactIdentityArgs};
use canonical::{ArrayOp, CanonicalKind};
use compiler_observer::CompilerObserver;
use host_api::{AssocType, HostApi, TraitMethod, host_name_core, swift_host_type_member};
fn facade_module_selector(source: &str, _root: bool) -> String {
    host_name_core(source)
}

use opt_profile::OptProfile;
use protocol::{
    ExportDriver, HostFnBinding, HostFnBodyKind, HostRoleRef, HostTypeBinding, HostTypeFixture,
    HostTypeIdentity, NUMERIC_LITERAL_SAMPLES, NumericLiteralExpected, ProtocolExecution,
    RoleFixture, RunnerProtocol, WIDE_CALLABLE_SLOT_COUNT,
};
use runner::{EXIT_RUNTIME_FAILURE, EXIT_USAGE, TestRunner};
use runner_cache_env::RunnerCacheConfig;
use swift_cache::{SwiftBuildTree, SwiftCache, swiftc_identity};

/// The effective artifact module name is also the emitted Swift handle.
/// The `coexist` protocol's two-artifact execution (`shared/protocol.rs`
/// § The coexist protocol): each package compiles into its own static
/// module (the independently supplied artifact namespace is `-module-name`),
/// one driver imports
/// both — the maximal-collision shape the namespace rule exists
/// for — and interleaves the calls through positional prefixing hosts. One
/// golden exercises the protocol, so it compiles cold with direct
/// `swiftc` invocations (the bin cache is one-module-shaped).
fn run_coexist(
    dir_a: &Path,
    identity_a: &ArtifactIdentity,
    dir_b: &Path,
    identity_b: &ArtifactIdentity,
    compiler_observer: &CompilerObserver,
    compiler_admission: &compiler_admission::CompilerAdmission,
) -> Result<i32, String> {
    let mod_a = identity_a.namespace.as_str();
    let mod_b = identity_b.namespace.as_str();
    if mod_a == mod_b {
        return Err(format!(
            "coexist requires two distinct package namespaces; both artifacts are `{mod_a}`"
        ));
    }
    let build =
        tempfile::TempDir::new().map_err(|e| format!("cannot create build tempdir: {e}"))?;
    let module_cache = build.path().join(".module-cache");
    let swiftc =
        |args: &[String], input: compiler_admission::NativeCompileInput| -> Result<(), String> {
            let mut command = coexist_swiftc_command(compiler_observer);
            command.args(args).current_dir(build.path());
            let admitted = compiler_admission
                .acquire_native_for(&mut command, input)
                .map_err(|e| format!("acquiring compiler admission: {e}"))?;
            let out = admitted
                .output()
                .map_err(|e| format!("spawning swiftc: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "swiftc {} failed: {}",
                    args.join(" "),
                    compiler_failure::describe(&out)
                ));
            }
            Ok(())
        };
    let mut linked_input = compiler_admission::NativeCompileInput::from_lengths([]);
    for (module, dir) in [(mod_a, dir_a), (mod_b, dir_b)] {
        let mut module_input = compiler_admission::NativeCompileInput::from_lengths([]);
        let mut args: Vec<String> = vec![
            "-Onone".into(),
            "-module-name".into(),
            module.to_string(),
            "-module-cache-path".into(),
            module_cache.display().to_string(),
            "-emit-module".into(),
            "-emit-module-path".into(),
            format!("{module}.swiftmodule"),
            "-emit-library".into(),
            "-static".into(),
            "-o".into(),
            format!("lib{module}.a"),
        ];
        let sources = swift_source_dir(dir, module)?;
        let sources = std::path::absolute(&sources)
            .map_err(|e| format!("resolving {}: {e}", sources.display()))?;
        for file in MODULE_SOURCES {
            let path = sources.join(file);
            let input = fs::metadata(&path)
                .map(|metadata| {
                    compiler_admission::NativeCompileInput::from_lengths([metadata.len()])
                })
                .unwrap_or_else(|_| compiler_admission::NativeCompileInput::unknown());
            module_input = module_input.including(input);
            linked_input = linked_input.including(input);
            args.push(path.display().to_string());
        }
        swiftc(&args, module_input)?;
    }
    let mut driver = format!("import {mod_a}\nimport {mod_b}\n\n");
    for (tag, prefix, module) in [("A", "first", mod_a), ("B", "second", mod_b)] {
        driver.push_str(&format!(
            "struct Host{tag}: {module}Host {{\n    var greeter: Provider{tag} {{ Provider{tag}() }}\n}}\n\nstruct Provider{tag}: {module}Capabilities.Greeter.Host {{\n    typealias Root = Host{tag}\n    typealias I32 = Int32\n    typealias String = Swift.String\n\n    func print(_ arg0: Swift.String) {{\n        Swift.print(\"{prefix}: \" + arg0, terminator: \"\")\n    }}\n}}\n\n"
        ));
    }
    // The structural half of the witness: both packages export the same
    // `pair() -> (I32 & String)` generic product shell. Reading `.head` and `.tail`
    // from both modules in one program proves their independently specialized
    // package surfaces coexist.
    let main = facade_module_selector("main", false);
    driver.push_str(&format!(
        "let pa = {mod_a}::create(host: HostA())\nlet pb = {mod_b}::create(host: HostB())\npa.greeter.{main}.main()\npb.greeter.{main}.main()\npa.greeter.{main}.main()\nvar qa = pa.greeter.{main}.pair()\nprint(\"first pair: \\(qa.head) \\(qa.tail)\")\nlet qb = pb.greeter.{main}.pair()\nprint(\"second pair: \\(qb.head) \\(qb.tail)\")\nqa = pa.greeter.{main}.pair()\nprint(\"first pair: \\(qa.head) \\(qa.tail)\")\n"
    ));
    linked_input = linked_input.with_bytes(driver.len() as u64);
    fs::write(build.path().join("main.swift"), driver)
        .map_err(|e| format!("writing driver: {e}"))?;
    let driver_args: Vec<String> = vec![
        "-Onone".into(),
        "-module-cache-path".into(),
        module_cache.display().to_string(),
        "-I".into(),
        ".".into(),
        "-L".into(),
        ".".into(),
        format!("-l{mod_a}"),
        format!("-l{mod_b}"),
        "main.swift".into(),
        "-o".into(),
        "driver".into(),
    ];
    swiftc(&driver_args, linked_input)?;
    let status = Command::new(build.path().join("driver"))
        .status()
        .map_err(|e| format!("spawning coexist driver: {e}"))?;
    Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
}

fn coexist_swiftc_command(compiler_observer: &CompilerObserver) -> Command {
    compiler_observer.command(std::ffi::OsStr::new("swiftc"), None)
}

const USAGE: &str = "\
Usage: kio-test-runner-swift --package-name <name> [options] <output-dir>
       kio-test-runner-swift --protocol coexist --package-name <first>
           --package-name <second> [options] <first-dir> <second-dir>

Compile and run the Swift module emitted by `kio build swift` and report
the exit code.

Arguments:
  <output-dir>      Root of the SwiftPM package or source output per
                    `specs/backends/swift.md`.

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
                    Optional. Command prepended to the `swiftc`
                    invocation. sccache rejects swiftc, so the swift
                    runner ignores it; the build cache is the
                    acceleration layer.

  KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER
                    Optional internal debug executable placed outermost
                    around each actual `swiftc` compile. The value is one
                    opaque executable, not shell syntax.

  KIO_TEST_RUNNER_CACHE_DISABLE
                    Optional. Set to 1 to disable persistent runner
                    cache behavior and compiler wrappers; the runner
                    uses a fresh temporary cache for the invocation. The
                    debug compiler observer remains active. Empty, unset,
                    or 0 means enabled; any other value is an error.

  KIO_TEST_RUNNER_PROFILE
                    Optional. Optimization profile for the compile:
                    `unoptimized` or `default` (both -Onone; swift's -O
                    costs real compile time, so default stays cheap), or
                    `optimized` (-O). Defaults to `default`. --profile
                    overrides it.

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
  --profile <name>
                    Optimization profile: `unoptimized`, `default`, or
                    `optimized`. Overrides KIO_TEST_RUNNER_PROFILE.
                    The profile feeds the artifact cache key.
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

    let compiler_admission = match compiler_admission::CompilerAdmission::from_env() {
        Ok(admission) => admission,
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
    let coexist = matches!(
        protocol.contract().execution,
        ProtocolExecution::Invoke(ExportDriver::Coexist)
    );
    let expected_packages = if coexist { 2 } else { 1 };
    let identities = match identity_args.resolve("swift", expected_packages) {
        Ok(identities) => identities,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };

    // The coexist protocol is the one two-artifact protocol: exactly two
    // positional output dirs; every other protocol takes exactly one.
    if coexist {
        return match positional.as_slice() {
            [a, b] => match run_coexist(
                Path::new(*a),
                &identities[0],
                Path::new(*b),
                &identities[1],
                &compiler_observer,
                &compiler_admission,
            ) {
                Ok(code) => code,
                Err(e) => {
                    eprintln!("error: executing coexist artifacts: {e}");
                    EXIT_RUNTIME_FAILURE
                }
            },
            _ => {
                eprintln!("error: --protocol coexist takes exactly two <output-dir> arguments");
                EXIT_USAGE
            }
        };
    }

    let dir = match positional.as_slice() {
        [d] => Path::new(*d),
        _ => {
            eprintln!("{USAGE}");
            return EXIT_USAGE;
        }
    };

    let cache_config = match RunnerCacheConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };
    let profile = match OptProfile::resolve(profile_override) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };

    let r = SwiftRunner {
        cache_config,
        compiler_observer,
        compiler_admission,
        protocol,
        profile,
        identity: identities.into_iter().next().unwrap(),
    };
    r.run(dir, protocol)
}

struct SwiftRunner {
    cache_config: RunnerCacheConfig,
    compiler_observer: CompilerObserver,
    compiler_admission: compiler_admission::CompilerAdmission,
    protocol: RunnerProtocol,
    identity: ArtifactIdentity,
    /// The `--profile`-selected optimization level (see [`opt_profile`]);
    /// maps to swiftc's `-Onone` / `-O` and feeds the build cache key.
    profile: OptProfile,
}

impl TestRunner for SwiftRunner {
    fn host_api(&self) -> HostApi {
        swift_host_api_for_protocol(self.protocol)
    }

    fn execute_artifact(
        &self,
        output_dir: &Path,
        host: &HostApi,
        protocol: RunnerProtocol,
    ) -> Result<i32, String> {
        // Artifact identity supplies the module name independently of the
        // emitted source.
        let module = self.identity.namespace.as_str();
        let driver = build_driver(module, host, protocol);

        // Assemble the build tree's `.swift` file set in memory: the
        // emitted `API.swift` / `HostRequirements.swift` / `Values.swift` /
        // `Implementation.swift` / `KioRuntime.swift` plus the synthesized
        // `main.swift` driver. This same set both defines the cache key
        // and is what `produce` writes to disk before `swiftc` — so the
        // keyed and compiled bytes coincide. The emitted files compile
        // into the package module; `main.swift` imports it (§ two-step
        // build in [`swift_cache`]).
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        collect_swift_files(output_dir, module, &mut files)?;
        files.push((PathBuf::from("main.swift"), driver.into_bytes()));
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let swiftc_id = swiftc_identity().map_err(|e| format!("probing swiftc identity: {e}"))?;
        let tree = SwiftBuildTree {
            swiftc_identity: swiftc_id,
            files,
            module_name: module.to_owned(),
            profile: self.profile,
        };

        // Resolve the binary through the shared cache. A warm hit skips
        // `swiftc` entirely; a miss compiles into a staging tempdir and
        // atomic-renames into place.
        //
        // `compiler_wrapper` (typically `sccache`) is deliberately
        // *not* threaded into the `swiftc` invocation: sccache wraps
        // C/C++/rustc-shaped compilers and rejects `swiftc`. Like the JS
        // / go / haskell runners, the swift runner ignores the wrapper.
        // The shared build cache is the runner's acceleration layer here.
        let disabled_cache_temp;
        let (cache_dir, max_bytes, cache_label) = match &self.cache_config {
            RunnerCacheConfig::Persistent {
                cache_dir,
                compiler_wrapper: _,
                max_bytes,
            } => (cache_dir.clone(), *max_bytes, "swift build cache"),
            RunnerCacheConfig::Disabled => {
                disabled_cache_temp = tempfile::TempDir::new()
                    .map_err(|e| format!("cannot create disabled-cache tempdir: {e}"))?;
                (
                    disabled_cache_temp.path().to_path_buf(),
                    None,
                    "disabled-cache temp swift cache",
                )
            }
        };
        let cache = SwiftCache::open(
            cache_dir.clone(),
            None,
            self.compiler_observer.clone(),
            max_bytes,
            self.compiler_admission.clone(),
        )
        .map_err(|e| format!("cannot open {cache_label} at {}: {e}", cache_dir.display()))?;

        let bin_path = cache
            .get_or_compile_bin(&tree)
            .map_err(|e| format!("building Swift bin for {}: {e}", output_dir.display()))?;

        let status = Command::new(&bin_path)
            .status()
            .map_err(|e| format!("spawning driver bin {}: {e}", bin_path.display()))?;
        Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
    }
}

const MODULE_SOURCES: [&str; 5] = [
    "API.swift",
    "HostRequirements.swift",
    "Implementation.swift",
    "KioRuntime.swift",
    "Values.swift",
];

fn swift_source_dir(root: &Path, module: &str) -> Result<PathBuf, String> {
    let manifest = root.join("Package.swift");
    if !manifest
        .try_exists()
        .map_err(|e| format!("checking {}: {e}", manifest.display()))?
    {
        return Ok(root.to_owned());
    }
    let sources = root.join("Sources");
    if artifact_identity::windows_device_stem(module) || module.len() > 255 {
        return Ok(sources);
    }
    Ok(sources.join(module))
}

/// Stage both layouts at the same bare filenames read by `swiftc`, so
/// identical compiler inputs share a binary cache entry.
fn collect_swift_files(
    root: &Path,
    module: &str,
    files: &mut Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let sources = swift_source_dir(root, module)?;
    for file in MODULE_SOURCES {
        let path = sources.join(file);
        let bytes = fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        files.push((PathBuf::from(file), bytes));
    }
    Ok(())
}

// =========================================================================
// Host API construction (Swift-typed).
// =========================================================================

/// The protocol's fixed [`HostApi`], Swift-typed.
fn swift_host_api_for_protocol(protocol: RunnerProtocol) -> HostApi {
    let contract = protocol.contract();
    host_api::project_host_api(
        contract,
        |binding| AssocType {
            name: binding.leaf.to_owned(),
            boundary_name: (!binding.module.is_empty())
                .then(|| swift_host_type_member(binding.module, binding.leaf)),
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
        |binding| swift_method(binding, contract.host_types),
    )
}

fn swift_role_type(role: RoleFixture) -> &'static str {
    match role {
        RoleFixture::I8 => "Int8",
        RoleFixture::I16 => "Int16",
        RoleFixture::I32 => "Int32",
        RoleFixture::I64 => "Int64",
        RoleFixture::I128 => "Int128",
        RoleFixture::U8 => "UInt8",
        RoleFixture::U16 => "UInt16",
        RoleFixture::U32 => "UInt32",
        RoleFixture::U64 => "UInt64",
        RoleFixture::U128 => "UInt128",
        RoleFixture::F32 => "Float",
        RoleFixture::F64 => "Double",
        RoleFixture::Bool => "Bool",
        RoleFixture::String => "String",
    }
}

fn swift_selected_role_type(binding: &HostTypeBinding) -> String {
    format!(
        "KioRunnerSelected_{}",
        swift_host_type_member(binding.module, binding.leaf)
    )
}

fn swift_exact_component(source: &str) -> String {
    source
        .split('/')
        .map(host_api::host_name_core)
        .collect::<Vec<_>>()
        .join("/")
        .replace('_', "_u")
        .replace('/', "_s")
}

fn swift_host_carrier(identity: HostTypeIdentity, args: &[&str]) -> String {
    let owner = identity
        .module
        .split('/')
        .map(runner_type_stem)
        .collect::<Vec<_>>()
        .join(".");
    let name = format!("RunnerPackage.{owner}.{}", runner_type_stem(identity.leaf));
    if args.is_empty() {
        name
    } else {
        format!("{name}<{}>", args.join(", "))
    }
}

fn swift_role_ref_type(role: HostRoleRef, host_types: &[HostTypeBinding]) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::Role(role) => swift_role_type(role).to_owned(),
        HostTypeFixture::SelectedRole(_) => swift_selected_role_type(binding),
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

fn swift_assoc_fixture_type(
    contract: protocol::ProtocolContract,
    assoc: &AssocType,
) -> Option<String> {
    let boundary = assoc.boundary_name.as_deref().unwrap_or(&assoc.name);
    let binding = contract.host_types.iter().find(|binding| {
        let candidate = if binding.module.is_empty() {
            binding.leaf.to_owned()
        } else {
            swift_host_type_member(binding.module, binding.leaf)
        };
        candidate == boundary
    })?;
    match binding.fixture {
        HostTypeFixture::Role(role) => Some(swift_role_type(role).to_owned()),
        HostTypeFixture::SelectedRole(_) => Some(swift_selected_role_type(binding)),
        HostTypeFixture::Token => Some("Int32".to_owned()),
        HostTypeFixture::Scalar => Some("Any".to_owned()),
        HostTypeFixture::Array | HostTypeFixture::Box => None,
    }
}

fn swift_selected_role_decl(binding: &HostTypeBinding, role: RoleFixture) -> String {
    let selected = swift_selected_role_type(binding);
    let native = swift_role_type(role);
    let (protocol, associated, label) = match role {
        RoleFixture::String => (
            "ExpressibleByStringLiteral",
            "StringLiteralType",
            "stringLiteral",
        ),
        RoleFixture::Bool => (
            "ExpressibleByBooleanLiteral, Equatable",
            "BooleanLiteralType",
            "booleanLiteral",
        ),
        RoleFixture::F32 | RoleFixture::F64 => (
            "ExpressibleByFloatLiteral",
            "FloatLiteralType",
            "floatLiteral",
        ),
        RoleFixture::I8
        | RoleFixture::I16
        | RoleFixture::I32
        | RoleFixture::I64
        | RoleFixture::I128
        | RoleFixture::U8
        | RoleFixture::U16
        | RoleFixture::U32
        | RoleFixture::U64
        | RoleFixture::U128 => (
            "ExpressibleByIntegerLiteral",
            "IntegerLiteralType",
            "integerLiteral",
        ),
    };
    format!(
        "struct {selected}: {protocol} {{\n\ttypealias {associated} = {native}\n\tlet value: {native}\n\tinit(_ value: {native}) {{ self.value = value }}\n\tinit({label} value: {native}) {{ self.value = value }}\n}}\n\n"
    )
}

fn swift_method(binding: &HostFnBinding, host_types: &[HostTypeBinding]) -> TraitMethod {
    let member = host_name_core(binding.leaf);
    let method = |args: Vec<String>, ret: String| TraitMethod {
        name: member.clone(),
        type_params: Vec::new(),
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let nominal_identity = |source_type: &str| {
        let ty = format!("RunnerPackage.Testapi.Types.{source_type}");
        method(vec![ty.clone()], ty)
    };
    let role = |role| swift_role_ref_type(role, host_types);
    match binding.body {
        HostFnBodyKind::DirectSumForallEcho { .. } => {
            let ty = "RunnerPackage.Testapi.Api.EchoResult".to_owned();
            method(vec![ty.clone()], ty)
        }
        HostFnBodyKind::CallStep { i32, string, bool_ } => method(
            vec![
                format!(
                    "(Product<{}, Product<{}, {}>>) -> {}",
                    role(i32),
                    role(string),
                    role(bool_),
                    role(i32)
                ),
                role(i32),
            ],
            role(i32),
        ),
        HostFnBodyKind::MakePairCallback { i32, string } => method(
            vec![
                format!(
                    "({}) -> Product<{}, {}>",
                    role(i32),
                    role(i32),
                    role(string)
                ),
                role(i32),
            ],
            role(i32),
        ),
        HostFnBodyKind::MakeStep { i32 } => {
            method(vec![role(i32)], format!("({0}) -> {0}", role(i32)))
        }
        HostFnBodyKind::NestedCurriedRoundtrip { string } => {
            let string = role(string);
            let callback = format!("({string}) -> ({string}) -> {string}");
            method(vec![callback.clone()], callback)
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { text } => {
            method(vec![format!("(KioUnit) -> {}", role(text))], role(text))
        }
        HostFnBodyKind::ReturnedForallUnit | HostFnBodyKind::ForallStageEffects => method(
            Vec::new(),
            "RunnerPackage.Testapi.Main.ProduceResult".to_owned(),
        ),
        HostFnBodyKind::ObservePacked { i32 } => method(
            vec!["RunnerPackage.Testapi.Types.Packed".to_owned()],
            role(i32),
        ),
        HostFnBodyKind::SupplyPacked => {
            method(Vec::new(), "RunnerPackage.Testapi.Types.Packed".to_owned())
        }
        HostFnBodyKind::TraceUnit { .. } => method(Vec::new(), "()".to_owned()),
        HostFnBodyKind::StagedUnitCall => TraitMethod {
            name: member,
            type_params: vec!["KioType_0".to_owned(), "KioType_1".to_owned()],
            arg_types: vec!["KioType_0".to_owned()],
            ret_type: "()".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::BoxMake { box_type } => TraitMethod {
            name: member,
            type_params: vec!["t".to_owned()],
            arg_types: vec!["t".to_owned()],
            ret_type: swift_host_carrier(box_type, &["t"]),
            where_clause: String::new(),
        },
        HostFnBodyKind::ChooseRight { i32 } => {
            let value = format!("KioApply1<F, Product<{0}, {0}>>", role(i32));
            TraitMethod {
                name: member,
                type_params: vec!["F".to_owned()],
                arg_types: vec![value.clone(); 2],
                ret_type: value,
                where_clause: String::new(),
            }
        }
        HostFnBodyKind::BoxGet { box_type } => TraitMethod {
            name: member,
            type_params: vec!["t".to_owned()],
            arg_types: vec![swift_host_carrier(box_type, &["t"])],
            ret_type: "t".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::ApplyPoly { string } => method(
            vec!["RunnerPackage.Testapi.Arith.ApplyPolyF".to_owned()],
            role(string),
        ),
        HostFnBodyKind::MakeToken { value_i32, token } => method(
            vec![role(value_i32)],
            swift_host_type_member(token.module, token.leaf),
        ),
        HostFnBodyKind::TokenValue { token, value_i32 } => method(
            vec![swift_host_type_member(token.module, token.leaf)],
            role(value_i32),
        ),
        HostFnBodyKind::RoundFunctor => {
            nominal_identity("Functor<RunnerPackage.Testapi.Types.BoxConstructor>")
        }
        HostFnBodyKind::RoundMonad => {
            nominal_identity("Monad<RunnerPackage.Testapi.Types.BoxConstructor>")
        }
        HostFnBodyKind::RoundPicker => nominal_identity("PickFirst"),
        HostFnBodyKind::RoundPolyThunk => nominal_identity("PolyThunk"),
        HostFnBodyKind::RoundPolyUnitSlot => nominal_identity("UnitSlot<KioUnit>"),
        HostFnBodyKind::StagedSecond { string } => TraitMethod {
            name: member,
            type_params: vec!["A".to_owned(), "B".to_owned()],
            arg_types: vec![role(string), role(string)],
            ret_type: role(string),
            where_clause: String::new(),
        },
        HostFnBodyKind::MakePairStructural { i32, string } => method(
            vec![role(i32), role(string)],
            format!("Product<{}, {}>", role(i32), role(string)),
        ),
        HostFnBodyKind::ProducePair { i32, string } => method(
            Vec::new(),
            format!("Product<{}, {}>", role(i32), role(string)),
        ),
        HostFnBodyKind::SumToString { i32, string } => method(
            vec![format!("Sum<{}, {}>", role(i32), role(string))],
            role(string),
        ),
        HostFnBodyKind::UnreachableI32Print { i32 } => method(vec![role(i32)], "()".to_owned()),
        _ => swift_canonical_method(binding, host_types),
    }
}

fn swift_canonical_method(binding: &HostFnBinding, host_types: &[HostTypeBinding]) -> TraitMethod {
    let m = |args: Vec<String>, ret: String| TraitMethod {
        name: host_name_core(binding.leaf),
        type_params: Vec::new(),
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let role = |role| swift_role_ref_type(role, host_types);
    match binding.body {
        HostFnBodyKind::Print { string } | HostFnBodyKind::Eprint { string } => {
            m(vec![role(string)], "()".to_owned())
        }
        HostFnBodyKind::PrintI32 { value } | HostFnBodyKind::InstanceMark { value } => {
            m(vec![role(value)], "()".to_owned())
        }
        HostFnBodyKind::Exit { status_i32 } => m(vec![role(status_i32)], "Never".to_owned()),
        HostFnBodyKind::NumericToString { value, string } => m(vec![role(value)], role(string)),
        HostFnBodyKind::BoolToString { bool_, string } => m(vec![role(bool_)], role(string)),
        HostFnBodyKind::StringConcat { string } => {
            m(vec![role(string), role(string)], role(string))
        }
        HostFnBodyKind::StringEq { string, bool_ } => {
            m(vec![role(string), role(string)], role(bool_))
        }
        HostFnBodyKind::StringLen { string, index } => m(vec![role(string)], role(index)),
        HostFnBodyKind::StringSlice { string, index } => {
            m(vec![role(string), role(index), role(index)], role(string))
        }
        HostFnBodyKind::StringCodeAt { string, index } => m(
            vec![role(string), role(index)],
            format!("Sum<{}, KioUnit>", role(index)),
        ),
        HostFnBodyKind::StringToInt { string, int } => {
            m(vec![role(string)], format!("Sum<{}, KioUnit>", role(int)))
        }
        HostFnBodyKind::ReadAsciiLine { string } => {
            m(Vec::new(), format!("Sum<{}, KioUnit>", role(string)))
        }
        HostFnBodyKind::Arithmetic { number, .. }
        | HostFnBodyKind::FloatArithmetic { number, .. } => {
            let native = role(number);
            m(vec![native.clone(), native.clone()], native)
        }
        HostFnBodyKind::Compare { number, bool_, .. } => {
            let native = role(number);
            m(vec![native.clone(), native], role(bool_))
        }
        HostFnBodyKind::Loop => TraitMethod {
            name: host_name_core(binding.leaf),
            type_params: vec!["s".to_owned(), "r".to_owned()],
            arg_types: vec!["(s) -> Sum<s, r>".to_owned(), "s".to_owned()],
            ret_type: "r".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::LoopReentry => TraitMethod {
            name: host_name_core(binding.leaf),
            type_params: vec!["s".to_owned(), "r".to_owned()],
            arg_types: vec![
                "(Product<(s) -> r, s>) -> Sum<s, r>".to_owned(),
                "s".to_owned(),
            ],
            ret_type: "r".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::Array {
            operation, array, ..
        } => swift_array_method(binding.leaf, operation, array),
        HostFnBodyKind::MakeScalar { string, .. } => {
            m(vec![role(string), role(string)], "Any".to_owned())
        }
        HostFnBodyKind::ScalarOf { value, .. } => m(vec![role(value)], "Any".to_owned()),
        HostFnBodyKind::ScalarAs { value, .. } => m(
            vec!["Any".to_owned()],
            format!("Sum<KioUnit, {}>", role(value)),
        ),
        HostFnBodyKind::ScalarIsTrue { bool_, .. } => m(vec!["Any".to_owned()], role(bool_)),
        HostFnBodyKind::MakeToken { .. }
        | HostFnBodyKind::TokenValue { .. }
        | HostFnBodyKind::ChooseRight { .. }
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
        | HostFnBodyKind::ObservePacked { .. }
        | HostFnBodyKind::SupplyPacked
        | HostFnBodyKind::TraceUnit { .. }
        | HostFnBodyKind::StagedUnitCall
        | HostFnBodyKind::UnreachableI32Print { .. } => {
            unreachable!(
                "bespoke Swift host body `{}` reached canonical signature rendering",
                binding.leaf
            )
        }
    }
}

/// One `array_*` host fn's Swift-typed method. The public method uses the
/// declaration-owned exact `Array[T]` carrier; the carrier's hidden native
/// payload is the runner's reference-semantics `KioArray<T>`.
fn swift_array_method(leaf: &str, operation: &str, array: HostTypeIdentity) -> TraitMethod {
    let m = |args: &[&str], ret: &str| TraitMethod {
        name: host_name_core(leaf),
        type_params: vec!["t".to_owned()],
        arg_types: args.iter().map(|s| (*s).to_owned()).collect(),
        ret_type: ret.to_owned(),
        where_clause: String::new(),
    };
    // The array fixtures also have a testapi/array provider. Its pop-back
    // result can give the Array module a public type, displacing the short
    // carrier alias. Their ArrayConstructor marker has no competing claim.
    let marker = swift_host_carrier(array, &[]);
    let arr = format!("KioApply1<{marker}Constructor, t>");
    match operation {
        "make-empty" => m(&[], &arr),
        "make-filled" => m(&["Int32", "t"], &arr),
        "len" => m(&[&arr], "Int32"),
        "get" => m(&[&arr, "Int32"], "t"),
        "set" => m(&[&arr, "Int32", "t"], "()"),
        "push" => m(&[&arr, "t"], "()"),
        "pop-back" => m(&[&arr], "Sum<t, KioUnit>"),
        "swap" => m(&[&arr, "Int32", "Int32"], "()"),
        "clear" => m(&[&arr], "()"),
        "clone" => m(&[&arr], &arr),
        other => unreachable!("unknown protocol array operation `{other}`"),
    }
}

fn swift_existential_continuation(newtype: &str) -> String {
    format!(
        "RunnerPackage.Testapi.Types.{}ResultNextArgument",
        runner_type_stem(newtype)
    )
}

fn render_export_driver_support(contract: protocol::ProtocolContract) -> String {
    if contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ForallStageEffects))
    {
        return "struct KioRunnerForallStage: RunnerPackage.Testapi.Main.ProduceResultImplementation {\n\
                \ttypealias H = StubHost\n\
                \tfunc specialize<A>(_: A.Type) -> KioUnit {\n\
                \t\tprint(\"apply\")\n\
                \t\treturn KioUnit()\n\
                \t}\n\
                }\n\n"
            .to_owned();
    }
    if contract.execution == ProtocolExecution::Invoke(ExportDriver::HostExistentialRoundtrip) {
        let continuation = swift_existential_continuation("Packed");
        let payload = "RunnerPackage.Testapi.Types.Packed";
        return format!(
            "final class KioRunnerExistentialState {{\n  var observe: (({payload}) -> Int32)?\n  var observations = 0\n  var openings = 0\n  var supplied = 0\n  var reads = 0\n}}\nprivate struct KioRunnerSeed {{ let text: String }}\nstruct KioRunnerOpenPacked: {continuation}Implementation {{\n  typealias H = StubHost\n  typealias Outer0 = Int32\n  typealias Outer1 = Int32\n  let state: KioRunnerExistentialState\n  func specialize<U>(_: U.Type) -> {continuation}Specialized<Int32, U> {{\n    return {{ payload in state.openings += 1; return payload.tail(payload.head) }}\n  }}\n}}\n"
        );
    }
    if contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit))
    {
        return "struct KioRunnerReturnedForall: RunnerPackage.Testapi.Main.ProduceResultImplementation {\n\
                \ttypealias H = StubHost\n\
                \tfunc specialize<KioType_0>(_: KioType_0.Type) -> KioUnit {\n\
                \t\treturn KioUnit()\n\
                \t}\n\
                }\n\n"
            .to_owned();
    }
    if contract.execution != ProtocolExecution::Invoke(ExportDriver::NewtypeVisibilityFacade) {
        return String::new();
    }
    let binding = contract
        .host_types
        .iter()
        .find(|binding| binding.fixture == HostTypeFixture::SelectedRole(RoleFixture::I32))
        .unwrap_or_else(|| {
            unreachable!("newtype visibility protocol has no selected I32 host type")
        });
    let selected = swift_selected_role_type(binding);
    let unit = swift_existential_continuation("Existential_unit");
    let empty = swift_existential_continuation("Existential_empty");
    let constructor = "RunnerPackage.Testapi.Types.ConstructorSpreadPayload";
    let spread = swift_existential_continuation("Existential_spread");
    let recursive = swift_existential_continuation("Recursive_existential_function");
    let recursive_value = "RunnerPackage.Testapi.Types.RecursiveExistentialFunction";
    format!(
        "struct KioRunnerExistentialUnitContinuation: {unit}Implementation {{\n\
         \ttypealias H = StubHost\n\
         \ttypealias Outer0 = {selected}\n\
         \tfunc specialize<U>(_: U.Type) -> {unit}Specialized<{selected}, U> {{\n\
         \t\treturn {{ _ in {selected}(89) }}\n\
         \t}}\n\
         }}\n\n\
         struct KioRunnerExistentialEmptyContinuation: {empty}Implementation {{\n\
         \ttypealias H = StubHost\n\
         \ttypealias Outer0 = (KioUnit) -> {selected}\n\
         \tfunc specialize<U>(_: U.Type) -> {empty}Specialized<{selected}> {{\n\
         \t\treturn {{ _ in {selected}(90) }}\n\
         \t}}\n\
         }}\n\n\
         final class KioRunnerVisibilityCounts {{ var inputs: [Int32] = []; var spreadOpens = 0; var recursiveOpens = 0 }}\n\
         struct KioRunnerConstructorSpread: {constructor}Implementation {{\n\
           typealias H = StubHost\n\
           typealias Outer0 = {selected}\n\
           typealias Outer1 = {selected}\n\
           let counts: KioRunnerVisibilityCounts\n\
           func specialize<A>(_: A.Type) -> {constructor}Specialized<A> {{ return {{ value in counts.inputs.append(value.head.value); return {selected}(value.head.value + 3) }} }}\n\
         }}\n\
         struct KioRunnerOpenSpread: {spread}Implementation {{\n\
           typealias H = StubHost\n\
           typealias Outer0 = {selected}\n\
           let counts: KioRunnerVisibilityCounts\n\
           func specialize<U>(_: U.Type) -> {spread}Specialized<{selected}, U> {{ return {{ _ in counts.spreadOpens += 1; return {selected}(91) }} }}\n\
         }}\n\
         struct KioRunnerOpenRecursive: {recursive}Implementation {{\n\
           typealias H = StubHost\n\
           typealias Outer0 = {recursive_value}\n\
           typealias Outer1 = {selected}\n\
           let counts: KioRunnerVisibilityCounts\n\
           func specialize<U>(_: U.Type) -> {recursive}Specialized<{selected}, U> {{ return {{ _ in counts.recursiveOpens += 1; return {selected}(92) }} }}\n\
         }}\n\n"
    )
}

// =========================================================================
// Driver synthesis.
// =========================================================================

// The fixed protocol independently supplies the current exact owner identities.
// Allocation mirrors the documented native scopes; no emitted file is read.
struct SwiftRunnerHostNames {
    names: std::collections::BTreeMap<String, String>,
    owners: std::collections::BTreeSet<String>,
}

fn runner_claim(role: &str, path: &str, leaf: &str) -> String {
    format!("{role}:{path}:{leaf}")
}

fn runner_type_stem(source: &str) -> String {
    let mut name = host_api::host_name_core(source);
    if let Some((index, first)) = name.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        name.replace_range(index..index + 1, &first.to_ascii_uppercase().to_string());
    }
    name
}

fn runner_owner_stem(path: &str) -> String {
    let mut parts = path.split('/');
    let mut stem = host_api::host_name_core(parts.next().unwrap_or_default());
    for part in parts {
        stem.push_str(&runner_type_stem(part));
    }
    stem
}

impl SwiftRunnerHostNames {
    fn new(host: &HostApi, handle: &str) -> Self {
        use std::collections::{BTreeMap, BTreeSet};
        let mut owners = BTreeSet::new();
        for binding in &host.types {
            if binding.rendered.type_params.is_empty() {
                owners.insert(binding.identity.module.clone());
            }
        }
        for binding in &host.functions {
            owners.insert(binding.identity.module.clone());
        }
        let mut modules = BTreeSet::new();
        let mut claims = BTreeMap::<String, Vec<(String, String, bool)>>::new();
        let mut add = |scope: String, id: String, preferred: String, module: bool| {
            claims
                .entry(scope)
                .or_default()
                .push((id, preferred, module));
        };
        for path in &owners {
            let mut parent = String::new();
            for part in path.split('/') {
                let child = if parent.is_empty() {
                    part.to_owned()
                } else {
                    format!("{parent}/{part}")
                };
                if modules.insert(child.clone()) {
                    add(
                        format!("namespace:{parent}"),
                        runner_claim("module", &child, ""),
                        runner_type_stem(part),
                        true,
                    );
                }
                parent = child;
            }
            add(
                format!("namespace:{path}"),
                runner_claim("protocol", path, ""),
                "Host".to_owned(),
                false,
            );
            add(
                "root-type".to_owned(),
                runner_claim("associated", path, ""),
                format!("{}Provider", runner_type_stem(&runner_owner_stem(path))),
                true,
            );
            if host
                .functions
                .iter()
                .any(|entry| &entry.identity.module == path)
            {
                add(
                    "root-value".to_owned(),
                    runner_claim("getter", path, ""),
                    runner_owner_stem(path),
                    true,
                );
            }
        }
        for entry in &host.types {
            if entry.rendered.type_params.is_empty() {
                add(
                    format!("owner-type:{}", entry.identity.module),
                    runner_claim("type", &entry.identity.module, &entry.identity.leaf),
                    runner_type_stem(&entry.identity.leaf),
                    false,
                );
            }
        }
        for entry in &host.functions {
            add(
                format!("owner-value:{}", entry.identity.module),
                runner_claim("function", &entry.identity.module, &entry.identity.leaf),
                host_api::host_name_core(&entry.identity.leaf),
                false,
            );
        }
        let mut names = BTreeMap::new();
        for (scope, mut group) in claims {
            group.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
            let mut used = BTreeSet::new();
            if scope.starts_with("owner-type:") {
                used.extend([
                    "Root".to_owned(),
                    "Type".to_owned(),
                    "Protocol".to_owned(),
                    format!("{handle}Host"),
                ]);
            }
            let mut losers = Vec::new();
            for (id, preferred, _) in group {
                if used.insert(preferred.clone()) {
                    names.insert(id, preferred);
                } else {
                    losers.push((id, preferred));
                }
            }
            for (id, preferred) in losers {
                let mut candidate = format!("{preferred}_");
                while !used.insert(candidate.clone()) {
                    candidate.push('_');
                }
                names.insert(id, candidate);
            }
        }
        Self { names, owners }
    }

    fn name(&self, role: &str, path: &str, leaf: &str) -> String {
        format!("`{}`", self.names[&runner_claim(role, path, leaf)])
    }

    fn protocol(&self, path: &str, handle: &str) -> String {
        let mut result = format!("{handle}Capabilities");
        let mut parent = String::new();
        for part in path.split('/') {
            parent = if parent.is_empty() {
                part.to_owned()
            } else {
                format!("{parent}/{part}")
            };
            result.push('.');
            result.push_str(&self.name("module", &parent, ""));
        }
        result.push('.');
        result.push_str(&self.name("protocol", path, ""));
        result
    }
}

fn runner_provider_type(ty: &str, host: &HostApi, names: &SwiftRunnerHostNames) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        if let Some(entry) = host.types.iter().find(|entry| {
            entry.rendered.type_params.is_empty()
                && swift_host_type_member(&entry.identity.module, &entry.identity.leaf) == *word
        }) {
            out.push_str(&format!(
                "StubHost.{}.{}",
                names.name("associated", &entry.identity.module, ""),
                names.name("type", &entry.identity.module, &entry.identity.leaf)
            ));
        } else if !out.ends_with('.') && is_swift_standard_type(word) {
            out.push_str("Swift::");
            out.push_str(word);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for character in ty.chars() {
        if character.is_alphanumeric() || character == '_' {
            word.push(character);
        } else {
            flush(&mut word, &mut out);
            out.push(character);
        }
    }
    flush(&mut word, &mut out);
    out
}

fn is_swift_standard_type(name: &str) -> bool {
    matches!(
        name,
        "String"
            | "Bool"
            | "Int"
            | "Int8"
            | "Int16"
            | "Int32"
            | "Int64"
            | "Int128"
            | "UInt"
            | "UInt8"
            | "UInt16"
            | "UInt32"
            | "UInt64"
            | "UInt128"
            | "Float"
            | "Double"
    )
}

/// Build the Swift `main.swift` driver: a `StubHost` conforming to the
/// emitted `<Ns>Host` protocol plus top-level code that instantiates the
/// package and runs the protocol. `module` is the harness-supplied effective
/// artifact namespace; the host protocol is `<Ns>Host` and the factory is
/// `<Ns>.create`.
fn build_driver(module: &str, host: &HostApi, protocol: RunnerProtocol) -> String {
    let contract = protocol.contract();
    let handle = module;
    let mut out = String::new();
    out.push_str("// Generated by kio-test-runner-swift — do not edit by hand.\n");
    // The driver is a *separate* module — a real host — that `import`s the
    // emitted package `<module>` and calls its module-qualified factory.
    out.push_str("import Foundation\n");
    out.push_str(&format!("import {module}\n\n"));

    if contract.execution == ProtocolExecution::CompileOnly {
        return out;
    }

    let needs_array = contract
        .host_types
        .iter()
        .any(|binding| binding.fixture == HostTypeFixture::Array);
    if needs_array {
        out.push_str(KIO_ARRAY_DECL);
    }
    for binding in contract.host_types {
        if let HostTypeFixture::SelectedRole(role) = binding.fixture {
            out.push_str(&swift_selected_role_decl(binding, role));
        }
    }
    let needs_stdin = contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ReadAsciiLine { .. }));
    if needs_stdin {
        out.push_str(STDIN_READER_DECL);
    }
    let needs_exit = contract.host_fns.iter().any(|binding| {
        matches!(
            binding.body,
            HostFnBodyKind::Exit { .. }
                | HostFnBodyKind::ReadAsciiLine { .. }
                | HostFnBodyKind::StringSlice { .. }
        )
    });
    if needs_exit {
        out.push_str(PROCESS_EXIT_DECL);
    }

    let has_returned_forall_state = contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit));
    if has_returned_forall_state {
        out.push_str("var returnedForallProduced = false\n\n");
    }

    let names = SwiftRunnerHostNames::new(host, handle);
    out.push_str(&format!("struct StubHost: {handle}Host {{\n"));
    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str("let exchangeLabel: String\n");
    }
    if protocol == RunnerProtocol::HostExistentialRoundtrip {
        out.push_str("let state: KioRunnerExistentialState\n");
    }
    for path in &names.owners {
        let provider = format!("KioRunnerProvider_{}", swift_exact_component(path));
        let assoc = names.name("associated", path, "");
        out.push_str(&format!("typealias {assoc} = {provider}\n"));
        if host
            .functions
            .iter()
            .any(|entry| &entry.identity.module == path)
        {
            let getter = names.name("getter", path, "");
            let args = if protocol == RunnerProtocol::SameArtifactExchange {
                "exchangeLabel: exchangeLabel"
            } else if protocol == RunnerProtocol::HostExistentialRoundtrip {
                "state: state"
            } else {
                ""
            };
            out.push_str(&format!(
                "var {getter}: {provider} {{ {provider}({args}) }}\n"
            ));
        }
    }
    out.push_str("}\n\n");
    for path in &names.owners {
        let provider = format!("KioRunnerProvider_{}", swift_exact_component(path));
        let interface = names.protocol(path, handle);
        out.push_str(&format!(
            "struct {provider}: {interface} {{\ntypealias Root = StubHost\n"
        ));
        if protocol == RunnerProtocol::SameArtifactExchange {
            out.push_str("let exchangeLabel: String\n");
        }
        if protocol == RunnerProtocol::HostExistentialRoundtrip {
            out.push_str("let state: KioRunnerExistentialState\n");
        }
        for entry in host
            .types
            .iter()
            .filter(|entry| &entry.identity.module == path)
        {
            if let Some(native) = swift_assoc_fixture_type(contract, &entry.rendered) {
                let member = names.name("type", path, &entry.identity.leaf);
                let native = if is_swift_standard_type(&native) {
                    format!("Swift::{native}")
                } else {
                    native
                };
                out.push_str(&format!("typealias {member} = {native}\n"));
            }
        }
        for (entry, binding) in host
            .functions
            .iter()
            .zip(contract.host_fns)
            .filter(|(entry, _)| &entry.identity.module == path)
        {
            let mut method = entry.rendered.clone();
            method.name = names.name("function", path, &entry.identity.leaf);
            for ty in &mut method.arg_types {
                *ty = runner_provider_type(ty, host, &names);
            }
            method.ret_type = runner_provider_type(&method.ret_type, host, &names);
            let kind = canonical_kind(binding.body);
            out.push_str(&render_method(&method, binding, &kind, contract.host_types));
            out.push('\n');
        }
        out.push_str("}\n\n");
    }
    out.push_str(&render_export_driver_support(contract));

    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str(&format!("let pkg = {handle}::create(host: StubHost(exchangeLabel: \"first\"))\nlet pkgSecond = {handle}::create(host: StubHost(exchangeLabel: \"second\"))\n"));
    } else if protocol == RunnerProtocol::HostExistentialRoundtrip {
        out.push_str(&format!("let state = KioRunnerExistentialState()\nlet pkg = {handle}::create(host: StubHost(state: state))\n"));
    } else {
        out.push_str(&format!("let pkg = {handle}::create(host: StubHost())\n"));
    }
    let package_type = if module == "Package" {
        "Package_"
    } else {
        "Package"
    };
    out.push_str(&format!(
        "typealias RunnerPackage = {module}::{package_type}<StubHost>\n"
    ));
    out.push_str(&render_main_body(contract));
    out.push_str("_ = pkg\n");
    out
}

/// Render the top-level code that invokes the package for `protocol`.
fn render_main_body(contract: protocol::ProtocolContract) -> String {
    let export_root = contract.testapi_conformed.then_some("testapi");
    let root_ns = match export_root {
        Some(root) => format!("pkg.{}", facade_module_selector(root, true)),
        None => "pkg".to_owned(),
    };
    match contract.execution {
        ProtocolExecution::CompileOnly | ProtocolExecution::ConstructOnly => String::new(),
        ProtocolExecution::Invoke(ExportDriver::Main { module }) => swift_main_call(module),
        ProtocolExecution::Invoke(ExportDriver::Coexist) => {
            unreachable!("--protocol coexist dispatches through run_coexist")
        }
        ProtocolExecution::Invoke(driver) => {
            let rendered = render_export_driver(driver, &root_ns, export_root.is_some())
                .unwrap_or_else(|| unreachable!("non-main Swift export driver has no renderer"));
            match driver {
                ExportDriver::NewtypeVisibilityFacade
                | ExportDriver::OpaqueCompoundRoundtrip
                | ExportDriver::GenericNominalOpaqueRoundtrip => {
                    let binding = contract
                        .host_types
                        .iter()
                        .find(|binding| {
                            binding.fixture == HostTypeFixture::SelectedRole(RoleFixture::I32)
                        })
                        .unwrap_or_else(|| {
                            unreachable!("newtype visibility protocol has no selected I32 type")
                        });
                    rendered.replace("KioRunnerSelectedI32", &swift_selected_role_type(binding))
                }
                _ => rendered,
            }
        }
    }
}

fn swift_main_call(module: &str) -> String {
    let path = module
        .split('/')
        .enumerate()
        .map(|(index, segment)| facade_module_selector(segment, index == 0))
        .collect::<Vec<_>>()
        .join(".");
    format!("pkg.{path}.main()\n")
}

/// The export-surface roundtrip drivers, in Swift. `root_ns` is the
/// exported root namespace access (`pkg.testapi` / `pkg`).
fn render_export_driver(
    driver: ExportDriver,
    root_ns: &str,
    has_export_root: bool,
) -> Option<String> {
    let module = |source| {
        format!(
            "{root_ns}.{}",
            facade_module_selector(source, !has_export_root)
        )
    };
    let api_ns = module("api");
    let second_api_ns = api_ns.replacen("pkg.", "pkgSecond.", 1);
    let main_ns = module("main");
    let utils_ns = module("utils");
    let types_ns = module("types");
    let left_ns = module("left");
    let right_ns = module("right");
    let type_root = if has_export_root {
        "RunnerPackage.Testapi"
    } else {
        "RunnerPackage"
    };
    let constructor_spread_arg = "RunnerPackage.Testapi.Types.ConstructorSpreadPayload";
    let existential_spread_continuation = swift_existential_continuation("Existential_spread");
    let recursive_existential_continuation =
        swift_existential_continuation("Recursive_existential_function");
    let existential_unit_continuation = swift_existential_continuation("Existential_unit");
    let existential_empty_continuation = swift_existential_continuation("Existential_empty");

    let body = match driver {
        ExportDriver::IncomingCallableViews => {
            "fatalError(\"this runner has no incoming-callable-views driver\")\n".to_owned()
        }
        ExportDriver::IncomingCallableStages => {
            "fatalError(\"this runner has no incoming-callable-stages driver\")\n".to_owned()
        }
        ExportDriver::RustCallbackAliases => {
            "fatalError(\"rust-callback-aliases tests the Rust public naming contract only\")\n"
                .to_owned()
        }
        ExportDriver::ModuleRoundtrip => format!(
            "print({api_ns}.tag())\n\
             print({api_ns}.value())\n\
             print({api_ns}.echo(\"module-echo\"))\n"
        ),
        ExportDriver::NamespaceRoundtrip => format!(
            "print({main_ns}.answer())\n\
             print({utils_ns}.echo(\"namespace-utils\"))\n"
        ),
        ExportDriver::PolyRoundtrip => format!(
            "print({root_ns}.polyEcho(\"poly-string\") as! String)\n\
             print({root_ns}.polyEcho(Int32(42)) as! Int32)\n\
             print({root_ns}.keepLeft(\"left\", Int32(99)) as! String)\n"
        ),
        ExportDriver::CallbackRoundtrip => format!(
            "print({main_ns}.applyTwice({{ (n: Int32) -> Int32 in n + 3 }}, 10))\n\
             let step = {main_ns}.makeStep(4)\n\
             print(step(5))\n"
        ),
        ExportDriver::PositionalProductRoundtrip => {
            format!("let q = {main_ns}.makePair(7, \"hello\")\nprint(q.head, q.tail)\n")
        }
        ExportDriver::MultilabelRoundtrip => format!(
            "let payload = Product(head: {type_root}.Main.A(42), tail: {type_root}.Main.B(\"shown\\n\"))\n\
             {main_ns}.say(payload)\n\
             let row = {main_ns}.echoPair(Product(head: {type_root}.Main.A(88), tail: {type_root}.Main.B(\"99\")))\n\
             print(row.head.value)\n\
             print(row.tail.value)\n\
             print({main_ns}.echoA({type_root}.Main.A(111)).value)\n"
        ),
        ExportDriver::HostExistentialRoundtrip => {
            let continuation = swift_existential_continuation("Packed");
            format!(
                "state.observe = {{ value in value.value.specialize(asKioType: Int32.self)({continuation}<Int32>(KioRunnerOpenPacked(state: state))) }}\nlet result = {main_ns}.exercise()\nprecondition(result.head == 37 && result.tail == 83 && state.observations == 2 && state.openings == 2)\nprint(\"existential host opening ok\")\nprecondition(state.supplied == 0 && state.reads == 0)\nprecondition({main_ns}.readSupplied() == 97 && state.supplied == 1 && state.reads == 1)\nprint(\"existential package opening ok\")\n"
            )
        }
        ExportDriver::FunctorDictRoundtrip => {
            format!(
                r#"typealias FunctorTypes = {type_root}.Types
final class FunctorStages {{
    var events: [String] = []
}}
struct FunctorFirstStage: FunctorTypes.FunctorPayloadImplementation {{
    typealias H = StubHost
    typealias Outer0 = FunctorTypes.BoxConstructor
    typealias Outer1 = FunctorTypes.BoxConstructor
    let mapping: FunctorTypes.FunctorPayload<Outer0>
    let stages: FunctorStages

    func specialize<A>(_: A.Type) -> FunctorTypes.FunctorPayloadSpecialized<Outer0, A> {{
        stages.events.append("first")
        return FunctorTypes.FunctorPayloadNext<Outer0, A>(
            FunctorSecondStage<A>(mapping: mapping.specialize(asKioType: A.self), stages: stages)
        )
    }}
}}
struct FunctorSecondStage<A>: FunctorTypes.FunctorPayloadNextImplementation {{
    typealias H = StubHost
    typealias Outer0 = A
    typealias Outer1 = KioApply1<FunctorTypes.BoxConstructor, A>
    typealias Outer2 = FunctorTypes.BoxConstructor
    let mapping: FunctorTypes.FunctorPayloadNext<Outer2, A>
    let stages: FunctorStages

    func specialize<B>(_: B.Type) -> FunctorTypes.FunctorPayloadNextSpecialized<Outer2, A, B> {{
        stages.events.append("second")
        return mapping.specialize(asKioType: B.self)
    }}
}}
var integers: [Int32] = []
var texts: [String] = []
let toText: (Int32) -> String = {{ value in integers.append(value); return "v:\(value)" }}
let toInteger: (String) -> Int32 = {{ value in texts.append(value); return Int32(value.count) }}
let dict = {main_ns}.echoFunctor({main_ns}.boxFunctor())
let first = {main_ns}.applyFunctor(dict, toText, {type_root}.Types.Box(Product(head: Int32(42), tail: KioUnit())))
precondition(first.value.head == "v:42")
let second = {main_ns}.applyFunctor(dict, toInteger, {type_root}.Types.Box(Product(head: "apple", tail: KioUnit())))
precondition(second.value.head == 5)
let mapping = dict.value
let integerInput = {type_root}.Types.Box(Product(head: Int32(7), tail: KioUnit()))
let third = mapping.specialize(asKioType: Int32.self).specialize(asKioType: String.self)(Product(head: toText, tail: integerInput))
let thirdBox = third
precondition(thirdBox.value.head == "v:7")
let textInput = {type_root}.Types.Box(Product(head: "pear", tail: KioUnit()))
let fourth = mapping.specialize(asKioType: String.self).specialize(asKioType: Int32.self)(Product(head: toInteger, tail: textInput))
let fourthBox = fourth
precondition(fourthBox.value.head == 4)
let stages = FunctorStages()
let supplied = FunctorTypes.Functor<FunctorTypes.BoxConstructor>(
    FunctorTypes.FunctorPayload<FunctorTypes.BoxConstructor>(FunctorFirstStage(mapping: mapping, stages: stages))
)
precondition(stages.events.isEmpty)
let fifth = {main_ns}.applyFunctor(supplied, toText, FunctorTypes.Box(Product(head: Int32(19), tail: KioUnit())))
precondition(fifth.value.head == "v:19" && stages.events == ["first", "second"])
precondition(integers == [42, 7, 19] && texts == ["apple", "pear"])
struct BindFirstStage: FunctorTypes.MonadPayloadImplementation {{
    typealias H = StubHost
    typealias Outer0 = FunctorTypes.BoxConstructor
    typealias Outer1 = Outer0
    typealias Outer2 = Outer0
    let calls: BindCalls

    func specialize<A>(_: A.Type) -> FunctorTypes.MonadPayloadSpecialized<Outer0, A> {{
        FunctorTypes.MonadPayloadNext<Outer0, A>(BindSecondStage<A>(calls: calls))
    }}
}}
struct BindSecondStage<A>: FunctorTypes.MonadPayloadNextImplementation {{
    typealias H = StubHost
    typealias Outer0 = FunctorTypes.Box<A>
    typealias Outer1 = A
    typealias Outer2 = FunctorTypes.BoxConstructor
    typealias Outer3 = Outer2
    let calls: BindCalls

    func specialize<B>(_: B.Type) -> FunctorTypes.MonadPayloadNextSpecialized<Outer2, A, B> {{
        {{ row in
            calls.count += 1
            return row.tail(row.head.value.head)
        }}
    }}
}}
final class BindCalls {{
    var count = 0
}}
let nativeBinds = BindCalls()
let hostMonad = FunctorTypes.Monad<FunctorTypes.BoxConstructor>(
    FunctorTypes.MonadPayload<FunctorTypes.BoxConstructor>(BindFirstStage(calls: nativeBinds))
)
var bound: [Int32] = []
for (index, dict) in [{main_ns}.boxMonad(), hostMonad].enumerated() {{
    let result = {main_ns}.applyMonad(dict, {type_root}.Types.Box(Product(head: Int32(23), tail: KioUnit())), {{ (value: Int32) in
        bound.append(value)
        return {type_root}.Types.Box(Product(head: "m:\(value)", tail: KioUnit()))
    }})
    precondition(result.value.head == "m:23" && nativeBinds.count == index)
}}
precondition(bound == [23, 23])
print("functor dictionary ok")
"#
            )
        }
        ExportDriver::DirectSumForallBoundary => format!(
            r#"
struct KioRunnerDirectSumIdentity: RunnerPackage.Testapi.Api.RelayValueRightImplementation {{
    typealias H = StubHost
    func specialize<T>(_ type: T.Type) -> (T) -> T {{
        return {{ value in print("poly call"); return value }}
    }}
}}
let unit = RunnerPackage.Testapi.Api.RelayValue._0({{ (_unit: KioUnit) -> Int32 in print("unit call"); return 17 }})
let poly = RunnerPackage.Testapi.Api.RelayValue._1(RunnerPackage.Testapi.Api.RelayValueRight(KioRunnerDirectSumIdentity()))
let callback: (RunnerPackage.Testapi.Api.RelayValue) -> RunnerPackage.Testapi.Api.RelayValue = {{ value in print("callback"); return value }}
for viaCallback in [false, true] {{
    let left = viaCallback ? {api_ns}.throughCallback(unit, callback) : {api_ns}.relay(unit)
    print("unit ready")
    switch left {{
    case ._0(let step):
        let number = step(KioUnit())
        precondition(number == 17)
        print(number)
    case ._1: fatalError("Unit arm changed")
    }}
    let right = viaCallback ? {api_ns}.throughCallback(poly, callback) : {api_ns}.relay(poly)
    print("poly ready")
    switch right {{
    case ._1(let identity):
        let integer = identity.specialize(asKioType: Int32.self)(Int32(23))
        precondition(integer == 23)
        print(integer)
        let text = identity.specialize(asKioType: String.self)("identity")
        precondition(text == "identity")
        print(text)
    case ._0: fatalError("polymorphic arm changed")
    }}
}}
"#
        ),
        ExportDriver::CallableSlotsRoundtrip => format!(
            "var productCalls = 0\n\
             let productStep: (Int32) -> Int32 = {{ value in productCalls += 1; return value + 5 }}\n\
             precondition({main_ns}.applyProduct(Product(head: productStep, tail: 11)) == 16)\n\
             let echoedProduct = {main_ns}.echoProduct(Product(head: productStep, tail: 17))\n\
             precondition(echoedProduct.tail == 17 && echoedProduct.head(echoedProduct.tail) == 22)\n\
             let madeProduct = {main_ns}.makeProduct(23)\n\
             precondition(madeProduct.tail == 23 && madeProduct.head(29) == 29)\n\
             var sumCalls = 0\n\
             let sumStep: (Int32) -> Int32 = {{ value in sumCalls += 1; return value + 7 }}\n\
             let sum = Sum<(Int32) -> Int32, Int32>._0(sumStep)\n\
             precondition({main_ns}.applySum(sum, 31) == 38)\n\
             switch {main_ns}.echoSum(sum) {{ case ._0(let step): precondition(step(37) == 44); case ._1: fatalError(\"callable sum arm changed\") }}\n\
             switch {main_ns}.makeCallableSum() {{ case ._0(let step): precondition(step(41) == 41); case ._1: fatalError(\"callable sum arm changed\") }}\n\
             let scalar = {main_ns}.makeScalarSum(97)\n\
             switch scalar {{ case ._1(let value): precondition(value == 97); case ._0: fatalError(\"scalar sum arm changed\") }}\n\
             precondition({main_ns}.applySum(scalar, 43) == 97)\n\
             switch {main_ns}.echoSum(scalar) {{ case ._1(let value): precondition(value == 97); case ._0: fatalError(\"scalar sum arm changed\") }}\n\
             precondition(productCalls == 2 && sumCalls == 2)\n\
             print(\"callable slots ok\")\n"
        ),
        ExportDriver::NumericLiteralValues => {
            let mut script = String::new();
            for (leaf, expected) in NUMERIC_LITERAL_SAMPLES {
                        let member = host_api::host_name_core(leaf);
                let call = format!("{main_ns}.{member}()");
                let check = match expected {
                    NumericLiteralExpected::Integer(_, value) => format!("{call} == {value}"),
                    NumericLiteralExpected::F32(bits) => format!("{call}.bitPattern == 0x{bits:08x}"),
                    NumericLiteralExpected::F64(bits) => format!("{call}.bitPattern == 0x{bits:016x}"),
                };
                script.push_str(&format!("precondition({check}, \"{leaf}\")\n"));
            }
            script.push_str("print(\"numeric literals ok\")\n");
            script
        }
        ExportDriver::ScalarRoundtrip => format!(
            "let signed: Int128 = -1208925819614629174706299\n\
             let unsigned: UInt128 = 2417851639229258349412391\n\
             precondition({main_ns}.echoI128(signed) == signed)\n\
             precondition({main_ns}.echoU128(unsigned) == unsigned)\n\
             for value: Float in [1.5, -2.25] {{ precondition({main_ns}.echoF32(value) == value) }}\n\
             for value: Double in [1.0000000000000002, -3.125] {{ precondition({main_ns}.echoF64(value) == value) }}\n\
             print(\"scalar payloads ok\")\n"
        ),
        ExportDriver::SameArtifactExchange => format!(
            "let apiFirst = {api_ns}\nlet apiSecond = {second_api_ns}\nlet result0 = apiSecond.readHidden(apiFirst.makeHidden(17))\nprecondition(result0 == 17)\nprint(\"direct: \" + String(result0))\nlet result1 = apiFirst.readHidden(apiSecond.makeHidden(29))\nprecondition(result1 == 29)\nprint(\"direct: \" + String(result1))\nlet result2 = apiSecond.readBox(apiFirst.boxed(apiFirst.makeHidden(17)))\nprecondition(result2 == 17)\nprint(\"box: \" + String(result2))\nlet result3 = apiFirst.readBox(apiSecond.boxed(apiSecond.makeHidden(29)))\nprecondition(result3 == 29)\nprint(\"box: \" + String(result3))\nlet result4 = apiSecond.readPacked(apiFirst.makePacked(23))\nprecondition(result4 == 23)\nprint(\"packed: \" + String(result4))\nlet result5 = apiFirst.readPacked(apiSecond.makePacked(31))\nprecondition(result5 == 31)\nprint(\"packed: \" + String(result5))\nlet result6 = apiSecond.runBox(apiFirst.boxedLater(apiFirst.makeHidden(17)))\nprecondition(result6 == 17)\nprint(\"callback: \" + String(result6))\nlet result7 = apiFirst.runBox(apiSecond.boxedLater(apiSecond.makeHidden(29)))\nprecondition(result7 == 29)\nprint(\"callback: \" + String(result7))\n"
        ),
        ExportDriver::HostOwnedRoundtrip => {
            let integer_box =
                swift_host_carrier(HostTypeIdentity::new("testapi", "Box"), &["Int32"]);
            let string_box =
                swift_host_carrier(HostTypeIdentity::new("testapi", "Box"), &["String"]);
            format!(
                "for value: Int32 in [7, 19] {{ precondition({main_ns}.echoToken(value) == value) }}\n\
                 let integer: {integer_box} = {main_ns}.echoBox({integer_box}(Int32(42)))\n\
                 precondition(integer.value(as: Int32.self) == 42)\n\
                 let text: {string_box} = {main_ns}.echoBox({string_box}(\"box-value\"))\n\
                 precondition(text.value(as: String.self) == \"box-value\")\n\
                 print(\"host-owned payloads ok\")\n"
            )
        }
        ExportDriver::OpaqueProductRoundtrip => format!(
            r#"
let host = RunnerPackage.Testapi.Box<Product<Int32, Int32>>(Product<Int32, Int32>(head: 11, tail: 17))
for value in [{main_ns}.direct(host), {main_ns}.relayed(host)] {{ print(value.head, value.tail) }}
let kio = {main_ns}.make()
for value in [{main_ns}.direct(kio), {main_ns}.relayed(kio)] {{ print(value.head, value.tail) }}
let fromHost = {main_ns}.direct({main_ns}.choose(host, kio))
print(fromHost.head, fromHost.tail)
let fromKio = {main_ns}.chooseBox(kio, host)
print(fromKio.head, fromKio.tail)
"#
        ),
        ExportDriver::GenericNominalOpaqueRoundtrip => {
            format!(
                r#"
let nominal = {type_root}.Main.Wrapped(KioRunnerSelectedI32(37))
print({main_ns}.read(RunnerPackage.Testapi.Box(nominal)).value)
let kio = {main_ns}.make(KioRunnerSelectedI32(61))
print({main_ns}.read(kio).value)
let native = kio.value(as: RunnerPackage.Testapi.Main.Wrapped<KioRunnerSelectedI32>.self)
print({main_ns}.unwrap(native).value)
"#
            )
        }
        ExportDriver::OpaqueCompoundRoundtrip => {
            format!(
                r#"
typealias Number = KioRunnerSelectedI32
typealias Choice = Sum<Number, KioUnit>
print({main_ns}.readSum(RunnerPackage.Testapi.Box<Choice>(Choice._0(Number(19)))).value)
print({main_ns}.readSum(RunnerPackage.Testapi.Box<Choice>(Choice._1(KioUnit()))).value)
print({main_ns}.readSum({main_ns}.makeSum()).value)
print({main_ns}.readSum({main_ns}.makeEmpty()).value)
var calls = 0
let step: (Number) -> Number = {{ value in calls += 1; print("call"); return Number(value.value + 1) }}
let host = RunnerPackage.Testapi.Box<(Number) -> Number>(step)
precondition(calls == 0)
print({main_ns}.call(host, Number(31)).value)
print({main_ns}.call(host, Number(43)).value)
precondition(calls == 2)
print({main_ns}.call({main_ns}.makeCallable(), Number(47)).value)
let nominal = {type_root}.Main.Wrapped(Product(head: Number(41), tail: Number(43)))
for value in [{main_ns}.readNominal(RunnerPackage.Testapi.Box(nominal)), {main_ns}.readNominal({main_ns}.makeNominal())] {{ print(value.head.value, value.tail.value) }}
"#
            )
        }
        ExportDriver::StructuralRoundtrip => format!(
            "let p = Product<Int32, String>(head: 42, tail: \"hello\")\n\
             let q = {main_ns}.pairSwap(p)\n\
             print(q.head, q.tail)\n\
             print({main_ns}.dispatchLeft(Sum<Int32, String>._0(7)))\n\
             print({main_ns}.dispatchLeft(Sum<Int32, String>._1(\"from-sum\")))\n\
             let wide: RunnerPackage.Testapi.Main.WideProduct = .init(tuple: (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12))\n\
             let rotated = {main_ns}.rotate(wide)\n\
             let fields = rotated.asTuple12()\n\
             print(fields.0, fields.1, fields.11)\n\
             print({main_ns}.classify(RunnerPackage.Testapi.Main.WideSum._0(1)))\n\
             print({main_ns}.classify(._1(._1(._1(._1(._0(5)))))))\n\
             print({main_ns}.classify(._1(._1(._1(._1(._1(._1(._1(._1(._1(\"ten\")))))))))))\n\
             let first = {main_ns}.chooseFirst()\n\
             print({main_ns}.classify(first))\n\
             let middle = {main_ns}.chooseMiddle()\n\
             print({main_ns}.classify(middle))\n\
             let last = {main_ns}.chooseLast()\n\
             print({main_ns}.classify(last))\n\
             let samples: [RunnerPackage.Testapi.Main.WideSum] = [\n\
                 ._0(-101), ._1(._0(-12345)), ._1(._1(._0(-123456789))), ._1(._1(._1(._0(-9007199254740993)))),\n\
                 ._1(._1(._1(._1(._0(201))))), ._1(._1(._1(._1(._1(._0(54321)))))), ._1(._1(._1(._1(._1(._1(._0(3456789012))))))), ._1(._1(._1(._1(._1(._1(._1(._0(18014398509481987)))))))),\n\
                 ._1(._1(._1(._1(._1(._1(._1(._1(._0(false))))))))), ._1(._1(._1(._1(._1(._1(._1(._1(._0(true))))))))), ._1(._1(._1(._1(._1(._1(._1(._1(._1(\"sum-value\")))))))))\n\
             ]\n\
             for sample in samples {{\n\
                 let returned = {main_ns}.echoSum(sample)\n\
                 let payload: String\n\
                 switch returned {{\n\
                 case ._0(let value): payload = String(value)\n\
                 case ._1(._0(let value)): payload = String(value)\n\
                 case ._1(._1(._0(let value))): payload = String(value)\n\
                 case ._1(._1(._1(._0(let value)))): payload = String(value)\n\
                 case ._1(._1(._1(._1(._0(let value))))): payload = String(value)\n\
                 case ._1(._1(._1(._1(._1(._0(let value)))))): payload = String(value)\n\
                 case ._1(._1(._1(._1(._1(._1(._0(let value))))))): payload = String(value)\n\
                 case ._1(._1(._1(._1(._1(._1(._1(._0(let value)))))))): payload = String(value)\n\
                 case ._1(._1(._1(._1(._1(._1(._1(._1(._0(let value))))))))): payload = String(value)\n\
                 case ._1(._1(._1(._1(._1(._1(._1(._1(._1(let value))))))))): payload = value\n\
                 }}\n\
                 print({main_ns}.classify(returned), payload)\n\
             }}\n"
        ),
        ExportDriver::NewtypeSumRoundtrip => {
            format!("print({main_ns}.firstOr(0, {main_ns}.pack(7, \"hi\")))\n")
        }
        // `bump(Wrap) -> Wrap` retains `Wrap`'s exact nominal carrier. Use
        // the public constructor/projector around the exported roundtrip.
        ExportDriver::NewtypeScalarRoundtrip => {
            format!(
                "let wrapped = {type_root}.Main.Wrap(7)\n\
                 let bumped = {main_ns}.bump(wrapped)\n\
                 print(bumped.value)\n"
            )
        }
        ExportDriver::NewtypeIgnoredArgumentRoundtrip => {
            format!("print({main_ns}.toI32({main_ns}.fromI32(7)))\n")
        }
        ExportDriver::RecursiveNewtypeBoundary => format!(
            "let payload = {main_ns}.basePayload()\n\
             let root = {type_root}.Main.Root(payload)\n\
             let kept = {main_ns}.keep(root)\n\
             let projected = kept.value\n\
             print({main_ns}.acceptPayload(projected))\n"
        ),
        ExportDriver::NewtypeVisibilityFacade => format!(
            "let inputA = KioRunnerSelectedI32(11)\n\
             let a = {types_ns}.makeA(inputA)\n\
             let outA: KioRunnerSelectedI32 = {types_ns}.readA(a)\n\
             print(outA.value)\n\
             let inputB = KioRunnerSelectedI32(22)\n\
             let b = {types_ns}.makeB(inputB)\n\
             let outB: KioRunnerSelectedI32 = {types_ns}.readB(b)\n\
             print(outB.value)\n\
             let inputC = KioRunnerSelectedI32(33)\n\
             let c = {type_root}.Types.ConstructorOnly(inputC)\n\
             let outC: KioRunnerSelectedI32 = {types_ns}.readConstructorOnlyValue(c)\n\
             print(outC.value)\n\
             let inputP = KioRunnerSelectedI32(44)\n\
             let p = {types_ns}.makeProjectorOnlyValue(inputP)\n\
             let outP: KioRunnerSelectedI32 = p.value\n\
             print(outP.value)\n\
             let both = {type_root}.Types.BothPublic(KioRunnerSelectedI32(55))\n\
             let outBoth: KioRunnerSelectedI32 = both.value\n\
             print(outBoth.value)\n\
             let left = {left_ns}.make(KioRunnerSelectedI32(66))\n\
             let outLeft: KioRunnerSelectedI32 = {type_root}.Left.Shared({left_ns}.read(left)).value\n\
             print(outLeft.value)\n\
             let right = {right_ns}.make(KioRunnerSelectedI32(77))\n\
             let outRight: KioRunnerSelectedI32 = {type_root}.Right.Shared({right_ns}.read(right)).value\n\
             print(outRight.value)\n\
             let constructorPairPayload = Product(head: KioRunnerSelectedI32(81), tail: KioRunnerSelectedI32(82))\n\
             let constructorPair = {type_root}.Types.ConstructorPair(constructorPairPayload)\n\
             let constructorPairOut = {types_ns}.readConstructorPairValue(constructorPair)\n\
             print(constructorPairOut.head.value, constructorPairOut.tail.value)\n\
             let projectorPair = {types_ns}.makeProjectorPairValue(constructorPairOut)\n\
             let projectorPairOut = projectorPair.value\n\
             print(projectorPairOut.head.value, projectorPairOut.tail.value)\n\
             let constructorGeneric = {type_root}.Types.ConstructorGeneric(KioRunnerSelectedI32(85))\n\
             let constructorGenericOut = {types_ns}.readConstructorGenericValue(constructorGeneric)\n\
             print(constructorGenericOut.value)\n\
             let projectorGeneric = {types_ns}.makeProjectorGenericValue(KioRunnerSelectedI32(86))\n\
             let projectorGenericOut = projectorGeneric.value\n\
             print(projectorGenericOut.value)\n\
             let packed = {type_root}.Types.PackedFunction({{ value in KioRunnerSelectedI32(value.head.value + value.tail.value) }})\n\
             let unpacked = packed.value\n\
             print(unpacked(constructorPairOut).value)\n\
             let existential = {types_ns}.makeExistentialUnitValue()\n\
             let existentialUnitContinuation = {existential_unit_continuation}<KioRunnerSelectedI32>(KioRunnerExistentialUnitContinuation())\n\
             let existentialOut = existential.value.specialize(asKioType: KioRunnerSelectedI32.self)(existentialUnitContinuation)\n\
             print(existentialOut.value)\n\
             let existentialEmpty = {types_ns}.makeExistentialEmptyValue()\n\
             let existentialEmptyContinuation = {existential_empty_continuation}<KioRunnerSelectedI32>(KioRunnerExistentialEmptyContinuation())\n\
             let existentialEmptyOut = existentialEmpty.value.specialize(asKioType: KioRunnerSelectedI32.self)(existentialEmptyContinuation)\n\
             print(existentialEmptyOut.value)\n\
             let recursiveBoth = {type_root}.Types.RecursiveBoth({types_ns}.recursiveBothBasePayload())\n\
             print({types_ns}.recursiveBothPayloadIsBase(recursiveBoth.value).value)\n\
             let recursiveConstructor = {type_root}.Types.RecursiveConstructor({types_ns}.recursiveConstructorBasePayload())\n\
             print({types_ns}.recursiveConstructorPayloadIsBase({types_ns}.readRecursiveConstructorValue(recursiveConstructor)).value)\n\
             let recursiveProjector = {types_ns}.makeRecursiveProjectorBase()\n\
             print({types_ns}.recursiveProjectorPayloadIsBase(recursiveProjector.value).value)\n\
             let counts = KioRunnerVisibilityCounts()\n\
             let spread = {constructor_spread_arg}(KioRunnerConstructorSpread(counts: counts))\n\
             let constructed = {type_root}.Types.ConstructorSpread(spread)\n\
             precondition({types_ns}.invokeConstructorSpreadI32(constructed, KioRunnerSelectedI32(101)).value == 104)\n\
             precondition({types_ns}.invokeConstructorSpreadUnit(constructed, KioRunnerSelectedI32(102)).value == 105)\n\
             precondition(counts.inputs == [101, 102])\n\
             let projected = {types_ns}.makeProjectorSpreadValue().value\n\
             precondition(projected.specialize(asKioType: KioRunnerSelectedI32.self)(Product(head: KioRunnerSelectedI32(111), tail: KioRunnerSelectedI32(1))).value == 111)\n\
             precondition(projected.specialize(asKioType: KioUnit.self)(Product(head: KioRunnerSelectedI32(112), tail: KioUnit())).value == 112)\n\
             let openSpread = {existential_spread_continuation}<KioRunnerSelectedI32>(KioRunnerOpenSpread(counts: counts))\n\
             let openRecursive = {recursive_existential_continuation}<KioRunnerSelectedI32>(KioRunnerOpenRecursive(counts: counts))\n\
             precondition({types_ns}.makeExistentialSpreadValue().value.specialize(asKioType: KioRunnerSelectedI32.self)(openSpread).value == 91)\n\
             precondition({types_ns}.makeRecursiveExistentialFunctionValue().value.specialize(asKioType: KioRunnerSelectedI32.self)(openRecursive).value == 92)\n\
             precondition(counts.spreadOpens == 1 && counts.recursiveOpens == 1)\n"
        ),
        ExportDriver::CompoundInputOnce => format!(
            r#"let direct = {main_ns}.direct()
print(direct.head)
print(direct.tail)
let callback = {main_ns}.callback({{ (_: KioUnit) in
    print("callback")
    return Product(head: 9, tail: "callback-value")
}})
print(callback.head)
print(callback.tail)
let outer = {main_ns}.echoOuter({main_ns}.makeOuter("nest", 11, 13)).value
let inner = outer.tail.value
print(outer.head)
print(inner.head)
print(inner.tail)
for choice in [{main_ns}.first(17), {main_ns}.middle(19, 23), {main_ns}.last("choice", 29, 31)] {{
    switch {main_ns}.echoChoice(choice).value {{
    case ._0(let value):
        print(value)
    case ._1(._0(let value)):
        let inner = value.value
        print(inner.head)
        print(inner.tail)
    case ._1(._1(let value)):
        let outer = value.value
        let inner = outer.tail.value
        print(outer.head)
        print(inner.head)
        print(inner.tail)
    }}
}}
print({main_ns}.echoText("atomic"))
"#
        ),
        ExportDriver::NestedProductRoundtrip => format!(
            "let o = {main_ns}.make(\"nest\", 7, 9)\n\
             let outer = o.value\n\
             let inner = outer.tail.value\n\
             print(outer.head)\n\
             print(inner.head)\n\
             print(inner.tail)\n"
        ),
        ExportDriver::CurriedFacade => {
            format!("print({main_ns}.pick(\"ku\", \"rz\"))\nprint({main_ns}.last(1, 2, 3))\n")
        }
        ExportDriver::NestedCurriedRoundtrip => {
            let api = module("api");
            format!(
                "let join: (String) -> (String) -> String = {{ left in {{ right in left + \"/\" + right }} }}\n\
                 let viaHost = {api}.viaHost(join)\n\
                 print(\"via host:\", viaHost(\"env-left\")(\"env-right\"))\n\
                 let roundExport = {api}.roundExport(join)\n\
                 print(\"round export:\", roundExport(\"export-left\")(\"export-right\"))\n"
            )
        }
        ExportDriver::TypeOnlyRoundtrip => format!(
            r#"print("ready")
let direct: (String) -> String = {main_ns}.direct()
print("specialized")
print(direct("direct-string"))
let integer: (Int32) -> Int32 = {main_ns}.direct()
print("specialized-again")
print(integer(42))
let delayed: (String) -> String = {main_ns}.delayed()
print("unit-called")
print(delayed("unit-string"))
print({main_ns}.ordinary("ordinary-string"))
{main_ns}.phantom(asKioType0: String.self)
print("phantom-called")
{main_ns}.phantomUnit(asKioType0: String.self)
print("phantom-unit-called")
let poly: RunnerPackage.Testapi.Main.PolyResult = {main_ns}.poly(asKioType0: String.self)
print("poly-returned")
print(poly.specialize(asKioType: String.self)("poly-string"))
print(poly.specialize(asKioType: Int32.self)(Int32(73)))
"#
        ),
        ExportDriver::HostSubstitutedUnitCallback => {
            let api = module("api");
            format!("print({api}.viaHost({{ (_unit: KioUnit) -> String in \"callback\" }}))\n")
        }
        ExportDriver::ReturnedForallCallByValue => format!("{main_ns}.main()\n"),
        ExportDriver::ReturnedForallHostFailure => {
            "fatalError(\"returned-forall-host-failure requires catchable failures; Swift host methods are non-throwing\")\n".to_owned()
        }
        ExportDriver::PublicWordNames => format!(
            "let wordApi = {root_ns}.wordApi\n\
             print(wordApi.readWord())\n\
             print(wordApi._readWord())\n\
             print(wordApi.readWord_())\n\
             print(wordApi._readWord_())\n\
             print(wordApi.readWord__())\n\
             let wordNodes = wordApi.wordNodes\n\
             let boxed = {type_root}.WordApi.WordNodes._WordBox__(55)\n\
             print(boxed.value)\n\
             print(wordNodes.keepWord(66))\n\
             let pair = wordApi.keepPair(Product(head: {type_root}.WordApi.WordNodes._WordBox__(Int32(77)), tail: {type_root}.WordApi.OtherNodes._WordBox__(Int32(88))))\n\
             print(pair.head.value)\n\
             print(pair.tail.value)\n"
        ),
        ExportDriver::FacadeSelectorCollisions => {
            let api = module("api");
            let foo_module = module("foo");
            let foo_bar = module("foo_bar");
            let i = module("i");
            let host = module("host");
            let mod_api_value = module("mod_api_value");
            let bar_module = facade_module_selector("bar", false);
            let child_module = facade_module_selector("child", false);
            format!(
                "{api}.pkg()\n\
                 {api}.value()\n\
                 {host}.value()\n\
                 {mod_api_value}.value()\n\
                 print({foo_module}.{bar_module}.value(9, 1))\n\
                 print({foo_bar}.value(10, 2))\n\
                 print({i}.value(41, 1))\n\
                 {api}.child_()\n\
                 print(\"api.child function\")\n\
                 {api}.{child_module}.value()\n\
                 print(\"api/child module\")\n\
                 let child = {type_root}.Api.Child_(30)\n\
                 _ = child.value\n\
                 print(\"api.Child type\")\n"
            )
        }
        ExportDriver::ModuleAliasScopeCollision => {
            let a = module("a");
            let b = module("b");
            format!("_ = {a}.consume({a}.make())\n_ = {b}.consume({b}.make())\n")
        }
        ExportDriver::WideCallable => {
            let arguments = (0..WIDE_CALLABLE_SLOT_COUNT)
                .map(|index| format!("Int32({index})"))
                .collect::<Vec<_>>()
                .join(", ");
            let callback_values = (0..WIDE_CALLABLE_SLOT_COUNT)
                .map(|index| format!("Int32({index})"))
                .collect::<Vec<_>>();
            let callback_fields = callback_values[..callback_values.len() - 1]
                .iter()
                .rev()
                .fold(callback_values.last().unwrap().clone(), |tail, head| {
                    format!("Product(head: {head}, tail: {tail})")
                });
            format!(
                "let out = {main_ns}.select({arguments}).asTuple3()\nprint(out.0)\nprint(out.1)\nprint(out.2)\nlet callbackArgs: RunnerPackage.Testapi.Main.MakeSelectResultArgument = {callback_fields}\nlet callbackOut = {main_ns}.makeSelect()(callbackArgs).asTuple3()\nprint(callbackOut.0)\nprint(callbackOut.1)\nprint(callbackOut.2)\n"
            )
        }
        // `apply_via[K][R](f: K -> R, x: K) -> R` remains a Swift generic
        // method. Its value arguments infer both exact type parameters.
        ExportDriver::PolyCallbackRoundtrip => format!(
            "print({main_ns}.applyVia({{ v in \"via: \" + v }}, \"apply\"))\n\
             print({main_ns}.applyVia({{ v in v + 8 }}, 7))\n"
        ),
        ExportDriver::TypeRoundtrip => format!(
            "let payload = Product(head: \"export-type-left\", tail: \"export-type-right\")\n\
             let boxed = {type_root}.Types.Pair(payload)\n\
             let out = boxed.value\n\
             print(out.head)\n\
             print(out.tail)\n"
        ),
        ExportDriver::Main { .. } | ExportDriver::Coexist => return None,
    };
    Some(body)
}

/// Render one `StubHost` method: the Swift signature + a canonical body.
fn render_method(
    m: &TraitMethod,
    binding: &HostFnBinding,
    kind: &CanonicalKind,
    host_types: &[HostTypeBinding],
) -> String {
    let sig = render_method_sig(m);
    let mut body = render_swift_body_for_binding(binding, kind, m, host_types);
    if m.name == "`print`" {
        body = body.replace("print(", "Swift::print(");
    }
    format!("func {sig} {{\n{body}\n}}\n")
}

fn swift_role_into_native(
    role: HostRoleRef,
    expression: &str,
    host_types: &[HostTypeBinding],
) -> String {
    match role.resolve(host_types).fixture {
        HostTypeFixture::Role(_) => expression.to_owned(),
        HostTypeFixture::SelectedRole(_) => format!("({expression}).value"),
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

fn swift_role_from_native(
    role: HostRoleRef,
    expression: &str,
    host_types: &[HostTypeBinding],
) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::Role(_) => expression.to_owned(),
        HostTypeFixture::SelectedRole(_) => {
            format!("{}({expression})", swift_selected_role_type(binding))
        }
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

fn render_selected_role_body(
    body: HostFnBodyKind,
    host_types: &[HostTypeBinding],
) -> Option<String> {
    let selected = |role: HostRoleRef| {
        matches!(
            role.resolve(host_types).fixture,
            HostTypeFixture::SelectedRole(_)
        )
    };
    match body {
        HostFnBodyKind::Print { string } if selected(string) => Some(format!(
            "print({}, terminator: \"\")",
            swift_role_into_native(string, "arg0", host_types)
        )),
        HostFnBodyKind::Eprint { string } if selected(string) => Some(format!(
            "FileHandle.standardError.write(Data({}.utf8))",
            swift_role_into_native(string, "arg0", host_types)
        )),
        HostFnBodyKind::PrintI32 { value } if selected(value) => Some(format!(
            "print(String({}), terminator: \"\")",
            swift_role_into_native(value, "arg0", host_types)
        )),
        HostFnBodyKind::NumericToString { value, string }
            if selected(value) || selected(string) =>
        {
            let value_expr = swift_role_into_native(value, "arg0", host_types);
            let rendered = match value.fixture {
                RoleFixture::F32 => format!(
                    "let s = String(Double({value_expr}))\n\treturn {}",
                    swift_role_from_native(
                        string,
                        "s.hasSuffix(\".0\") ? String(s.dropLast(2)) : s",
                        host_types
                    )
                ),
                RoleFixture::F64 => format!(
                    "let s = String({value_expr})\n\treturn {}",
                    swift_role_from_native(
                        string,
                        "s.hasSuffix(\".0\") ? String(s.dropLast(2)) : s",
                        host_types
                    )
                ),
                _ => format!(
                    "return {}",
                    swift_role_from_native(string, &format!("String({value_expr})"), host_types)
                ),
            };
            Some(rendered)
        }
        HostFnBodyKind::Arithmetic { operation, number } if selected(number) => {
            let lhs = swift_role_into_native(number, "arg0", host_types);
            let rhs = swift_role_into_native(number, "arg1", host_types);
            let operator = match operation {
                "add" => "&+",
                "sub" => "&-",
                "mul" => "&*",
                "div" => "/",
                "mod" => "%",
                other => unreachable!("unknown integer arithmetic operation `{other}`"),
            };
            Some(format!(
                "return {}",
                swift_role_from_native(number, &format!("{lhs} {operator} {rhs}"), host_types)
            ))
        }
        HostFnBodyKind::MakeToken { value_i32, .. } if selected(value_i32) => Some(format!(
            "return {}",
            swift_role_into_native(value_i32, "arg0", host_types)
        )),
        HostFnBodyKind::TokenValue { value_i32, .. } if selected(value_i32) => Some(format!(
            "return {}",
            swift_role_from_native(value_i32, "arg0", host_types)
        )),
        _ => None,
    }
}

/// Render the Swift body for `m`, honoring the binding's bespoke body
/// before the canonical-kind dispatch.
fn render_swift_body_for_binding(
    binding: &HostFnBinding,
    kind: &CanonicalKind,
    m: &TraitMethod,
    host_types: &[HostTypeBinding],
) -> String {
    if let Some(body) = render_selected_role_body(binding.body, host_types) {
        return body;
    }
    match binding.body {
        HostFnBodyKind::InstanceMark { .. } => "print(exchangeLabel + \": \" + String(arg0))".to_owned(),
        HostFnBodyKind::CallStep { .. } => {
            "return arg0(Product(head: arg1, tail: Product(head: \"compound-callback\", tail: true)))".to_owned()
        }
        HostFnBodyKind::DirectSumForallEcho { .. } => "print(\"echo\"); return arg0".to_owned(),
        HostFnBodyKind::MakePairCallback { .. } => "return arg0(arg1).head".to_owned(),
        HostFnBodyKind::MakeStep { .. } => {
            "return { (n: Int32) -> Int32 in n + arg0 }".to_owned()
        }
        HostFnBodyKind::BoxMake { .. } => format!("return {}(arg0)", m.ret_type),
        HostFnBodyKind::ChooseRight { .. } => "print(\"choose\"); return arg1".to_owned(),
        HostFnBodyKind::BoxGet { .. } => format!("return arg0.value(as: {}.self)", m.ret_type),
        HostFnBodyKind::MakeToken { .. } | HostFnBodyKind::TokenValue { .. } => {
            "return arg0".to_owned()
        }
        // A polymorphic-function newtype crosses as its exact nominal carrier;
        // hand that exact value back.
        HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot => "return arg0".to_owned(),
        HostFnBodyKind::ObservePacked { .. } => "state.observations += 1; return state.observe!(arg0)".to_owned(),
        HostFnBodyKind::SupplyPacked => r#"state.supplied += 1
let seed = KioRunnerSeed(text: "swift host seed")
let reader: (KioRunnerSeed) -> Int32 = { [state] received in
  precondition(received.text == seed.text)
  state.reads += 1
  return 97
}
return RunnerPackage.Testapi.Types.Packed(Product(head: seed, tail: reader))"#.to_owned(),
        HostFnBodyKind::StagedSecond { .. } => "return arg1".to_owned(),
        HostFnBodyKind::NestedCurriedRoundtrip { .. } => {
            "print(\"round host probe:\", arg0(\"host-left\")(\"host-right\"))\nreturn arg0"
                .to_owned()
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { .. } => {
            "return \"host/\" + arg0(KioUnit())".to_owned()
        }
        HostFnBodyKind::ReturnedForallUnit => {
            format!(
                "precondition(!returnedForallProduced, \"produce called more than once\")\nreturnedForallProduced = true\nprint(\"produce\")\nreturn {}(KioRunnerReturnedForall())",
                m.ret_type
            )
        }
        HostFnBodyKind::TraceUnit { text } => {
            format!("print({text:?})")
        }
        HostFnBodyKind::ForallStageEffects => {
            format!("print(\"create\")\nreturn {}(KioRunnerForallStage())", m.ret_type)
        }
        HostFnBodyKind::StagedUnitCall => {
            "print(\"staged Unit host call\")".to_owned()
        }
        HostFnBodyKind::ApplyPoly { .. } => {
            "return arg0.specialize(asKioType: String.self)(\"rank-n\\n\")".to_owned()
        }
        HostFnBodyKind::MakePairStructural { .. } => {
            let ret = &m.ret_type;
            format!("return {ret}(head: arg0, tail: arg1)")
        }
        HostFnBodyKind::ProducePair { .. } => {
            let ret = &m.ret_type;
            format!("print(\"direct\")\nreturn {ret}(head: 7, tail: \"direct-value\")")
        }
        HostFnBodyKind::SumToString { .. } => {
            "switch arg0 {\n\tcase ._0(let n):\n\t\treturn String(n)\n\tcase ._1(let s):\n\t\treturn s\n\t}".to_owned()
        }
        HostFnBodyKind::UnreachableI32Print { .. } => {
            "fatalError(\"unreachable host fixture\")".to_owned()
        }
        _ => render_swift_body(kind, m),
    }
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
        | HostFnBodyKind::ChooseRight { .. }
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
        | HostFnBodyKind::ObservePacked { .. }
        | HostFnBodyKind::SupplyPacked
        | HostFnBodyKind::TraceUnit { .. }
        | HostFnBodyKind::StagedUnitCall
        | HostFnBodyKind::UnreachableI32Print { .. } => CanonicalKind::Custom,
    }
}

/// Render the exact Swift method signature for `m`. Params are `_ arg0: T`,
/// method binders remain generic, and a unit return (`()`) has no return
/// clause.
fn render_method_sig(m: &TraitMethod) -> String {
    let mut params = Vec::with_capacity(m.arg_types.len());
    for (i, ty) in m.arg_types.iter().enumerate() {
        let rendered = ty.to_owned();
        // A function-typed Swift parameter must be `@escaping` when it can
        // outlive the call. Generated top-level closure types start with `(`
        // and contain ` -> `; a named Product can contain that arrow only in
        // a nested generic argument and must not receive the parameter-only
        // attribute.
        let rendered = if rendered.starts_with('(') && rendered.contains(" -> ") {
            format!("@escaping {rendered}")
        } else {
            rendered
        };
        params.push(format!("_ arg{i}: {rendered}"));
    }
    for (index, parameter) in m.type_params.iter().enumerate() {
        let mentioned = m
            .arg_types
            .iter()
            .chain(std::iter::once(&m.ret_type))
            .any(|ty| {
                ty.split(|character: char| !character.is_alphanumeric() && character != '_')
                    .any(|identifier| identifier == parameter)
            });
        if !mentioned {
            params.push(format!("asKioType{index} _: {parameter}.Type"));
        }
    }
    let ret = &m.ret_type;
    let ret_clause = if ret == "()" {
        String::new()
    } else {
        format!(" -> {ret}")
    };
    let generic = if m.type_params.is_empty() {
        String::new()
    } else {
        format!("<{}>", m.type_params.join(", "))
    };
    format!("{}{generic}({}){ret_clause}", m.name, params.join(", "))
}

/// Render a Swift body for one canonical kind. Sum-shaped returns are
/// built `<EnumAlias>._<k>(payload)` through the emitted ffi alias.
fn render_swift_body(kind: &CanonicalKind, m: &TraitMethod) -> String {
    match kind {
        CanonicalKind::Print => "print(arg0, terminator: \"\")".to_owned(),
        CanonicalKind::PrintI32 => "print(String(arg0), terminator: \"\")".to_owned(),
        CanonicalKind::Eprint => "FileHandle.standardError.write(Data(arg0.utf8))".to_owned(),
        CanonicalKind::Exit => "kioRunnerExit(arg0)".to_owned(),
        CanonicalKind::ReadAsciiLine => render_read_ascii_line(m),
        CanonicalKind::StringLen => "return Int32(Array(arg0.utf8).count)".to_owned(),
        CanonicalKind::StringSlice => render_string_slice(),
        CanonicalKind::StringCodeAt => render_string_code_at(m),
        CanonicalKind::StringConcat => "return arg0 + arg1".to_owned(),
        CanonicalKind::StringEq => "return arg0 == arg1".to_owned(),
        CanonicalKind::StringToInt => render_string_to_int(m),
        CanonicalKind::BoolToString => "return arg0 ? \"true\" : \"false\"".to_owned(),
        CanonicalKind::NumericToString { kind } => numeric_to_string_body(kind),
        CanonicalKind::Arith { op, .. } => arith_body(op, true),
        CanonicalKind::FloatArith { op, .. } => arith_body(op, false),
        CanonicalKind::Cmp { cmp, .. } => cmp_body(cmp),
        CanonicalKind::Loop => render_loop_body(m),
        CanonicalKind::LoopReentry => {
            "func run(_ initial: s) -> r {\n\t\tvar state = initial\n\t\twhile true {\n\t\t\tswitch arg0(Product(head: run, tail: state)) {\n\t\t\tcase ._0(let next): state = next\n\t\t\tcase ._1(let result): return result\n\t\t\t}\n\t\t}\n\t}\n\treturn run(arg1)".to_owned()
        }
        CanonicalKind::Array(op) => render_array_body(op, m),
        CanonicalKind::Custom => format!(
            "fatalError(\"kio-test-runner-swift: no canonical impl for host fn `{}`\")",
            m.name
        ),
        CanonicalKind::MakeScalar => render_make_scalar_body(),
        CanonicalKind::ScalarOf { .. } => "return arg0".to_owned(),
        CanonicalKind::ScalarAs { kind } => render_scalar_as_body(kind, m),
        CanonicalKind::ScalarIsTrue => {
            "if let b = arg0 as? Bool {\n\t\treturn b\n\t}\n\treturn false".to_owned()
        }
    }
}

fn render_make_scalar_body() -> String {
    "switch arg1 {\n\
     \tcase \"I32\", \"Int\":\n\
     \t\tguard let n = Int32(arg0) else { fatalError(\"make_scalar: bad i32\") }\n\
     \t\treturn n\n\
     \tcase \"F64\", \"F32\":\n\
     \t\tguard let f = Double(arg0) else { fatalError(\"make_scalar: bad f64\") }\n\
     \t\treturn f\n\
     \tcase \"String\", \"Str\":\n\
     \t\treturn arg0\n\
     \tcase \"Bool\":\n\
     \t\treturn arg0 == \"t\"\n\
     \tdefault:\n\
     \t\tfatalError(\"make_scalar: unknown representation key \" + arg1)\n\
     \t}"
    .to_owned()
}

fn render_scalar_as_body(kind: &str, m: &TraitMethod) -> String {
    let base = &m.ret_type;
    let swift_ty = match kind {
        "i32" => "Int32",
        "f64" => "Double",
        "str" => "String",
        "bool" => "Bool",
        other => return format!("fatalError(\"scalar_as_{other}: unsupported kind\")"),
    };
    // `. | <Kind>`: arm `_0` is the absent unit value, `_1` the present value.
    format!(
        "if let v = arg0 as? {swift_ty} {{\n\t\treturn {base}._1(v)\n\t}}\n\treturn {base}._0(KioUnit())"
    )
}

fn arith_body(op: &str, wrapping: bool) -> String {
    // Kio integer arithmetic wraps on overflow; Swift's `+`/`-`/`*` trap.
    // Use the wrapping operators for fixed-width integers, the plain ones
    // for floats (which have no `&`-prefixed form).
    let (add, sub, mul) = if wrapping {
        ("&+", "&-", "&*")
    } else {
        ("+", "-", "*")
    };
    match op {
        "add" => format!("return arg0 {add} arg1"),
        "sub" => format!("return arg0 {sub} arg1"),
        "mul" => format!("return arg0 {mul} arg1"),
        "div" => "return arg0 / arg1".to_owned(),
        "mod" => "return arg0 % arg1".to_owned(),
        _ => "return arg0".to_owned(),
    }
}

fn cmp_body(cmp: &str) -> String {
    let s = match cmp {
        "eq" => "==",
        "lt" => "<",
        "leq" | "le" => "<=",
        "gt" => ">",
        "geq" | "ge" => ">=",
        _ => "==",
    };
    format!("return arg0 {s} arg1")
}

fn numeric_to_string_body(kind: &str) -> String {
    // Swift's `String(_:)` for a floating value is the shortest round-trip
    // repr but appends `.0` to whole numbers; kio's `'g'`-style output does
    // not, so strip a trailing `.0` on the float arms.
    match kind {
        "f32" => {
            "let s = String(Double(arg0))\n\treturn s.hasSuffix(\".0\") ? String(s.dropLast(2)) : s"
                .to_owned()
        }
        "f64" => "let s = String(arg0)\n\treturn s.hasSuffix(\".0\") ? String(s.dropLast(2)) : s"
            .to_owned(),
        _ => "return String(arg0)".to_owned(),
    }
}

fn render_string_slice() -> String {
    "let b = Array(arg0.utf8)\n\tif arg1 < 0 || arg1 > arg2 || Int(arg2) > b.count {\n\t\tFileHandle.standardError.write(Data(\"string_slice: invalid range\\n\".utf8))\n\t\tkioRunnerExit(1)\n\t}\n\treturn String(decoding: b[Int(arg1)..<Int(arg2)], as: UTF8.self)".to_owned()
}

fn render_string_code_at(m: &TraitMethod) -> String {
    let base = &m.ret_type;
    format!(
        "let b = Array(arg0.utf8)\n\tif arg1 < 0 || Int(arg1) >= b.count {{\n\t\treturn {base}._1(KioUnit())\n\t}}\n\treturn {base}._0(Int32(b[Int(arg1)]))"
    )
}

fn render_string_to_int(m: &TraitMethod) -> String {
    let base = &m.ret_type;
    format!(
        "guard let n = Int32(arg0) else {{\n\t\treturn {base}._1(KioUnit())\n\t}}\n\treturn {base}._0(n)"
    )
}

fn render_read_ascii_line(m: &TraitMethod) -> String {
    let base = &m.ret_type;
    format!(
        "guard let line = kioReadLine() else {{\n\t\treturn {base}._1(KioUnit())\n\t}}\n\treturn {base}._0(line)"
    )
}

/// `loop`: drive the step callback until it returns the exit arm. The
/// step's `s | r` return is a binary sum; arm `_0` continues, `_1`
/// exits.
fn render_loop_body(_m: &TraitMethod) -> String {
    "var state = arg1\n\twhile true {\n\t\tswitch arg0(state) {\n\t\tcase ._0(let next):\n\t\t\tstate = next\n\t\tcase ._1(let result):\n\t\t\treturn result\n\t\t}\n\t}"
        .to_owned()
}

fn render_array_body(op: &ArrayOp, m: &TraitMethod) -> String {
    let element = m
        .type_params
        .first()
        .expect("an Array host method has one exact element binder");
    let native = format!("KioArray<{element}>");
    let recv = format!("let a: {native} = arg0.value()\n\t");
    let base = &m.ret_type;
    match op {
        ArrayOp::MakeEmpty => format!("return {}({native}())", m.ret_type),
        ArrayOp::MakeFilled => format!(
            "if arg0 < 0 {{ fatalError(\"array_make_filled: negative size\") }}\n\tlet a = {native}()\n\tvar i: Int32 = 0\n\twhile i < arg0 {{ a.v.append(arg1); i += 1 }}\n\treturn {}(a)",
            m.ret_type
        ),
        ArrayOp::Len => format!("{recv}return Int32(a.v.count)"),
        ArrayOp::Get => format!(
            "{recv}if arg1 < 0 || Int(arg1) >= a.v.count {{ fatalError(\"array_get: out of bounds\") }}\n\treturn a.v[Int(arg1)]"
        ),
        ArrayOp::Set => format!(
            "{recv}if arg1 < 0 || Int(arg1) >= a.v.count {{ fatalError(\"array_set: out of bounds\") }}\n\ta.v[Int(arg1)] = arg2"
        ),
        ArrayOp::Push => format!("{recv}a.v.append(arg1)"),
        ArrayOp::PopBack => format!(
            "{recv}if a.v.isEmpty {{ return {base}._1(KioUnit()) }}\n\tlet last = a.v.removeLast()\n\treturn {base}._0(last)"
        ),
        ArrayOp::Swap => format!(
            "{recv}let n = a.v.count\n\tif arg1 < 0 || Int(arg1) >= n || arg2 < 0 || Int(arg2) >= n {{ fatalError(\"array_swap: out of bounds\") }}\n\ta.v.swapAt(Int(arg1), Int(arg2))"
        ),
        ArrayOp::Clear => format!("{recv}a.v.removeAll()"),
        ArrayOp::Clone => format!(
            "{recv}let c = {native}()\n\tc.v = a.v\n\treturn {}(c)",
            m.ret_type
        ),
    }
}

/// The runner's backing for the canonical `host type Array[T];`: a
/// reference cell (reference semantics matching JS arrays).
const KIO_ARRAY_DECL: &str = "final class KioArray<T> { var v: [T] = [] }\n\n";

/// Stdin line reader backing `read_ascii_line` (ASCII-validated).
const STDIN_READER_DECL: &str = "func kioReadLine() -> String? {\n\tguard let line = readLine(strippingNewline: true) else { return nil }\n\tfor b in line.utf8 {\n\t\tif b > 127 {\n\t\t\tFileHandle.standardError.write(Data(\"read_ascii_line: non-ASCII input\\n\".utf8))\n\t\t\tkioRunnerExit(1)\n\t\t}\n\t}\n\treturn line\n}\n\n";

/// Resolve the process exit function outside the provider that implements `exit`.
const PROCESS_EXIT_DECL: &str =
    "func kioRunnerExit(_ status: Int32) -> Never {\n\texit(min(125, max(0, status)))\n}\n\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swiftpm_build_stages_only_the_selected_modules_sources() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let source = root.join("Sources/Billing");
        fs::create_dir_all(&source).unwrap();
        fs::write(root.join("Package.swift"), "manifest").unwrap();
        fs::write(root.join("API.swift"), "stale source").unwrap();
        fs::create_dir(root.join("Sources/Other")).unwrap();
        fs::write(root.join("Sources/Other/API.swift"), "other module").unwrap();
        fs::write(source.join("Extra.swift"), "unlisted source").unwrap();
        let expected = [
            "API.swift",
            "HostRequirements.swift",
            "Implementation.swift",
            "KioRuntime.swift",
            "Values.swift",
        ]
        .map(|file| {
            fs::write(source.join(file), file).unwrap();
            (PathBuf::from(file), file.as_bytes().to_vec())
        });
        let mut files = Vec::new();
        collect_swift_files(root, "Billing", &mut files).unwrap();
        files.sort();
        assert_eq!(files, expected);
        let mut flat = Vec::new();
        collect_swift_files(&source, "Billing", &mut flat).unwrap();
        flat.sort();
        assert_eq!(flat, files);
        let error = collect_swift_files(root, "Other", &mut Vec::new()).unwrap_err();
        assert!(error.contains("HostRequirements.swift"), "{error}");
    }

    #[test]
    fn swiftpm_source_dir_preserves_unrepresentable_module_names() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        fs::write(root.join("Package.swift"), "manifest").unwrap();
        let sources = root.join("Sources");
        for module in ["Con", "LPT1", &"A".repeat(256)] {
            assert_eq!(swift_source_dir(root, module).unwrap(), sources);
        }
        for module in ["Con_", "LPT10", &"A".repeat(255)] {
            assert_eq!(
                swift_source_dir(root, module).unwrap(),
                sources.join(module)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn native_input_coexist_counts_both_linked_packages() {
        use compiler_admission::NATIVE_INPUT_PRECAUTION_BYTES as LIMIT;
        for (bytes, driver_class) in [(1, "ordinary"), (LIMIT / 2, "native")] {
            let fixture = tempfile::TempDir::new().unwrap();
            let a = fixture.path().join("a");
            let b = fixture.path().join("b");
            let first_sources = a.join("Sources/First");
            for dir in [&first_sources, &b] {
                fs::create_dir_all(dir).unwrap();
                for file in MODULE_SOURCES {
                    let size = if file == "API.swift" {
                        bytes as usize
                    } else {
                        0
                    };
                    fs::write(dir.join(file), vec![b' '; size]).unwrap();
                }
            }
            fs::write(a.join("Package.swift"), "manifest").unwrap();
            let observer = compiler_observer::admission_probe(fixture.path());
            let admission =
                compiler_admission::CompilerAdmission::shared(fixture.path().join("schedule"), 4)
                    .unwrap();
            assert_eq!(
                run_coexist(
                    &a,
                    &ArtifactIdentity {
                        package_name: "first".to_owned(),
                        namespace: "First".into()
                    },
                    &b,
                    &ArtifactIdentity {
                        package_name: "second".to_owned(),
                        namespace: "Second".into()
                    },
                    &observer,
                    &admission,
                )
                .unwrap(),
                0
            );
            let classes =
                fs::read_to_string(fixture.path().join("admission-probe.classes")).unwrap();
            assert_eq!(
                classes.lines().collect::<Vec<_>>(),
                ["ordinary", "ordinary", driver_class]
            );
        }
    }

    #[test]
    fn trace_unit_effects_are_not_suppressed_by_simulated_failure() {
        for protocol in [
            RunnerProtocol::TypeOnlyStageTrace,
            RunnerProtocol::ReturnedForallCallByValue,
        ] {
            let host = swift_host_api_for_protocol(protocol);
            let driver = build_driver("TraceProbe", &host, protocol);
            assert!(!driver.contains("returnedForallFailed"), "{driver}");
            assert!(driver.contains("print(\"observe\")"));
            assert!(driver.contains("print(\"consume\")"));
            assert!(!driver.contains("print(\"caught\")"));
        }
    }

    #[test]
    fn coexist_swiftc_uses_the_shared_outer_observer_shape() {
        let observer = CompilerObserver::for_test("observe");
        let command = coexist_swiftc_command(&observer);
        assert_eq!(command.get_program(), "observe");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["swiftc"]);
    }

    #[test]
    fn method_signature_only_marks_top_level_closures_escaping() {
        let method = TraitMethod {
            name: "accept".to_owned(),
            type_params: Vec::new(),
            arg_types: vec![
                "(Swift.Int) -> Swift.Int".to_owned(),
                "Product<(Swift.Int) -> Swift.Int, Swift.Int>".to_owned(),
            ],
            ret_type: "()".to_owned(),
            where_clause: String::new(),
        };

        assert_eq!(
            render_method_sig(&method),
            "accept(_ arg0: @escaping (Swift.Int) -> Swift.Int, _ arg1: Product<(Swift.Int) -> Swift.Int, Swift.Int>)"
        );
    }

    #[test]
    fn main_call_uses_the_exact_declaring_module() {
        assert_eq!(swift_main_call("main"), "pkg.main.main()\n");
        assert_eq!(swift_main_call("testapi/main"), "pkg.testapi.main.main()\n");
        assert_eq!(swift_main_call("prog"), "pkg.prog.main()\n");
        assert_eq!(swift_main_call("api"), "pkg.api.main()\n");
    }

    #[test]
    fn artifact_module_is_the_verbatim_swift_handle() {
        let host = swift_host_api_for_protocol(RunnerProtocol::Empty);
        for (module, handle) in [
            ("Demo", "Package"),
            ("Host", "Package"),
            ("Package", "Package_"),
            ("FooBar", "Package"),
            ("KioPkg__uFooBar", "Package"),
        ] {
            let driver = build_driver(module, &host, RunnerProtocol::Empty);
            assert!(
                driver.contains(&format!("struct StubHost: {module}Host")),
                "{driver}"
            );
            assert!(
                driver.contains(&format!("{module}::create(host: StubHost())"))
                    && driver.contains(&format!(
                        "typealias RunnerPackage = {module}::{handle}<StubHost>"
                    )),
                "{driver}"
            );
        }
    }

    #[test]
    fn export_driver_uses_native_facade_selectors() {
        let body = render_export_driver(ExportDriver::NewtypeVisibilityFacade, "pkg.testapi", true)
            .expect("driver");
        assert!(body.contains("pkg.testapi.types.makeA"));
        assert!(body.contains("RunnerPackage.Testapi.Types.ConstructorOnly("));

        let body = render_export_driver(ExportDriver::MultilabelRoundtrip, "pkg.testapi", true)
            .expect("driver");
        assert!(body.contains("row.head.value"));
    }

    #[test]
    fn public_word_names_driver_pins_affixes_and_nested_selectors() {
        let body =
            render_export_driver(ExportDriver::PublicWordNames, "pkg", false).expect("driver");
        for literal in [
            "wordApi.readWord()",
            "wordApi._readWord()",
            "wordApi.readWord_()",
            "wordApi._readWord_()",
            "wordApi.readWord__()",
            "RunnerPackage.WordApi.WordNodes._WordBox__(55)",
            "boxed.value",
            "wordNodes.keepWord(66)",
            "wordApi.keepPair(Product(",
            "pair.head.value",
            "pair.tail.value",
        ] {
            assert!(body.contains(literal), "{body}");
        }
    }

    #[test]
    fn multilabel_driver_constructs_and_projects_nominal_fields() {
        let body = render_export_driver(ExportDriver::MultilabelRoundtrip, "pkg.testapi", true)
            .expect("multilabel driver");

        assert!(
            body.contains("head: RunnerPackage.Testapi.Main.A(42), tail: RunnerPackage.Testapi.Main.B(\"shown\\n\")"),
            "{body}"
        );
        assert!(
            body.contains(
                "head: RunnerPackage.Testapi.Main.A(88), tail: RunnerPackage.Testapi.Main.B(\"99\")"
            ),
            "{body}"
        );
        assert!(body.contains("row.head.value"), "{body}");
        assert!(body.contains("row.tail.value"), "{body}");
        assert!(!body.contains("head: 42"), "{body}");
        assert!(!body.contains("tail: \"shown\\n\""), "{body}");
        assert!(!body.contains("print(row.head)"), "{body}");
        assert!(!body.contains("print(row.tail)"), "{body}");
    }

    #[test]
    fn wide_callable_driver_preserves_the_grouped_product_parameter() {
        let body = render_export_driver(ExportDriver::WideCallable, "pkg.testapi", true)
            .expect("wide callable driver");

        assert!(
            body.contains(
                "let callbackArgs: RunnerPackage.Testapi.Main.MakeSelectResultArgument = Product("
            ),
            "{body}"
        );
        assert!(
            body.contains("pkg.testapi.main.makeSelect()(callbackArgs)"),
            "{body}"
        );
        assert_eq!(body.matches("Int32(").count(), WIDE_CALLABLE_SLOT_COUNT * 2);
        assert!(!body.contains("makeSelect()(Int32("), "{body}");
    }

    #[test]
    fn rejects_removed_main_entry_option() {
        assert_eq!(run(&["--main-entry=function".to_owned()]), EXIT_USAGE);
    }

    #[test]
    fn role_assoc_inventory_comes_from_the_exact_protocol_contract() {
        let print_host = swift_host_api_for_protocol(RunnerProtocol::TestApiPrintLogicBool);
        assert!(print_host.assoc_types().any(|item| {
            item.name == "Later_bool"
                && item.role == "bool"
                && item.boundary_name.as_deref() == Some("logic__LaterBool")
        }));
        let driver = build_driver("Demo", &print_host, RunnerProtocol::TestApiPrintLogicBool);
        assert!(driver.contains("typealias `LaterBool` = Swift::Bool"));
    }

    #[test]
    fn current_owner_names_keep_colliding_paths_distinct() {
        let mut host = swift_host_api_for_protocol(RunnerProtocol::HostStagedUnitCall);
        let mut first = host.functions[0].clone();
        let mut second = first.clone();
        first.identity.module = "api/child".to_owned();
        second.identity.module = "api_child".to_owned();
        host.types.clear();
        host.functions = vec![second, first];
        let names = SwiftRunnerHostNames::new(&host, "Demo");
        assert_eq!(names.name("getter", "api/child", ""), "`apiChild`");
        assert_eq!(names.name("getter", "api_child", ""), "`apiChild_`");
        assert_eq!(
            names.name("associated", "api/child", ""),
            "`ApiChildProvider`"
        );
        assert_eq!(
            names.name("associated", "api_child", ""),
            "`ApiChildProvider_`"
        );
    }

    #[test]
    fn provider_names_use_their_actual_swift_lexical_scope() {
        let mut host = swift_host_api_for_protocol(RunnerProtocol::GeneratedControlMain);
        let mut nested = host.functions[0].clone();
        nested.identity.module = "prog/host".to_owned();
        host.functions.push(nested);
        for leaf in ["Prog", "Swift", "Root", "Type", "Protocol", "Prog_host"] {
            let mut binding = host.types[0].clone();
            binding.identity.module = "prog".to_owned();
            binding.identity.leaf = leaf.to_owned();
            host.types.push(binding);
        }
        let names = SwiftRunnerHostNames::new(&host, "Prog");

        assert_eq!(names.name("module", "prog", ""), "`Prog`");
        assert_eq!(names.name("module", "prog/host", ""), "`Host`");
        assert_eq!(names.name("protocol", "prog", ""), "`Host_`");
        assert_eq!(names.name("type", "prog", "Prog"), "`Prog`");
        assert_eq!(names.name("type", "prog", "Swift"), "`Swift`");
        assert_eq!(runner_provider_type("Int32", &host, &names), "Swift::Int32");
        for reserved in ["Root", "Type", "Protocol", "Prog_host"] {
            assert_eq!(
                names.name("type", "prog", reserved),
                format!("`{}_`", runner_type_stem(reserved)),
            );
        }
    }

    #[test]
    fn selected_role_fixture_drives_the_distinct_i32_host_type() {
        let protocol = RunnerProtocol::NewtypeVisibilityFacade;
        let contract = protocol.contract();
        assert_eq!(
            contract.host_types[0].fixture,
            HostTypeFixture::SelectedRole(RoleFixture::I32)
        );

        let api = swift_host_api_for_protocol(protocol);
        let assoc = api
            .assoc_types()
            .next()
            .expect("selected I32 contract binding");
        let binding = &contract.host_types[0];
        let selected = swift_selected_role_type(binding);
        assert_eq!(
            swift_assoc_fixture_type(contract, assoc),
            Some(selected.clone())
        );

        let driver = build_driver("Demo", &api, protocol);
        assert!(driver.contains(&swift_selected_role_decl(binding, RoleFixture::I32)));
        assert!(driver.contains(&format!(" = {selected}")));

        let selected = HostRoleRef::new("testapi", "I32", RoleFixture::I32);
        let ordinary = HostRoleRef::new("testapi", "Int", RoleFixture::I32);
        let exact_types = [
            HostTypeBinding::selected_role("testapi", "I32", RoleFixture::I32),
            HostTypeBinding::role("testapi", "Int", RoleFixture::I32),
        ];
        assert_eq!(
            swift_role_ref_type(selected, &exact_types),
            swift_selected_role_type(&exact_types[0])
        );
        assert_eq!(
            swift_role_ref_type(ordinary, &exact_types),
            "Int32".to_owned()
        );
        let binding = HostFnBinding {
            module: "testapi/io",
            leaf: "print_i32",
            body: HostFnBodyKind::PrintI32 { value: selected },
        };
        assert_eq!(
            swift_method(&binding, &exact_types).arg_types,
            [swift_selected_role_type(&exact_types[0])]
        );
    }

    #[test]
    fn selected_role_markers_preserve_each_exact_host_type_identity() {
        let bindings = RunnerProtocol::HostTypeRoundtrip.contract().host_types;
        let selected = bindings
            .iter()
            .filter(|binding| matches!(binding.fixture, HostTypeFixture::SelectedRole(_)))
            .map(swift_selected_role_type)
            .collect::<Vec<_>>();

        assert_eq!(selected.len(), 3);
        assert_ne!(selected[0], selected[1]);
        assert_ne!(selected[1], selected[2]);
        let api = swift_host_api_for_protocol(RunnerProtocol::HostTypeRoundtrip);
        let driver = build_driver("Demo", &api, RunnerProtocol::HostTypeRoundtrip);
        for marker in selected {
            assert!(driver.contains(&format!("struct {marker}")), "{driver}");
            assert!(driver.contains(&format!(" = {marker}")), "{driver}");
        }
    }

    #[test]
    fn empty_protocol_uses_only_its_declared_contract_inventory() {
        let api = swift_host_api_for_protocol(RunnerProtocol::Empty);
        assert_eq!(
            api.types.len(),
            RunnerProtocol::Empty.contract().host_types.len()
        );
        assert_eq!(
            api.functions.len(),
            RunnerProtocol::Empty.contract().host_fns.len()
        );
        let driver = build_driver("Demo", &api, RunnerProtocol::Empty);
        assert!(!driver.contains("__KioRunnerEmptyHostType"));
    }

    #[test]
    fn host_type_roundtrip_binds_exact_token_member() {
        let api = swift_host_api_for_protocol(RunnerProtocol::HostTypeRoundtrip);
        let driver = build_driver("Demo", &api, RunnerProtocol::HostTypeRoundtrip);
        assert!(driver.contains("typealias `Token` = Swift::Int32"));
        assert!(driver.contains("StubHost.`TestapiProvider`.`Token`"));
        let make_token = api
            .functions
            .iter()
            .find(|entry| {
                entry.identity.module == "testapi/opaque" && entry.identity.leaf == "make_token"
            })
            .map(|entry| &entry.rendered)
            .expect("make_token fixture");
        assert_eq!(make_token.arg_types[0], "KioRunnerSelected_testapi__I32");
        assert_eq!(make_token.ret_type, "testapi__Token");
        let token_value = api
            .functions
            .iter()
            .find(|entry| {
                entry.identity.module == "testapi/opaque" && entry.identity.leaf == "token_value"
            })
            .map(|entry| &entry.rendered)
            .expect("token_value fixture");
        assert_eq!(token_value.arg_types[0], "testapi__Token");
        assert_eq!(token_value.ret_type, "KioRunnerSelected_testapi__I32");
    }

    #[test]
    fn existential_newtype_driver_uses_exact_callable_carriers() {
        let protocol = RunnerProtocol::NewtypeVisibilityFacade;
        let api = swift_host_api_for_protocol(protocol);
        let driver = build_driver("Demo", &api, protocol);
        let unit = swift_existential_continuation("Existential_unit");
        let empty = swift_existential_continuation("Existential_empty");

        assert!(
            driver.contains(&format!(
                "struct KioRunnerExistentialUnitContinuation: {unit}Implementation"
            )),
            "{driver}"
        );
        assert!(
            driver.contains(&format!(
                "struct KioRunnerExistentialEmptyContinuation: {empty}Implementation"
            )),
            "{driver}"
        );
        assert!(driver.contains("existential.value.specialize("));
        assert!(driver.contains("existentialEmpty.value.specialize("));
        assert!(driver.contains(
            "typealias Outer0 = RunnerPackage.Testapi.Types.RecursiveExistentialFunction"
        ));
    }

    #[test]
    fn returned_forall_host_uses_the_exact_typed_carrier_wrapper() {
        let protocol = RunnerProtocol::ReturnedForallCallByValue;
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit))
            .expect("returned-forall binding");
        let method = swift_method(binding, contract.host_types);
        assert_eq!(method.ret_type, "RunnerPackage.Testapi.Main.ProduceResult");

        let api = swift_host_api_for_protocol(protocol);
        let driver = build_driver("Demo", &api, protocol);
        assert!(
            driver.contains(
                "struct KioRunnerReturnedForall: RunnerPackage.Testapi.Main.ProduceResultImplementation"
            ),
            "{driver}"
        );
        assert!(
            driver.contains("func specialize<KioType_0>(_: KioType_0.Type) -> KioUnit"),
            "{driver}"
        );
        assert!(
            driver.contains(
                "return RunnerPackage.Testapi.Main.ProduceResult(KioRunnerReturnedForall())"
            ),
            "{driver}"
        );
    }

    #[test]
    fn interleaved_stage_host_method_selects_phantom_generic_slots() {
        let protocol = RunnerProtocol::HostInterleavedStageRoundtrip;
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::StagedSecond { .. }))
            .expect("interleaved-stage host binding");
        let method = swift_method(binding, contract.host_types);

        assert_eq!(method.type_params, ["A", "B"]);
        assert_eq!(method.arg_types, ["String", "String"]);
        assert_eq!(method.ret_type, "String");
        assert_eq!(
            render_method_sig(&method),
            "staged<A, B>(_ arg0: String, _ arg1: String, asKioType0 _: A.Type, asKioType1 _: B.Type) -> String"
        );

        let driver = build_driver("Demo", &swift_host_api_for_protocol(protocol), protocol);
        assert!(
            driver.contains("func `staged`<A, B>(_ arg0: Swift::String, _ arg1: Swift::String, asKioType0 _: A.Type, asKioType1 _: B.Type) -> Swift::String"),
            "{driver}"
        );
        assert!(
            !driver.contains("func `staged`(_ arg0: Swift::String, _ arg1: Swift::String)"),
            "{driver}"
        );
    }

    #[test]
    fn staged_unit_host_method_keeps_its_generic_slots_and_phantom_selector() {
        let protocol = RunnerProtocol::HostStagedUnitCall;
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::StagedUnitCall))
            .expect("staged-Unit host binding");
        let method = swift_method(binding, contract.host_types);

        assert_eq!(method.type_params, ["KioType_0", "KioType_1"]);
        assert_eq!(method.arg_types, ["KioType_0"]);
        assert_eq!(method.ret_type, "()");
        assert_eq!(
            render_method_sig(&method),
            "staged<KioType_0, KioType_1>(_ arg0: KioType_0, asKioType1 _: KioType_1.Type)"
        );

        let driver = build_driver("Demo", &swift_host_api_for_protocol(protocol), protocol);
        assert!(
            driver.contains("func `staged`<KioType_0, KioType_1>(_ arg0: KioType_0, asKioType1 _: KioType_1.Type)"),
            "{driver}"
        );
        assert!(!driver.contains("func `staged`(_ arg0: Any)"), "{driver}");
    }

    #[test]
    fn structural_slots_keep_exact_host_and_callable_parameters() {
        let text_contract = RunnerProtocol::TestApiTextRootInt.contract();
        let string_code_at_binding = text_contract
            .host_fns
            .iter()
            .find(|binding| binding.leaf == "string_code_at")
            .expect("text protocol string_code_at");
        let string_code_at =
            swift_canonical_method(string_code_at_binding, text_contract.host_types);
        assert_eq!(string_code_at.ret_type, "Sum<Int32, KioUnit>");

        let compute_contract = RunnerProtocol::TestApiComputeRoot.contract();
        let loop_binding = compute_contract
            .host_fns
            .iter()
            .find(|binding| binding.leaf == "loop")
            .expect("compute protocol loop");
        let loop_method = swift_canonical_method(loop_binding, compute_contract.host_types);
        assert_eq!(loop_method.arg_types[0], "(s) -> Sum<s, r>");

        let array_contract = RunnerProtocol::TestApiArray.contract();
        let array_pop_binding = array_contract
            .host_fns
            .iter()
            .find(|binding| {
                matches!(
                    binding.body,
                    HostFnBodyKind::Array {
                        operation: "pop-back",
                        ..
                    }
                )
            })
            .expect("array pop protocol binding");
        let array_pop = swift_canonical_method(array_pop_binding, array_contract.host_types);
        assert_eq!(array_pop.ret_type, "Sum<t, KioUnit>");

        let type_roundtrip = render_export_driver(ExportDriver::TypeRoundtrip, "pkg.testapi", true)
            .expect("type-roundtrip export driver");
        assert!(type_roundtrip.contains("Product("));
    }

    #[test]
    fn loop_signature_keeps_the_exact_function_identity() {
        let binding = HostFnBinding {
            module: "misleading/module",
            leaf: "not_loop",
            body: HostFnBodyKind::Loop,
        };

        let method = swift_canonical_method(&binding, &[]);
        assert_eq!(method.name, "notLoop");
        assert!(method.where_clause.is_empty());
        assert_eq!(method.arg_types[0], "(s) -> Sum<s, r>");
    }

    #[test]
    fn array_methods_use_the_exact_parameterized_host_carrier() {
        let api = swift_host_api_for_protocol(RunnerProtocol::TestApiArray);
        let pop_binding = RunnerProtocol::TestApiArray
            .contract()
            .host_fns
            .iter()
            .find(|binding| {
                matches!(
                    binding.body,
                    HostFnBodyKind::Array {
                        operation: "pop-back",
                        ..
                    }
                )
            })
            .expect("array pop protocol binding");
        assert!(matches!(
            canonical_kind(pop_binding.body),
            CanonicalKind::Array(ArrayOp::PopBack)
        ));
        let driver = build_driver("Demo", &api, RunnerProtocol::TestApiArray);
        assert!(driver.contains(KIO_ARRAY_DECL));
        assert!(!driver.contains("typealias testapi__Array"));
        assert!(driver.contains("KioApply1<RunnerPackage.Testapi.ArrayConstructor, t>"));
        assert!(driver.contains("let a: KioArray<t> = arg0.value()"));
    }
}
