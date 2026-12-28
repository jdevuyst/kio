//! Independent Haskell host for a generated Kio library.
//!
//! The protocol supplies exact source identities and native host behavior.
//! The runner derives public owner names independently, implements capability
//! classes, and invokes the generated package through exposed Cabal modules.
//! Its isolated offline project, manifests, GHC and Cabal identities, and
//! optimization profile feed the shared executable cache.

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
#[path = "../haskell/abi.rs"]
mod haskell_abi;
#[path = "../haskell/bin_cache/mod.rs"]
mod haskell_cache;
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

use artifact_identity::{ArtifactIdentity, ArtifactIdentityArgs};
use canonical::{ArrayOp, CanonicalKind};
use compiler_observer::CompilerObserver;
use haskell_cache::{HaskellBuildTree, HaskellCache, ghc_identity};
use host_api::{AssocType, HostApi, TraitMethod};
use opt_profile::OptProfile;
use protocol::{
    ExportDriver, HostFnBinding, HostFnBodyKind, HostRoleRef, HostTypeBinding, HostTypeFixture,
    HostTypeIdentity, NUMERIC_LITERAL_SAMPLES, NumericLiteralExpected, ProtocolExecution,
    RoleFixture, RunnerProtocol, WIDE_CALLABLE_SLOT_COUNT,
};
use runner::{EXIT_RUNTIME_FAILURE, EXIT_USAGE, TestRunner};
use runner_cache_env::RunnerCacheConfig;

const USAGE: &str = "\
Usage: kio-test-runner-haskell --package-name <name> [options] <output-dir>
       kio-test-runner-haskell --protocol coexist --package-name <first>
           --package-name <second> [options] <first-dir> <second-dir>

Compile and run the Haskell module emitted by `kio build haskell` and
report the exit code.

Arguments:
  <output-dir>      Directory containing the emitted Haskell package
                    library source and Cabal package manifest.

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
                    Optional Rust compiler cache wrapper. The Haskell
                    runner ignores it because sccache does not wrap `ghc`.

  KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER
                    Optional internal debug executable placed outermost
                    around each actual Cabal command. The value is one
                    opaque executable, not shell syntax.

  KIO_TEST_RUNNER_CACHE_DISABLE
                    Optional. Set to 1 to disable persistent runner
                    cache behavior and compiler wrappers; the runner
                    uses a fresh temporary cache for the invocation. The
                    debug compiler observer remains active. Empty, unset,
                    or 0 means enabled; any other value is an error.

  KIO_TEST_RUNNER_PROFILE
                    Optional. Optimization profile for the compile:
                    `unoptimized` or `default` (both -O0; ghc's mild -O1
                    costs real compile time, so default stays cheap), or
                    `optimized` (-O2). Defaults to `default`. --profile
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

    // The coexist protocol is the one two-artifact protocol: exactly two
    // positional output dirs; every other protocol takes exactly one.
    let is_coexist = matches!(
        protocol.contract().execution,
        ProtocolExecution::Invoke(ExportDriver::Coexist)
    );
    let (dir, coexist_second) = match (is_coexist, positional.as_slice()) {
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
    let expected_packages = if is_coexist { 2 } else { 1 };
    let identities = match identity_args.resolve("haskell", expected_packages) {
        Ok(identities) => identities,
        Err(e) => {
            eprintln!("error: {e}");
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

    let profile = match OptProfile::resolve(profile_override) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };

    let r = HaskellRunner {
        cache_config,
        compiler_observer,
        compiler_admission,
        protocol,
        profile,
        identities,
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

struct HaskellRunner {
    cache_config: RunnerCacheConfig,
    compiler_observer: CompilerObserver,
    compiler_admission: compiler_admission::CompilerAdmission,
    protocol: RunnerProtocol,
    identities: Vec<ArtifactIdentity>,
    /// The `--profile`-selected optimization level (see [`opt_profile`]);
    /// maps to ghc's `-O0` (unoptimized/default) or `-O2` (optimized) and
    /// feeds the build cache key.
    profile: OptProfile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ContractHostType {
    assoc: AssocType,
    module_path: String,
    source_name: String,
    param_kind_arities: Vec<usize>,
    fixture: HostTypeFixture,
}

impl TestRunner for HaskellRunner {
    fn host_api(&self) -> HostApi {
        let ns = self.identities[0].namespace.as_str();
        haskell_host_api_for_protocol(
            self.protocol,
            &PublicOwners::new(ns, &self.identities[0].package_name),
        )
    }

    fn execute_artifact(
        &self,
        output_dir: &Path,
        host: &HostApi,
        protocol: RunnerProtocol,
    ) -> Result<i32, String> {
        let ns = self.identities[0].namespace.as_str();
        let host_types = contract_host_types(protocol);
        let mut files = Vec::new();
        collect_haskell_files(output_dir, &mut files)?;
        let dependency = cabal_dependency(&files)?.to_owned();
        let driver = build_driver(
            host,
            protocol,
            ns,
            &self.identities[0].package_name,
            &dependency,
            &host_types,
        )?;

        for (path, _) in &mut files {
            *path = PathBuf::from("package0").join(&*path);
        }
        files.push((PathBuf::from("host/Main.hs"), driver.into_bytes()));
        add_host_project(&mut files, &[&dependency]);
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let ghc_id = ghc_identity().map_err(|e| format!("probing ghc identity: {e}"))?;
        let tree = HaskellBuildTree {
            ghc_identity: ghc_id,
            files,
            profile: self.profile,
        };

        // The cache builds an isolated Cabal project on a miss.
        let (cache, _disabled_cache_temp) = self.open_cache()?;

        let bin_path = cache
            .get_or_compile_bin(&tree)
            .map_err(|e| format!("building Haskell bin for {}: {e}", output_dir.display()))?;

        let status = Command::new(&bin_path)
            .status()
            .map_err(|e| format!("spawning driver bin {}: {e}", bin_path.display()))?;
        Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
    }
}

impl HaskellRunner {
    fn open_cache(&self) -> Result<(HaskellCache, Option<tempfile::TempDir>), String> {
        let (cache_dir, max_bytes, disabled_cache_temp, cache_label) = match &self.cache_config {
            RunnerCacheConfig::Persistent {
                cache_dir,
                compiler_wrapper: _,
                max_bytes,
            } => (cache_dir.clone(), *max_bytes, None, "haskell build cache"),
            RunnerCacheConfig::Disabled => {
                let temp = tempfile::TempDir::new()
                    .map_err(|e| format!("cannot create disabled-cache tempdir: {e}"))?;
                (
                    temp.path().to_path_buf(),
                    None,
                    Some(temp),
                    "disabled-cache temp haskell cache",
                )
            }
        };
        let cache = HaskellCache::open(
            cache_dir.clone(),
            None,
            self.compiler_observer.clone(),
            max_bytes,
            self.compiler_admission.clone(),
        )
        .map_err(|e| format!("cannot open {cache_label} at {}: {e}", cache_dir.display()))?;
        Ok((cache, disabled_cache_temp))
    }
    /// Build two isolated libraries into one host project and run both.
    fn run_coexist(&self, dir_a: &Path, dir_b: &Path) -> Result<i32, String> {
        let ns_a = self.identities[0].namespace.as_str();
        let ns_b = self.identities[1].namespace.as_str();
        if ns_a == ns_b {
            return Err(format!(
                "coexist requires two distinct package namespaces; both artifacts are `{ns_a}`"
            ));
        }
        let host_types_a = contract_host_types(self.protocol);
        let host_types_b = contract_host_types(self.protocol);
        let mut package_a = Vec::new();
        let mut package_b = Vec::new();
        collect_haskell_files(dir_a, &mut package_a)?;
        collect_haskell_files(dir_b, &mut package_b)?;
        let dependency_a = cabal_dependency(&package_a)?.to_owned();
        let dependency_b = cabal_dependency(&package_b)?.to_owned();
        if dependency_a == dependency_b {
            return Err(format!(
                "coexist requires distinct Cabal package names; both artifacts declare `{dependency_a}`"
            ));
        }
        let all_source_files: Vec<_> = package_a.iter().chain(&package_b).cloned().collect();
        let (host_module_a, host_module_b) = coexist_host_module_names(&all_source_files);
        let driver = coexist_driver_source(
            CoexistingPackage {
                namespace: ns_a,
                source_package: &self.identities[0].package_name,
                dependency: &dependency_a,
                host_module: &host_module_a,
                host_types: &host_types_a,
            },
            CoexistingPackage {
                namespace: ns_b,
                source_package: &self.identities[1].package_name,
                dependency: &dependency_b,
                host_module: &host_module_b,
                host_types: &host_types_b,
            },
        )?;
        let mut files: Vec<(PathBuf, Vec<u8>)> = package_a
            .into_iter()
            .map(|(path, bytes)| (PathBuf::from("package0").join(path), bytes))
            .chain(
                package_b
                    .into_iter()
                    .map(|(path, bytes)| (PathBuf::from("package1").join(path), bytes)),
            )
            .collect();
        files.push((PathBuf::from("host/Main.hs"), driver.main.into_bytes()));
        files.push((
            PathBuf::from(format!("host/{host_module_a}.hs")),
            driver.host_a.into_bytes(),
        ));
        files.push((
            PathBuf::from(format!("host/{host_module_b}.hs")),
            driver.host_b.into_bytes(),
        ));
        add_host_project(&mut files, &[&dependency_a, &dependency_b]);
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let ghc_id = ghc_identity().map_err(|e| format!("probing ghc identity: {e}"))?;
        let tree = HaskellBuildTree {
            ghc_identity: ghc_id,
            files,
            profile: self.profile,
        };
        let (cache, _disabled_cache_temp) = self.open_cache()?;
        let bin_path = cache
            .get_or_compile_bin(&tree)
            .map_err(|e| format!("building Haskell coexist bin: {e}"))?;
        let status = Command::new(&bin_path)
            .status()
            .map_err(|e| format!("spawning driver bin {}: {e}", bin_path.display()))?;
        Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
    }
}

/// Assemble an isolated native Cabal host project around emitted libraries.
/// Its manifest and project bytes participate in the binary cache key.
fn add_host_project(files: &mut Vec<(PathBuf, Vec<u8>)>, dependencies: &[&str]) {
    let packages = (0..dependencies.len())
        .map(|index| format!("package{index}"))
        .chain(std::iter::once("host".to_owned()))
        .collect::<Vec<_>>()
        .join(" ");
    // Only the linked host executable is published to the runner cache.
    let project = format!("packages: {packages}\nactive-repositories: :none\nshared: False\n");
    let dependencies = dependencies.join(", ");
    let other_modules = files
        .iter()
        .filter_map(|(path, _)| {
            let relative = path.strip_prefix("host").ok()?;
            if relative == Path::new("Main.hs") || relative.extension()? != "hs" {
                return None;
            }
            Some(
                relative
                    .with_extension("")
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "."),
            )
        })
        .collect::<Vec<_>>();
    let modules = if other_modules.is_empty() {
        String::new()
    } else {
        format!("  other-modules: {}\n", other_modules.join(", "))
    };
    let manifest = format!(
        "cabal-version: 2.4\nname: kio-runner\nversion: 0.0.0\nbuild-type: Simple\nexecutable kio-runner\n  main-is: Main.hs\n  hs-source-dirs: .\n{modules}  build-depends: base, text, {dependencies}\n  default-language: Haskell2010\n"
    );
    files.push((PathBuf::from("cabal.project"), project.into_bytes()));
    files.push((
        PathBuf::from("host/kio-runner.cabal"),
        manifest.into_bytes(),
    ));
}

/// Select the public dependency declared by the root Cabal manifest.
fn cabal_dependency(files: &[(PathBuf, Vec<u8>)]) -> Result<&str, String> {
    let mut manifests = files.iter().filter(|(path, _)| {
        path.components().count() == 1 && path.extension().is_some_and(|ext| ext == "cabal")
    });
    let (path, bytes) = manifests
        .next()
        .ok_or("emitted Haskell package has no root Cabal manifest")?;
    if manifests.next().is_some() {
        return Err("emitted Haskell package has more than one root Cabal manifest".to_owned());
    }
    let source = std::str::from_utf8(bytes)
        .map_err(|error| format!("reading Cabal manifest {}: {error}", path.display()))?;
    let name = source
        .lines()
        .find_map(|line| line.strip_prefix("name:"))
        .map(str::trim)
        .ok_or_else(|| format!("Cabal manifest {} does not declare a name", path.display()))?;
    if name.split('-').any(|word| {
        word.is_empty()
            || !word.chars().all(char::is_alphanumeric)
            || word.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return Err(format!("invalid Cabal package name in {}", path.display()));
    }
    Ok(name)
}

/// Collect emitted source and Cabal metadata as opaque compiler inputs.
fn collect_haskell_files(src: &Path, files: &mut Vec<(PathBuf, Vec<u8>)>) -> Result<(), String> {
    collect_haskell_files_under(src, src, files)?;
    if files.is_empty() {
        return Err(format!("no .hs files in {}", src.display()));
    }
    Ok(())
}

/// Collect source and manifest files relative to the emitted package root.
fn collect_haskell_files_under(
    root: &Path,
    dir: &Path,
    files: &mut Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            collect_haskell_files_under(root, &path, files)?;
        } else if path.extension().is_some_and(|x| x == "hs" || x == "cabal") {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_path_buf();
            let bytes = fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
            files.push((rel, bytes));
        }
    }
    Ok(())
}

/// Reconstruct the exact Haskell associated-family inventory from the
/// protocol's source identities. This mirrors the public Haskell name ABI;
/// it does not inspect emitted source.
fn contract_host_types(protocol: RunnerProtocol) -> Vec<ContractHostType> {
    protocol
        .contract()
        .host_types
        .iter()
        .map(contract_host_type)
        .collect()
}

fn contract_host_type(binding: &HostTypeBinding) -> ContractHostType {
    ContractHostType {
        assoc: AssocType {
            name: haskell_abi::public_type_name(binding.leaf),
            boundary_name: None,
            role: match binding.fixture {
                HostTypeFixture::Role(role) | HostTypeFixture::SelectedRole(role) => {
                    role.role().to_owned()
                }
                _ => String::new(),
            },
            type_params: (0..binding.type_arity)
                .map(|index| format!("t{index}"))
                .collect(),
        },
        module_path: binding.module.to_owned(),
        source_name: binding.leaf.to_owned(),
        param_kind_arities: vec![0; binding.type_arity as usize],
        fixture: binding.fixture,
    }
}

fn haskell_assoc_ref(
    owners: &PublicOwners<'_>,
    identity: HostTypeIdentity,
    type_args: &[&str],
) -> String {
    let module =
        haskell_abi::public_owner_module(owners.namespace, owners.package, identity.module);
    let suffix = module
        .strip_prefix(owners.namespace)
        .expect("namespace prefix");
    let name = haskell_abi::public_type_name(identity.leaf);
    let mut reference = format!("{}.Host.Types{suffix}.{name} h", owners.namespace);
    for argument in type_args {
        reference.push(' ');
        reference.push_str(argument);
    }
    reference
}

/// Independent host programs for two concurrently loaded generated packages.
struct CoexistDriverSources {
    main: String,
    host_a: String,
    host_b: String,
}

fn coexist_host_module_names(files: &[(PathBuf, Vec<u8>)]) -> (String, String) {
    let mut used: Vec<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
    let mut allocate = |stem: &str| {
        for suffix in 0usize.. {
            let name = if suffix == 0 {
                stem.to_owned()
            } else {
                format!("{stem}{suffix}")
            };
            let path = PathBuf::from(format!("{name}.hs"));
            if !used.contains(&path) {
                used.push(path);
                return name;
            }
        }
        unreachable!("an unbounded numeric suffix always yields a fresh Haskell module")
    };
    let host_a = allocate("KioRunnerHostA");
    let host_b = allocate("KioRunnerHostB");
    (host_a, host_b)
}

struct CoexistingPackage<'a> {
    namespace: &'a str,
    source_package: &'a str,
    dependency: &'a str,
    host_module: &'a str,
    host_types: &'a [ContractHostType],
}

// Corpus output is compared as UTF-8, including under the POSIX locale.
const DRIVER_MAIN: &str = "main :: IO ()
main = do
  hSetEncoding stdout utf8
  hSetEncoding stderr utf8";

fn coexist_driver_source(
    a: CoexistingPackage<'_>,
    b: CoexistingPackage<'_>,
) -> Result<CoexistDriverSources, String> {
    let CoexistingPackage {
        namespace: ns_a,
        source_package: package_a,
        dependency: ca,
        host_module: host_module_a,
        host_types: host_types_a,
    } = a;
    let CoexistingPackage {
        namespace: ns_b,
        source_package: package_b,
        dependency: cb,
        host_module: host_module_b,
        host_types: host_types_b,
    } = b;
    let api_a = haskell_abi::public_owner_module(ns_a, package_a, "greeter/main");
    let api_b = haskell_abi::public_owner_module(ns_b, package_b, "greeter/main");
    let main = format!(
        r#"{{-# LANGUAGE PackageImports #-}}
module Main (main) where
import "base" System.IO (hSetEncoding, stderr, stdout, utf8)
import qualified "text" Data.Text as T
import qualified {host_module_a} as HostA
import qualified {host_module_b} as HostB
import qualified "{ca}" {ns_a} as PkgA
import qualified "{cb}" {ns_b} as PkgB
import qualified "{ca}" {api_a} as ApiA
import qualified "{cb}" {api_b} as ApiB
{DRIVER_MAIN}
  let pa = PkgA.create (HostA.KioRunnerHostTypes "first")
      pb = PkgB.create (HostB.KioRunnerHostTypes "second")
  ApiA.main pa
  ApiB.main pb
  ApiA.main pa
  ApiA.pair pa >>= \(n, s) -> putStrLn ("first pair: " ++ show n ++ " " ++ T.unpack s)
  ApiB.pair pb >>= \(n, s) -> putStrLn ("second pair: " ++ show n ++ " " ++ T.unpack s)
  ApiA.pair pa >>= \(n, s) -> putStrLn ("first pair: " ++ show n ++ " " ++ T.unpack s)
"#
    );
    Ok(CoexistDriverSources {
        main,
        host_a: coexist_host_type_module(host_module_a, ns_a, package_a, ca, host_types_a)?,
        host_b: coexist_host_type_module(host_module_b, ns_b, package_b, cb, host_types_b)?,
    })
}

fn coexist_host_type_module(
    module: &str,
    namespace: &str,
    package: &str,
    cabal: &str,
    host_types: &[ContractHostType],
) -> Result<String, String> {
    let owner = haskell_abi::public_owner_module(namespace, package, "greeter");
    let suffix = owner.strip_prefix(namespace).expect("namespace prefix");
    let capability = format!("{namespace}.Host{suffix}");
    let mut out = format!(
        r#"{{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, PackageImports, TypeFamilies #-}}
module {module} (KioRunnerHostTypes(..)) where
import qualified "base" Data.Int
import qualified "text" Data.Text
import qualified "text" Data.Text as T
import qualified "text" Data.Text.IO as TIO
import qualified "base" Data.Word
import qualified "{cabal}" {capability} as H

data KioRunnerHostTypes = KioRunnerHostTypes String
instance H.Types KioRunnerHostTypes where
"#
    );
    for binding in host_types {
        let assoc = &binding.assoc;
        if assoc.role.is_empty() || !assoc.type_params.is_empty() {
            return Err(format!(
                "coexist host type `{}` must be a role-bearing scalar",
                assoc.name
            ));
        }
        let leaf = haskell_abi::public_type_name(&binding.source_name);
        out.push_str(&format!(
            "  type {leaf} KioRunnerHostTypes = {}\n",
            haskell_role_type(&assoc.role)
        ));
    }
    out.push_str("\ninstance H.Host KioRunnerHostTypes IO where\n  print (KioRunnerHostTypes prefix) s = TIO.putStr (T.pack (prefix ++ \": \") <> s)\n");
    Ok(out)
}

// =========================================================================
// Host API construction (Haskell-typed).
// =========================================================================

/// The protocol's exact [`HostApi`], independently rendered against the
/// public Haskell ABI.
fn haskell_host_api_for_protocol(protocol: RunnerProtocol, owners: &PublicOwners<'_>) -> HostApi {
    let contract = protocol.contract();
    host_api::project_host_api(
        contract,
        |binding| contract_host_type(binding).assoc,
        |binding| haskell_method(binding, contract.host_types, owners),
    )
}

fn haskell_method(
    binding: &HostFnBinding,
    host_types: &[HostTypeBinding],
    owners: &PublicOwners<'_>,
) -> TraitMethod {
    let member = haskell_abi::public_value_name(binding.leaf);
    let method = |args: Vec<String>, ret: String| TraitMethod {
        name: member.clone(),
        type_params: Vec::new(),
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let role = |role| haskell_role_ref_type(role, host_types, owners.namespace);
    match binding.body {
        HostFnBodyKind::DirectSumForallEcho { number } => {
            let sum = format!("Either (m ({})) (forall a. m (a -> m a))", role(number));
            method(vec![sum.clone()], sum)
        }
        HostFnBodyKind::CallStep { i32, string, bool_ } => method(
            vec![
                format!(
                    "(({}, ({}, {})) -> m {})",
                    role(i32),
                    role(string),
                    role(bool_),
                    role(i32),
                ),
                role(i32),
            ],
            role(i32),
        ),
        HostFnBodyKind::MakePairCallback { i32, string } => method(
            vec![
                format!("({0} -> m ({0}, {1}))", role(i32), role(string)),
                role(i32),
            ],
            role(i32),
        ),
        HostFnBodyKind::MakeStep { i32 } => {
            method(vec![role(i32)], format!("({0} -> m {0})", role(i32)))
        }
        HostFnBodyKind::BoxMake { box_type } => {
            let boxed = haskell_assoc_ref(owners, box_type, &["t"]);
            TraitMethod {
                name: member.clone(),
                type_params: vec!["t".to_owned()],
                arg_types: vec!["t".to_owned()],
                ret_type: boxed,
                where_clause: String::new(),
            }
        }
        HostFnBodyKind::ChooseRight { i32 } => {
            let value = format!("f ({0}, {0})", role(i32));
            TraitMethod {
                type_params: vec!["f".to_owned()],
                ..method(vec![value.clone(); 2], value)
            }
        }
        HostFnBodyKind::BoxGet { box_type } => {
            let boxed = haskell_assoc_ref(owners, box_type, &["t"]);
            TraitMethod {
                name: member.clone(),
                type_params: vec!["t".to_owned()],
                arg_types: vec![boxed],
                ret_type: "t".to_owned(),
                where_clause: String::new(),
            }
        }
        HostFnBodyKind::ApplyPoly { string } => method(
            vec!["(forall (t :: Data.Kind.Type). m (t -> m t))".to_owned()],
            role(string),
        ),
        HostFnBodyKind::MakeToken { value_i32, token } => {
            method(vec![role(value_i32)], haskell_assoc_ref(owners, token, &[]))
        }
        HostFnBodyKind::TokenValue { token, value_i32 } => {
            method(vec![haskell_assoc_ref(owners, token, &[])], role(value_i32))
        }
        HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot => {
            let module =
                haskell_abi::public_owner_module(owners.namespace, owners.package, "testapi/types");
            let ty = match binding.body {
                HostFnBodyKind::RoundFunctor => format!("{module}.Functor h m ({module}.Box h m)"),
                HostFnBodyKind::RoundMonad => format!("{module}.Monad h m ({module}.Box h m)"),
                HostFnBodyKind::RoundPicker => "(forall a. m ((a, a) -> m a))".to_owned(),
                HostFnBodyKind::RoundPolyThunk => "(forall a. m (m ()))".to_owned(),
                HostFnBodyKind::RoundPolyUnitSlot => format!("{module}.UnitSlot h m ()"),
                _ => unreachable!(),
            };
            method(vec![ty.clone()], ty)
        }
        HostFnBodyKind::StagedSecond { string } => {
            method(vec![role(string), role(string)], role(string))
        }
        HostFnBodyKind::MakePairStructural { i32, string } => method(
            vec![role(i32), role(string)],
            format!("({}, {})", role(i32), role(string)),
        ),
        HostFnBodyKind::ProducePair { i32, string } => {
            method(Vec::new(), format!("({}, {})", role(i32), role(string)))
        }
        HostFnBodyKind::NestedCurriedRoundtrip { string } => {
            let string = role(string);
            let callback = format!("({string} -> m ({string} -> m {string}))");
            method(vec![callback.clone()], callback)
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { text } => {
            method(vec![format!("(() -> m {})", role(text))], role(text))
        }
        HostFnBodyKind::ReturnedForallUnit | HostFnBodyKind::ForallStageEffects => method(
            Vec::new(),
            "(forall (t :: Data.Kind.Type). m ())".to_owned(),
        ),
        HostFnBodyKind::SupplyPacked => {
            let module =
                haskell_abi::public_owner_module(owners.namespace, owners.package, "testapi/types");
            method(Vec::new(), format!("{module}.Packed h m"))
        }
        HostFnBodyKind::ObservePacked { i32 } => {
            let module =
                haskell_abi::public_owner_module(owners.namespace, owners.package, "testapi/types");
            method(vec![format!("{module}.Packed h m")], role(i32))
        }
        HostFnBodyKind::TraceUnit { .. } => method(Vec::new(), "()".to_owned()),
        HostFnBodyKind::StagedUnitCall => TraitMethod {
            name: member.clone(),
            type_params: vec!["t0".to_owned(), "t1".to_owned()],
            arg_types: vec!["t0".to_owned()],
            ret_type: "()".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::SumToString { i32, string } => method(
            vec![format!("Either {} {}", role(i32), role(string))],
            role(string),
        ),
        HostFnBodyKind::UnreachableI32Print { i32 } => method(vec![role(i32)], "()".to_owned()),
        _ => haskell_canonical_method(binding, host_types, owners),
    }
}

fn haskell_canonical_method(
    binding: &HostFnBinding,
    host_types: &[HostTypeBinding],
    owners: &PublicOwners<'_>,
) -> TraitMethod {
    let member = haskell_abi::public_value_name(binding.leaf);
    let m = |args: Vec<String>, ret: String| TraitMethod {
        name: member.clone(),
        type_params: Vec::new(),
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let role = |role| haskell_role_ref_type(role, host_types, owners.namespace);
    match binding.body {
        HostFnBodyKind::Print { string } | HostFnBodyKind::Eprint { string } => {
            m(vec![role(string)], "()".to_owned())
        }
        HostFnBodyKind::PrintI32 { value } | HostFnBodyKind::InstanceMark { value } => {
            m(vec![role(value)], "()".to_owned())
        }
        HostFnBodyKind::Exit { status_i32 } => {
            m(vec![role(status_i32)], "Data.Void.Void".to_owned())
        }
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
            format!("Either {} ()", role(index)),
        ),
        HostFnBodyKind::StringToInt { string, int } => {
            m(vec![role(string)], format!("Either {} ()", role(int)))
        }
        HostFnBodyKind::ReadAsciiLine { string } => {
            m(Vec::new(), format!("Either {} ()", role(string)))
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
        HostFnBodyKind::Loop | HostFnBodyKind::LoopReentry => TraitMethod {
            name: member.clone(),
            type_params: vec!["s".to_owned(), "r".to_owned()],
            arg_types: vec![
                if matches!(binding.body, HostFnBodyKind::LoopReentry) {
                    "((s -> m r, s) -> m (Either s r))".to_owned()
                } else {
                    "(s -> m (Either s r))".to_owned()
                },
                "s".to_owned(),
            ],
            ret_type: "r".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::Array {
            operation,
            array,
            index,
        } => haskell_array_method(operation, array, index, host_types, owners, &member),
        HostFnBodyKind::MakeScalar { string, scalar } => m(
            vec![role(string), role(string)],
            haskell_assoc_ref(owners, scalar, &[]),
        ),
        HostFnBodyKind::ScalarOf { value, scalar } => {
            m(vec![role(value)], haskell_assoc_ref(owners, scalar, &[]))
        }
        HostFnBodyKind::ScalarAs { scalar, value } => {
            let scalar = haskell_assoc_ref(owners, scalar, &[]);
            m(vec![scalar], format!("Either () {}", role(value)))
        }
        HostFnBodyKind::ScalarIsTrue { scalar, bool_ } => {
            let scalar = haskell_assoc_ref(owners, scalar, &[]);
            m(vec![scalar], role(bool_))
        }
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
        | HostFnBodyKind::SupplyPacked
        | HostFnBodyKind::ObservePacked { .. }
        | HostFnBodyKind::TraceUnit { .. }
        | HostFnBodyKind::StagedUnitCall
        | HostFnBodyKind::UnreachableI32Print { .. } => {
            unreachable!(
                "bespoke Haskell host body `{}` reached canonical signature rendering",
                binding.leaf
            )
        }
    }
}

/// Public native signature of an operation on a host-selected array type.
fn haskell_array_method(
    operation: &str,
    array: HostTypeIdentity,
    index: Option<HostRoleRef>,
    host_types: &[HostTypeBinding],
    owners: &PublicOwners<'_>,
    member: &str,
) -> TraitMethod {
    let m = |args: Vec<String>, ret: String| TraitMethod {
        name: member.to_owned(),
        type_params: vec!["t".to_owned()],
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let arr = haskell_assoc_ref(owners, array, &["t"]);
    let index = index.map(|index| haskell_role_ref_type(index, host_types, owners.namespace));
    match operation {
        "make-empty" => m(Vec::new(), arr.clone()),
        "make-filled" => m(
            vec![index.expect("make-filled index role"), "t".to_owned()],
            arr.clone(),
        ),
        "len" => m(vec![arr.clone()], index.expect("len index role")),
        "get" => m(
            vec![arr.clone(), index.expect("get index role")],
            "t".to_owned(),
        ),
        "set" => m(
            vec![arr.clone(), index.expect("set index role"), "t".to_owned()],
            "()".to_owned(),
        ),
        "push" => m(vec![arr.clone(), "t".to_owned()], "()".to_owned()),
        "pop-back" => m(vec![arr.clone()], "Either t ()".to_owned()),
        "swap" => {
            let index = index.expect("swap index role");
            m(vec![arr.clone(), index.clone(), index], "()".to_owned())
        }
        "clear" => m(vec![arr.clone()], "()".to_owned()),
        "clone" => m(vec![arr.clone()], arr),
        other => unreachable!("unknown protocol array operation `{other}`"),
    }
}

/// The canonical fixture type this test runner chooses for a role-bearing
/// associated type. Production hosts choose their own exact type.
fn haskell_role_type(token: &str) -> &'static str {
    match token {
        "i8" => "Data.Int.Int8",
        "i16" => "Data.Int.Int16",
        "i32" => "Data.Int.Int32",
        "i64" => "Data.Int.Int64",
        "i128" | "u128" => "Integer",
        "u8" => "Data.Word.Word8",
        "u16" => "Data.Word.Word16",
        "u32" => "Data.Word.Word32",
        "u64" => "Data.Word.Word64",
        "f32" => "Float",
        "f64" => "Double",
        "bool" => "Bool",
        "str" => "Data.Text.Text",
        other => unreachable!("unknown Haskell runner role fixture `{other}`"),
    }
}

fn haskell_role_ref_type(
    role: HostRoleRef,
    host_types: &[HostTypeBinding],
    target_namespace: &str,
) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::Role(role) => haskell_role_type(role.role()).to_owned(),
        HostTypeFixture::SelectedRole(_) => {
            haskell_selected_role_type(target_namespace, binding.module, binding.leaf)
        }
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

fn haskell_selected_role_type(target_namespace: &str, module: &str, leaf: &str) -> String {
    let mut name = String::from("KioRunnerSelected");
    for segment in target_namespace
        .split('.')
        .chain(module.split('/'))
        .chain(std::iter::once(leaf))
    {
        name.push_str(&format!("_{}_{segment}", segment.len()));
    }
    name
}

fn haskell_role_into_native(
    role: HostRoleRef,
    host_types: &[HostTypeBinding],
    target_namespace: &str,
    expression: &str,
) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::Role(_) => expression.to_owned(),
        HostTypeFixture::SelectedRole(_) => {
            let selected =
                haskell_selected_role_type(target_namespace, binding.module, binding.leaf);
            format!("(case ({expression}) of {{ {selected} __selected -> __selected }})")
        }
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

fn haskell_role_from_native(
    role: HostRoleRef,
    host_types: &[HostTypeBinding],
    target_namespace: &str,
    expression: &str,
) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::Role(_) => expression.to_owned(),
        HostTypeFixture::SelectedRole(_) => format!(
            "({} ({expression}))",
            haskell_selected_role_type(target_namespace, binding.module, binding.leaf)
        ),
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

// =========================================================================
// Driver synthesis.
// =========================================================================

fn render_runner_host_types(
    host_types: &[ContractHostType],
    target_namespace: &str,
) -> Result<(String, String), String> {
    let mut decls = String::new();
    let mut equations = String::new();
    let mut emitted_support = std::collections::BTreeSet::new();
    for host_type in host_types {
        let assoc = &host_type.assoc;
        let rhs = match host_type.fixture {
            HostTypeFixture::Role(role) => haskell_role_type(role.role()).to_owned(),
            HostTypeFixture::SelectedRole(role) => {
                let selected = haskell_selected_role_type(
                    target_namespace,
                    &host_type.module_path,
                    &host_type.source_name,
                );
                if emitted_support.insert(selected.clone()) {
                    decls.push_str(&format!(
                        "newtype {selected} = {selected} {}\n",
                        haskell_role_type(role.role())
                    ));
                    match role {
                        RoleFixture::I8
                        | RoleFixture::I16
                        | RoleFixture::I32
                        | RoleFixture::I64
                        | RoleFixture::I128
                        | RoleFixture::U8
                        | RoleFixture::U16
                        | RoleFixture::U32
                        | RoleFixture::U64
                        | RoleFixture::U128 => {
                            decls.push_str("  deriving (Num)\n\n");
                        }
                        RoleFixture::F32 | RoleFixture::F64 => {
                            decls.push_str("  deriving (Num, Fractional)\n\n");
                        }
                        RoleFixture::String => {
                            decls.push_str(&format!(
                                "\ninstance Data.String.IsString {selected} where\n  fromString = {selected} . Data.String.fromString\n\n"
                            ));
                        }
                        RoleFixture::Bool => {
                            unreachable!(
                                "Haskell exact boolean syntax requires the selected host type to equal Bool"
                            )
                        }
                    }
                }
                selected
            }
            HostTypeFixture::Token => {
                if emitted_support.insert("token".to_owned()) {
                    decls.push_str("newtype KioRunnerToken = KioRunnerToken Data.Int.Int32\n\n");
                }
                "KioRunnerToken".to_owned()
            }
            HostTypeFixture::Box => {
                if emitted_support.insert("box".to_owned()) {
                    decls.push_str("newtype KioRunnerBox a = KioRunnerBox a\n\n");
                }
                "KioRunnerBox".to_owned()
            }
            HostTypeFixture::Array => {
                if emitted_support.insert("array".to_owned()) {
                    decls.push_str(
                        "newtype KioRunnerArray a = KioRunnerArray (Data.IORef.IORef [a])\n\n",
                    );
                }
                "KioRunnerArray".to_owned()
            }
            HostTypeFixture::Scalar => {
                if emitted_support.insert("scalar".to_owned()) {
                    decls.push_str(
                        "data KioRunnerScalar\n  = KioRunnerScalarI32 Data.Int.Int32\n  | KioRunnerScalarF64 Double\n  | KioRunnerScalarString T.Text\n  | KioRunnerScalarBool Bool\n\n",
                    );
                }
                "KioRunnerScalar".to_owned()
            }
        };
        equations.push_str(&format!(
            "  type {} KioRunnerHostTypes = {rhs}\n",
            assoc.name
        ));
    }
    Ok((decls, equations))
}

/// Render the host instances and the protocol's executable against the
/// library's source-owner, nominal-member and declaration-local view modules.
fn build_driver(
    host: &HostApi,
    protocol: RunnerProtocol,
    ns: &str,
    package: &str,
    cabal_name: &str,
    host_types: &[ContractHostType],
) -> Result<String, String> {
    let contract = protocol.contract();
    let mut owners = PublicOwners::new(ns, package);
    let needs_polymorphic_unit = contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit));
    let needs_impredicative_identity = protocol == RunnerProtocol::HostPolyUnitPayloadRoundtrip;
    if contract.execution == ProtocolExecution::CompileOnly {
        return Ok(format!(
            "{{-# LANGUAGE PackageImports #-}}\nmodule Main (main) where\n\nimport qualified \"{cabal_name}\" {ns} as Pkg\n\nmain :: IO ()\nmain = pure ()\n"
        ));
    }
    let classified: Vec<_> = host
        .methods()
        .zip(contract.host_fns)
        .map(|(method, binding)| (method.clone(), *binding, canonical_kind(binding.body)))
        .collect();

    let reads_ascii = classified
        .iter()
        .any(|(_, _, kind)| matches!(kind, CanonicalKind::ReadAsciiLine));
    let mut out = String::new();
    out.push_str("-- Generated by kio-test-runner-haskell — do not edit by hand.\n");
    out.push_str("{-# LANGUAGE GeneralizedNewtypeDeriving #-}\n");
    out.push_str("{-# LANGUAGE ImpredicativeTypes #-}\n");
    out.push_str("{-# LANGUAGE PackageImports #-}\n");
    out.push_str("{-# LANGUAGE RankNTypes #-}\n");
    out.push_str("{-# LANGUAGE ScopedTypeVariables #-}\n");
    out.push_str("{-# LANGUAGE TypeApplications #-}\n");
    out.push_str("{-# LANGUAGE TypeFamilies #-}\n");
    out.push_str("{-# LANGUAGE FlexibleInstances #-}\n");
    out.push_str("{-# LANGUAGE MultiParamTypeClasses #-}\n");
    out.push_str("module Main (main) where\n\n");
    out.push_str(&format!("import qualified \"{cabal_name}\" {ns} as Pkg\n"));
    let owner_names: std::collections::BTreeSet<&str> = contract
        .host_types
        .iter()
        .map(|b| b.module)
        .chain(contract.host_fns.iter().map(|b| b.module))
        .collect();
    let mut host_modules = std::collections::BTreeMap::new();
    for owner in owner_names {
        let public = haskell_abi::public_owner_module(ns, package, owner);
        let suffix = public.strip_prefix(ns).expect("namespace prefix");
        let module = format!("{ns}.Host{suffix}");
        out.push_str(&format!("import qualified \"{cabal_name}\" {module}\n"));
        host_modules.insert(owner, module);
    }
    out.push_str("import qualified \"text\" Data.Text\n");
    out.push_str("import qualified \"text\" Data.Text as T\n");
    out.push_str("import qualified \"text\" Data.Text.IO as TIO\n");
    out.push_str("import qualified \"base\" Data.String\n");
    if needs_impredicative_identity
        || needs_polymorphic_unit
        || protocol == RunnerProtocol::HostForallStageEffects
    {
        out.push_str("import qualified \"base\" Data.Kind\n");
    }
    out.push_str("import qualified \"base\" Data.Int\n");
    if protocol == RunnerProtocol::NumericLiteralValues {
        out.push_str("import qualified \"base\" GHC.Float\n");
    }
    out.push_str("import qualified \"base\" Data.Word\n");
    out.push_str("import qualified \"base\" Data.Char\n");
    out.push_str("import qualified \"base\" Data.IORef\n");
    out.push_str("import qualified \"base\" Data.List\n");
    out.push_str("import qualified \"base\" Text.Read\n");
    if needs_polymorphic_unit {
        out.push_str("import qualified \"base\" Control.Exception\n");
        out.push_str("import qualified \"base\" System.IO.Error\n");
    }
    out.push_str("import \"base\" System.Exit (exitWith, ExitCode(..))\n");
    if reads_ascii {
        out.push_str(
            "import \"base\" System.IO (stdin, latin1, hSetNewlineMode, universalNewlineMode)\n",
        );
    }
    out.push_str(
        "import \"base\" System.IO (hPutStr, stderr, hSetBuffering, stdout, BufferMode(..), isEOF, hSetEncoding, utf8)\n\n",
    );

    let (host_type_decls, host_type_equations) = render_runner_host_types(host_types, ns)?;
    out.push_str(&host_type_decls);
    let context_shape = if protocol == RunnerProtocol::SameArtifactExchange {
        "String"
    } else if protocol == RunnerProtocol::HostExistentialRoundtrip {
        "(Pkg.Package KioRunnerHostTypes IO) (Data.IORef.IORef (Int, Int)) (Data.IORef.IORef (Int, Int))"
    } else if needs_polymorphic_unit {
        "(Data.IORef.IORef Bool)"
    } else {
        ""
    };
    out.push_str(&format!(
        "data KioRunnerHostTypes = KioRunnerHostTypes {context_shape}\n\n"
    ));
    let equations: Vec<_> = host_type_equations.lines().collect();
    assert_eq!(equations.len(), host_types.len());
    for (owner, module) in &host_modules {
        out.push_str(&format!("instance {module}.Types KioRunnerHostTypes"));
        let matching: Vec<_> = host_types
            .iter()
            .zip(&equations)
            .filter(|(binding, _)| binding.module_path == *owner)
            .collect();
        if matching.is_empty() {
            out.push_str("\n\n");
        } else {
            out.push_str(" where\n");
            for (_, equation) in matching {
                out.push_str(equation);
                out.push('\n');
            }
            out.push('\n');
        }
    }

    if needs_impredicative_identity {
        out.push_str("kioPure :: forall a. a -> IO a\nkioPure = pure\n\n");
    }

    if needs_polymorphic_unit {
        out.push_str(
            "kioRunnerPolymorphicUnit :: forall (a :: Data.Kind.Type). IO ()\n\
             kioRunnerPolymorphicUnit = pure ()\n\n",
        );
    }

    for (owner, module) in &host_modules {
        let methods: Vec<_> = classified
            .iter()
            .filter(|(_, binding, _)| binding.module == *owner)
            .collect();
        if methods.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "instance {module}.Host KioRunnerHostTypes IO where\n"
        ));
        for (method, binding, kind) in methods {
            let pattern = if protocol == RunnerProtocol::SameArtifactExchange {
                "(KioRunnerHostTypes exchangeLabel)"
            } else if protocol == RunnerProtocol::HostExistentialRoundtrip {
                "(KioRunnerHostTypes pkg existentialCounts suppliedCounts)"
            } else if needs_polymorphic_unit {
                "(KioRunnerHostTypes returnedForallProduced)"
            } else {
                "KioRunnerHostTypes"
            };
            let method = &method.name;
            let body = render_haskell_body_for_binding(
                &mut owners,
                binding,
                kind,
                ns,
                contract.host_types,
            );
            out.push_str(&format!("  {method} {pattern} = {body}\n"));
        }
        out.push('\n');
    }

    out.push_str(DRIVER_MAIN);
    out.push('\n');
    if reads_ascii {
        // Map each byte to one character so the ASCII check sees invalid input
        // even when the process locale would reject it during decoding.
        out.push_str("  hSetEncoding stdin latin1\n");
        out.push_str("  hSetNewlineMode stdin universalNewlineMode\n");
    }
    out.push_str("  hSetBuffering stdout NoBuffering\n");
    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str("  let pkg = Pkg.create (KioRunnerHostTypes \"first\")\n  let pkgSecond = Pkg.create (KioRunnerHostTypes \"second\")\n");
    } else if protocol == RunnerProtocol::HostExistentialRoundtrip {
        out.push_str("  existentialCounts <- Data.IORef.newIORef (0, 0)\n");
        out.push_str("  suppliedCounts <- Data.IORef.newIORef (0, 0)\n");
        out.push_str(
            "  let pkg = Pkg.create (KioRunnerHostTypes pkg existentialCounts suppliedCounts)\n",
        );
    } else if needs_polymorphic_unit {
        out.push_str("  returnedForallProduced <- Data.IORef.newIORef False\n");
        out.push_str("  let pkg = Pkg.create (KioRunnerHostTypes returnedForallProduced)\n");
    } else {
        out.push_str("  let pkg = Pkg.create KioRunnerHostTypes\n");
    }
    let call = render_main_call(&mut owners, contract, ns);
    let imports = owners
        .imports
        .iter()
        .map(|module| format!("import qualified \"{cabal_name}\" {module}\n"))
        .collect::<String>();
    out = out.replacen(
        &format!("import qualified \"{cabal_name}\" {ns} as Pkg\n"),
        &format!("import qualified \"{cabal_name}\" {ns} as Pkg\n{imports}"),
        1,
    );
    out.push_str(&call);
    Ok(out)
}

/// Render the `main` body line that invokes the package for `protocol`.
fn render_main_call(
    owners: &mut PublicOwners<'_>,
    contract: protocol::ProtocolContract,
    target_namespace: &str,
) -> String {
    match contract.execution {
        ProtocolExecution::CompileOnly => {
            unreachable!("compile-only returns before host synthesis")
        }
        ProtocolExecution::ConstructOnly => {
            "  (pkg :: Pkg.Package KioRunnerHostTypes IO) `seq` pure ()\n".to_owned()
        }
        ProtocolExecution::Invoke(ExportDriver::Main { module }) => {
            format!("  {} pkg\n", main_wrapper_name(owners, module))
        }
        ProtocolExecution::Invoke(ExportDriver::Coexist) => {
            unreachable!("--protocol coexist dispatches through run_coexist")
        }
        ProtocolExecution::Invoke(driver) => {
            render_export_driver(owners, driver, target_namespace, contract.host_types)
                .unwrap_or_else(|| unreachable!("non-main Haskell export driver has no renderer"))
        }
    }
}

/// Qualified public modules imported by a host program.
struct PublicOwners<'a> {
    namespace: &'a str,
    package: &'a str,
    imports: std::collections::BTreeSet<String>,
}

impl<'a> PublicOwners<'a> {
    fn new(namespace: &'a str, package: &'a str) -> Self {
        Self {
            namespace,
            package,
            imports: std::collections::BTreeSet::new(),
        }
    }

    fn owner(&mut self, source: &str) -> String {
        let module = haskell_abi::public_owner_module(self.namespace, self.package, source);
        self.imports.insert(module.clone());
        module
    }

    fn member_owner(&mut self, source: &str, ty: &str) -> String {
        let leaf = haskell_abi::public_type_module_segment(ty);
        self.scoped_module("Types", source, &leaf)
    }

    fn host_view(&mut self, owner: &str, function: &str) -> String {
        self.scoped_module(
            "Interface.Views.Host",
            owner,
            &haskell_abi::public_module_segment(function),
        )
    }

    fn export_view(&mut self, owner: &str, function: &str) -> String {
        self.scoped_module(
            "Interface.Views.Exports",
            owner,
            &haskell_abi::public_module_segment(function),
        )
    }

    fn member_view(&mut self, owner: &str, ty: &str, member: &str) -> String {
        let ty = haskell_abi::public_type_module_segment(ty);
        let member = haskell_abi::public_module_segment(member);
        self.scoped_module("Interface.Views.Members", owner, &format!("{ty}.{member}"))
    }

    fn scoped_module(&mut self, role: &str, source: &str, leaf: &str) -> String {
        let owner = haskell_abi::public_owner_module(self.namespace, self.package, source);
        let suffix = owner
            .strip_prefix(self.namespace)
            .expect("namespace prefix");
        let module = format!("{}.{role}{suffix}.{leaf}", self.namespace);
        self.imports.insert(module.clone());
        module
    }
}

fn pkg_export(owners: &mut PublicOwners<'_>, module: &str, item: &str) -> String {
    format!(
        "{}.{}",
        owners.owner(module),
        haskell_abi::public_value_name(item)
    )
}

fn pkg_newtype_export(
    owners: &mut PublicOwners<'_>,
    module: &str,
    newtype: &str,
    member: &str,
) -> String {
    format!(
        "{}.{}",
        owners.member_owner(module, newtype),
        haskell_abi::public_value_name(member)
    )
}

fn render_export_driver(
    owners: &mut PublicOwners<'_>,
    driver: ExportDriver,
    target_namespace: &str,
    host_types: &[HostTypeBinding],
) -> Option<String> {
    // A `Data.Text` show that drops the surrounding quotes a derived `Show`
    // would add — the runner prints raw payloads.
    let body = match driver {
        ExportDriver::IncomingCallableViews => {
            "  fail \"this runner has no incoming-callable-views driver\"\n".to_owned()
        }
        ExportDriver::IncomingCallableStages => {
            "  fail \"this runner has no incoming-callable-stages driver\"\n".to_owned()
        }
        ExportDriver::RustCallbackAliases => {
            "  fail \"rust-callback-aliases tests the Rust public naming contract only\"\n"
                .to_owned()
        }
        // `tag()` / `value()` / `echo` exported in `testapi/api`.
        ExportDriver::ModuleRoundtrip => format!(
            "  {} pkg >>= TIO.putStrLn\n  {} pkg >>= (putStrLn . show)\n  {} pkg (T.pack \"module-echo\") >>= TIO.putStrLn\n",
            pkg_export(owners, "testapi/api", "tag"),
            pkg_export(owners, "testapi/api", "value"),
            pkg_export(owners, "testapi/api", "echo"),
        ),
        // `answer()` in `testapi/main`, `echo` in `testapi/utils`.
        ExportDriver::NamespaceRoundtrip => format!(
            "  {} pkg >>= (putStrLn . show)\n  {} pkg (T.pack \"namespace-utils\") >>= TIO.putStrLn\n",
            pkg_export(owners, "testapi/main", "answer"),
            pkg_export(owners, "testapi/utils", "echo"),
        ),
        // Polymorphic fns exported at the testapi root. Instantiate their
        // native `forall` binders at ordinary Haskell types.
        ExportDriver::PolyRoundtrip => format!(
            "  {echo} pkg (T.pack \"poly-string\") >>= TIO.putStrLn\n  {echo} pkg (42 :: Integer) >>= (putStrLn . show)\n  {keep_left} pkg (T.pack \"left\") (99 :: Integer) >>= TIO.putStrLn\n",
            echo = pkg_export(owners, "testapi", "poly_echo"),
            keep_left = pkg_export(owners, "testapi", "keep_left"),
        ),
        // `apply_twice(step, seed)` and `make_step(delta)` in `testapi/main`;
        // the callback / returned closure are native `Int32 -> m Int32`.
        ExportDriver::CallbackRoundtrip => format!(
            "  {} pkg (\\n -> pure (n + 3)) 10 >>= (putStrLn . show)\n  step <- {} pkg 4\n  step 5 >>= (putStrLn . show)\n",
            pkg_export(owners, "testapi/main", "apply_twice"),
            pkg_export(owners, "testapi/main", "make_step"),
        ),
        // The declaration-local Result pattern exposes the two positional slots.
        ExportDriver::PositionalProductRoundtrip => format!(
            "  {} pkg 7 (T.pack \"hello\") >>= \\({}.Result a b) -> putStrLn (show a ++ \" \" ++ T.unpack b)\n",
            pkg_export(owners, "main", "make_pair"),
            owners.export_view("main", "make_pair"),
        ),
        // A written product parameter crosses as one Haskell pair.
        ExportDriver::MultilabelRoundtrip => {
            let echo_pair_ret =
                format!("{}.Result", owners.export_view("testapi/main", "echo_pair"));
            format!(
                "  {say} pkg (42, T.pack \"shown\\n\")\n\
                 \x20 {echo_pair} pkg (88, T.pack \"99\") >>= \\({echo_pair_ret} outA outB) -> do\n\
                 \x20   print outA\n\
                 \x20   TIO.putStrLn outB\n\
                 \x20 a <- {make_a} pkg 111\n\
                 \x20 a <- {echo_a} pkg a\n\
                 \x20 {read_a} pkg a >>= (putStrLn . show)\n",
                say = pkg_export(owners, "testapi/main", "say"),
                echo_pair = pkg_export(owners, "testapi/main", "echo_pair"),
                make_a = pkg_newtype_export(owners, "testapi/main", "A", "mk"),
                echo_a = pkg_export(owners, "testapi/main", "echo_a"),
                read_a = pkg_newtype_export(owners, "testapi/main", "A", "get"),
            )
        }
        ExportDriver::HostExistentialRoundtrip => {
            let exercise = pkg_export(owners, "testapi/main", "exercise");
            let read_supplied = pkg_export(owners, "testapi/main", "read_supplied");
            format!(
                r#"  (first, second) <- {exercise} pkg
  counts <- Data.IORef.readIORef existentialCounts
  if first == 37 && second == 83 && counts == (2, 2) then putStrLn "existential host opening ok" else fail "existential host observations changed"
  beforeSupply <- Data.IORef.readIORef suppliedCounts
  result <- {read_supplied} pkg
  afterSupply <- Data.IORef.readIORef suppliedCounts
  if beforeSupply == (0, 0) && result == 97 && afterSupply == (1, 1) then putStrLn "existential package opening ok" else fail "supplied existential observations changed"
"#
            )
        }
        ExportDriver::FunctorDictRoundtrip => {
            let unbox_pattern = format!(
                "{}.Result",
                owners.member_view("testapi/types", "Box", "get")
            );
            format!(
                r#"  integers <- Data.IORef.newIORef ([] :: [Data.Int.Int32])
  texts <- Data.IORef.newIORef ([] :: [T.Text])
  let toText value = Data.IORef.modifyIORef' integers (++ [value]) >> pure (T.pack ("v:" ++ show value))
      toInteger value = Data.IORef.modifyIORef' texts (++ [value]) >> pure (fromIntegral (T.length value) :: Data.Int.Int32)
      check actual expected = if actual == expected then pure () else fail "functor payload changed"
  dict <- {make} pkg >>= {echo} pkg
  input1 <- {mk_box} pkg (42 :: Data.Int.Int32, ())
  first <- {apply} pkg dict toText input1
  {unbox_pattern} firstValue () <- {un_box} pkg first
  check firstValue (T.pack "v:42")
  input2 <- {mk_box} pkg (T.pack "apple", ())
  second <- {apply} pkg dict toInteger input2
  {unbox_pattern} secondValue () <- {un_box} pkg second
  check secondValue 5
  mapping <- {fmap} pkg dict
  firstType <- mapping @Data.Int.Int32
  mapInteger <- firstType @T.Text
  input3 <- {mk_box} pkg (7 :: Data.Int.Int32, ())
  third <- mapInteger (toText, input3)
  {unbox_pattern} thirdValue () <- {un_box} pkg third
  check thirdValue (T.pack "v:7")
  secondType <- mapping @T.Text
  mapText <- secondType @Data.Int.Int32
  input4 <- {mk_box} pkg (T.pack "pear", ())
  fourth <- mapText (toInteger, input4)
  {unbox_pattern} fourthValue () <- {un_box} pkg fourth
  check fourthValue 4
  starts <- Data.IORef.newIORef (0 :: Int)
  rebuilt <- {mk_functor} pkg (Data.IORef.modifyIORef' starts (+ 1) >> mapping)
  Data.IORef.readIORef starts >>= flip check 0
  input5 <- {mk_box} pkg (19 :: Data.Int.Int32, ())
  fifth <- {apply} pkg rebuilt toText input5
  {unbox_pattern} fifthValue () <- {un_box} pkg fifth
  check fifthValue (T.pack "v:19")
  Data.IORef.readIORef starts >>= flip check 1
  Data.IORef.readIORef integers >>= flip check [42, 7, 19]
  Data.IORef.readIORef texts >>= flip check [T.pack "apple", T.pack "pear"]
  bound <- Data.IORef.newIORef ([] :: [Data.Int.Int32])
  nativeBinds <- Data.IORef.newIORef (0 :: Int)
  kioMonad <- {make_monad} pkg
  hostMonad <- {mk_monad} pkg (pure (pure (\(boxed, next) -> do
    Data.IORef.modifyIORef' nativeBinds (+ 1)
    {unbox_pattern} value () <- {un_box} pkg boxed
    next value)))
  let checkBind dict nativeCalls = do
        input <- {mk_box} pkg (23 :: Data.Int.Int32, ())
        result <- {apply_monad} pkg dict input (\value -> do
          Data.IORef.modifyIORef' bound (++ [value])
          {mk_box} pkg (T.pack ("m:" ++ show value), ()))
        {unbox_pattern} resultValue () <- {un_box} pkg result
        check resultValue (T.pack "m:23")
        Data.IORef.readIORef nativeBinds >>= flip check nativeCalls
  checkBind kioMonad 0
  checkBind hostMonad 1
  Data.IORef.readIORef bound >>= flip check [23, 23]
  putStrLn "functor dictionary ok"
"#,
                make = pkg_export(owners, "testapi/main", "box_functor"),
                make_monad = pkg_export(owners, "testapi/main", "box_monad"),
                mk_monad = pkg_newtype_export(owners, "testapi/types", "Monad", "mk"),
                echo = pkg_export(owners, "testapi/main", "echo_functor"),
                apply = pkg_export(owners, "testapi/main", "apply_functor"),
                apply_monad = pkg_export(owners, "testapi/main", "apply_monad"),
                mk_box = pkg_newtype_export(owners, "testapi/types", "Box", "mk"),
                un_box = pkg_newtype_export(owners, "testapi/types", "Box", "get"),
                mk_functor = pkg_newtype_export(owners, "testapi/types", "Functor", "mk"),
                fmap = pkg_newtype_export(owners, "testapi/types", "Functor", "get"),
            )
        }
        ExportDriver::DirectSumForallBoundary => {
            let relay_view = owners.export_view("testapi/api", "relay");
            let callback_view = owners.export_view("testapi/api", "through_callback");
            format!(
                r#"
  let identity :: forall a. IO (a -> IO a)
      identity = pure (\value -> putStrLn "poly call" >> pure value)
      unit :: {relay_view}.Input KioRunnerHostTypes IO
      unit = {relay_view}.Input'First (putStrLn "unit call" >> pure 17)
      poly :: {relay_view}.Input KioRunnerHostTypes IO
      poly = {relay_view}.Input'Second identity
      callback :: {callback_view}.CallbackInput KioRunnerHostTypes IO -> IO ({callback_view}.Arg2'CallbackResult KioRunnerHostTypes IO)
      callback value = putStrLn "callback" >> pure value
      exercise :: ({relay_view}.Input KioRunnerHostTypes IO -> IO ({relay_view}.Result KioRunnerHostTypes IO)) -> IO ()
      exercise transport = do
        left <- transport unit
        putStrLn "unit ready"
        case left of
          {relay_view}.First step -> do
            number <- step
            if number /= 17 then error "Unit callback result changed" else print number
          _ -> error "Unit arm changed"
        right <- transport poly
        putStrLn "poly ready"
        case right of
          {relay_view}.Second step -> do
            integerIdentity <- step @Data.Int.Int32
            integer <- integerIdentity 23
            if integer /= 23 then error "polymorphic Number result changed" else print integer
            textIdentity <- step @T.Text
            text <- textIdentity (T.pack "identity")
            if text /= T.pack "identity" then error "polymorphic Text result changed" else TIO.putStrLn text
          _ -> error "polymorphic arm changed"
  exercise ({relay} pkg)
  exercise (\value -> {through_callback} pkg value callback)
"#,
                relay = pkg_export(owners, "testapi/api", "relay"),
                through_callback = pkg_export(owners, "testapi/api", "through_callback"),
            )
        }
        ExportDriver::CallableSlotsRoundtrip => {
            format!(
                "  let check :: Eq a => a -> a -> IO (); check actual expected = if actual == expected then pure () else error \"callable slot payload changed\"\n\
                 \x20 productCalls <- Data.IORef.newIORef (0 :: Int)\n\
                 \x20 let productStep value = Data.IORef.modifyIORef' productCalls (+ 1) >> pure (value + 5)\n\
                 \x20 {apply_product} pkg (productStep, 11) >>= (\\value -> check value 16)\n\
                 \x20 {echo_product_view}.Result echoedStep echoedSeed <- {echo_product} pkg (productStep, 17)\n\
                 \x20 check echoedSeed 17\n\
                 \x20 echoedStep echoedSeed >>= (\\value -> check value 22)\n\
                 \x20 {make_product_view}.Result madeStep madeSeed <- {make_product} pkg 23\n\
                 \x20 check madeSeed 23\n\
                 \x20 madeStep 29 >>= (\\value -> check value 29)\n\
                 \x20 sumCalls <- Data.IORef.newIORef (0 :: Int)\n\
                 \x20 let sumStep value = Data.IORef.modifyIORef' sumCalls (+ 1) >> pure (value + 7)\n\
                 \x20 let suppliedSum = {apply_sum_view}.First sumStep\n\
                 \x20 {apply_sum} pkg suppliedSum 31 >>= (\\value -> check value 38)\n\
                 \x20 echoedSum <- {echo_sum} pkg suppliedSum\n\
                 \x20 case echoedSum of\n\
                 \x20   {echo_sum_view}.First step -> step 37 >>= (\\value -> check value 44)\n\
                 \x20   _ -> error \"callable sum arm changed\"\n\
                 \x20 madeSum <- {make_callable_sum} pkg\n\
                 \x20 case madeSum of\n\
                 \x20   {make_callable_sum_view}.First step -> step 41 >>= (\\value -> check value 41)\n\
                 \x20   _ -> error \"callable sum arm changed\"\n\
                 \x20 scalar <- {make_scalar_sum} pkg 97\n\
                 \x20 case scalar of\n\
                 \x20   {make_scalar_sum_view}.Second value -> check value 97\n\
                 \x20   _ -> error \"scalar sum arm changed\"\n\
                 \x20 {apply_sum} pkg scalar 43 >>= (\\value -> check value 97)\n\
                 \x20 echoedScalar <- {echo_sum} pkg scalar\n\
                 \x20 case echoedScalar of\n\
                 \x20   {echo_sum_view}.Second value -> check value 97\n\
                 \x20   _ -> error \"scalar sum arm changed\"\n\
                 \x20 Data.IORef.readIORef productCalls >>= (\\value -> check value 2)\n\
                 \x20 Data.IORef.readIORef sumCalls >>= (\\value -> check value 2)\n\
                 \x20 putStrLn \"callable slots ok\"\n",
                apply_product = pkg_export(owners, "testapi/main", "apply_product"),
                echo_product = pkg_export(owners, "testapi/main", "echo_product"),
                make_product = pkg_export(owners, "testapi/main", "make_product"),
                apply_sum = pkg_export(owners, "testapi/main", "apply_sum"),
                echo_sum = pkg_export(owners, "testapi/main", "echo_sum"),
                make_callable_sum = pkg_export(owners, "testapi/main", "make_callable_sum"),
                make_scalar_sum = pkg_export(owners, "testapi/main", "make_scalar_sum"),
                echo_product_view = owners.export_view("testapi/main", "echo_product"),
                make_product_view = owners.export_view("testapi/main", "make_product"),
                apply_sum_view = owners.export_view("testapi/main", "apply_sum"),
                echo_sum_view = owners.export_view("testapi/main", "echo_sum"),
                make_callable_sum_view = owners.export_view("testapi/main", "make_callable_sum"),
                make_scalar_sum_view = owners.export_view("testapi/main", "make_scalar_sum"),
            )
        }
        ExportDriver::NumericLiteralValues => {
            let mut script = String::new();
            for (index, (leaf, expected)) in NUMERIC_LITERAL_SAMPLES.iter().enumerate() {
                let function = pkg_export(owners, "testapi/main", leaf);
                let value = format!("numeric{index}");
                let check = match expected {
                    NumericLiteralExpected::Integer(_, expected) => {
                        format!("{value} == ({expected})")
                    }
                    NumericLiteralExpected::F32(bits) => {
                        format!("GHC.Float.castFloatToWord32 {value} == 0x{bits:08x}")
                    }
                    NumericLiteralExpected::F64(bits) => {
                        format!("GHC.Float.castDoubleToWord64 {value} == 0x{bits:016x}")
                    }
                };
                script.push_str(&format!(
                    "  {value} <- {function} pkg\n  if {check} then pure () else error \"{leaf}\"\n"
                ));
            }
            script.push_str("  putStrLn \"numeric literals ok\"\n");
            script
        }
        ExportDriver::ScalarRoundtrip => {
            let scalar_samples = [
                ("echo_i128", "(-1208925819614629174706299)"),
                ("echo_u128", "2417851639229258349412391"),
                ("echo_f32", "1.5"),
                ("echo_f32", "(-2.25)"),
                ("echo_f64", "1.0000000000000002"),
                ("echo_f64", "(-3.125)"),
            ];
            let mut script = String::new();
            for (index, (leaf, value)) in scalar_samples.into_iter().enumerate() {
                let echo = pkg_export(owners, "testapi/main", leaf);
                script.push_str(&format!(
                    "  scalar{index} <- {echo} pkg {value}\n  if scalar{index} == {value} then pure () else error \"scalar payload changed\"\n"
                ));
            }
            script.push_str("  putStrLn \"scalar payloads ok\"\n");
            script
        }
        ExportDriver::SameArtifactExchange => format!(
            "  input0 <- {make_hidden} pkg 17\n  result0 <- {read_hidden} pkgSecond input0\n  if result0 /= 17 then error \"exchange payload changed\" else putStrLn (\"direct: \" ++ show result0)\n  input1 <- {make_hidden} pkgSecond 29\n  result1 <- {read_hidden} pkg input1\n  if result1 /= 29 then error \"exchange payload changed\" else putStrLn (\"direct: \" ++ show result1)\n  hidden2 <- {make_hidden} pkg 17\n  input2 <- {boxed} pkg hidden2\n  result2 <- {read_box} pkgSecond input2\n  if result2 /= 17 then error \"exchange payload changed\" else putStrLn (\"box: \" ++ show result2)\n  hidden3 <- {make_hidden} pkgSecond 29\n  input3 <- {boxed} pkgSecond hidden3\n  result3 <- {read_box} pkg input3\n  if result3 /= 29 then error \"exchange payload changed\" else putStrLn (\"box: \" ++ show result3)\n  input4 <- {make_packed} pkg 23\n  result4 <- {read_packed} pkgSecond input4\n  if result4 /= 23 then error \"exchange payload changed\" else putStrLn (\"packed: \" ++ show result4)\n  input5 <- {make_packed} pkgSecond 31\n  result5 <- {read_packed} pkg input5\n  if result5 /= 31 then error \"exchange payload changed\" else putStrLn (\"packed: \" ++ show result5)\n  hidden6 <- {make_hidden} pkg 17\n  input6 <- {boxed_later} pkg hidden6\n  result6 <- {run_box} pkgSecond input6\n  if result6 /= 17 then error \"exchange payload changed\" else putStrLn (\"callback: \" ++ show result6)\n  hidden7 <- {make_hidden} pkgSecond 29\n  input7 <- {boxed_later} pkgSecond hidden7\n  result7 <- {run_box} pkg input7\n  if result7 /= 29 then error \"exchange payload changed\" else putStrLn (\"callback: \" ++ show result7)\n",
            make_hidden = pkg_export(owners, "testapi/api", "make_hidden"),
            read_hidden = pkg_export(owners, "testapi/api", "read_hidden"),
            boxed = pkg_export(owners, "testapi/api", "boxed"),
            read_box = pkg_export(owners, "testapi/api", "read_box"),
            make_packed = pkg_export(owners, "testapi/api", "make_packed"),
            read_packed = pkg_export(owners, "testapi/api", "read_packed"),
            boxed_later = pkg_export(owners, "testapi/api", "boxed_later"),
            run_box = pkg_export(owners, "testapi/api", "run_box"),
        ),
        ExportDriver::OpaqueProductRoundtrip => format!(
            r#"
  let host = KioRunnerBox (11, 17)
      printPair (a, b) = putStrLn (show a ++ " " ++ show b)
  {direct} pkg host >>= printPair
  {relayed} pkg host >>= printPair
  kio <- {make} pkg
  {direct} pkg kio >>= printPair
  {relayed} pkg kio >>= printPair
  {choose} pkg host kio >>= {direct} pkg >>= printPair
  {choose_box} pkg kio host >>= printPair
"#,
            choose = pkg_export(owners, "testapi/main", "choose"),
            choose_box = pkg_export(owners, "testapi/main", "choose_box"),
            direct = pkg_export(owners, "testapi/main", "direct"),
            relayed = pkg_export(owners, "testapi/main", "relayed"),
            make = pkg_export(owners, "testapi/main", "make"),
        ),
        ExportDriver::GenericNominalOpaqueRoundtrip => {
            let selected = haskell_selected_role_type(target_namespace, "testapi", "I32");
            format!(
                r#"
  let printNumber ({selected} value) = print value
  nominal <- {mk_wrapped} pkg ({selected} 37)
  {read} pkg (KioRunnerBox nominal) >>= printNumber
  kio <- {make} pkg ({selected} 61)
  {read} pkg kio >>= printNumber
  let KioRunnerBox native = kio
  {unwrap} pkg native >>= printNumber
"#,
                mk_wrapped = pkg_newtype_export(owners, "testapi/main", "Wrapped", "mk"),
                read = pkg_export(owners, "testapi/main", "read"),
                make = pkg_export(owners, "testapi/main", "make"),
                unwrap = pkg_export(owners, "testapi/main", "unwrap"),
            )
        }
        ExportDriver::OpaqueCompoundRoundtrip => {
            let selected = haskell_selected_role_type(target_namespace, "testapi", "I32");
            format!(
                r#"
  let printNumber ({selected} value) = print value
      printPair ({selected} a, {selected} b) = putStrLn (show a ++ " " ++ show b)
  {read_sum} pkg (KioRunnerBox (Left ({selected} 19))) >>= printNumber
  {read_sum} pkg (KioRunnerBox (Right ())) >>= printNumber
  {make_sum} pkg >>= {read_sum} pkg >>= printNumber
  {make_empty} pkg >>= {read_sum} pkg >>= printNumber
  calls <- Data.IORef.newIORef (0 :: Int)
  let step ({selected} value) = Data.IORef.modifyIORef' calls (+ 1) >> putStrLn "call" >> pure ({selected} (value + 1))
      host = KioRunnerBox step
  Data.IORef.readIORef calls >>= \count -> if count == 0 then pure () else error "opaque callback called during construction"
  {call} pkg host ({selected} 31) >>= printNumber
  {call} pkg host ({selected} 43) >>= printNumber
  Data.IORef.readIORef calls >>= \count -> if count == 2 then pure () else error "opaque callback count changed"
  kio <- {make_callable} pkg
  {call} pkg kio ({selected} 47) >>= printNumber
  nominal <- {mk_wrapped} pkg ({selected} 41, {selected} 43)
  {read_nominal} pkg (KioRunnerBox nominal) >>= printPair
  {make_nominal} pkg >>= {read_nominal} pkg >>= printPair
"#,
                read_sum = pkg_export(owners, "testapi/main", "read_sum"),
                make_sum = pkg_export(owners, "testapi/main", "make_sum"),
                make_empty = pkg_export(owners, "testapi/main", "make_empty"),
                call = pkg_export(owners, "testapi/main", "call"),
                make_callable = pkg_export(owners, "testapi/main", "make_callable"),
                mk_wrapped = pkg_newtype_export(owners, "testapi/main", "Wrapped", "mk"),
                read_nominal = pkg_export(owners, "testapi/main", "read_nominal"),
                make_nominal = pkg_export(owners, "testapi/main", "make_nominal"),
            )
        }
        ExportDriver::HostOwnedRoundtrip => format!(
            "  mapM_ (\\value -> do\n\
             \x20   KioRunnerToken returned <- {echo_token} pkg (KioRunnerToken value)\n\
             \x20   if returned == value then pure () else error \"token payload changed\") [7, 19]\n\
             \x20 KioRunnerBox integer <- {echo_box} pkg (KioRunnerBox (42 :: Data.Int.Int32))\n\
             \x20 if integer == 42 then pure () else error \"integer box payload changed\"\n\
             \x20 KioRunnerBox text <- {echo_box} pkg (KioRunnerBox (T.pack \"box-value\"))\n\
             \x20 if text == T.pack \"box-value\" then pure () else error \"string box payload changed\"\n\
             \x20 putStrLn \"host-owned payloads ok\"\n",
            echo_token = pkg_export(owners, "testapi/main", "echo_token"),
            echo_box = pkg_export(owners, "testapi/main", "echo_box"),
        ),
        // Exercise each declaration's flat view of the binary and wide native shapes.
        ExportDriver::StructuralRoundtrip => {
            let pair_swap = pkg_export(owners, "testapi/main", "pair_swap");
            let pair_ret = format!("{}.Result", owners.export_view("testapi/main", "pair_swap"));
            let dispatch = pkg_export(owners, "testapi/main", "dispatch_left");
            let dispatch_view = owners.export_view("testapi/main", "dispatch_left");
            let dispatch_0 = format!("{dispatch_view}.First");
            let dispatch_1 = format!("{dispatch_view}.Second");
            let rotate = pkg_export(owners, "testapi/main", "rotate");
            let rotate_ret = format!("{}.Result", owners.export_view("testapi/main", "rotate"));
            let classify = pkg_export(owners, "testapi/main", "classify");
            let classify_view = owners.export_view("testapi/main", "classify");
            let classify_0 = format!("{classify_view}.First");
            let classify_4 = format!("{classify_view}.Fifth");
            let classify_9 = format!("{classify_view}.Tenth");
            let echo_sum = pkg_export(owners, "testapi/main", "echo_sum");
            let echo_view = owners.export_view("testapi/main", "echo_sum");
            let arm_names = [
                "First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh", "Eighth",
                "Ninth", "Tenth",
            ];
            let samples = [
                (0, "(-101)"),
                (1, "(-12345)"),
                (2, "(-123456789)"),
                (3, "(-9007199254740993)"),
                (4, "201"),
                (5, "54321"),
                (6, "3456789012"),
                (7, "18014398509481987"),
                (8, "False"),
                (8, "True"),
                (9, "(T.pack \"sum-value\")"),
            ]
            .into_iter()
            .map(|(arm, value)| {
                let pattern = format!("{classify_view}.{}", arm_names[arm]);
                format!("{pattern} {value}")
            })
            .collect::<Vec<_>>()
            .join(", ");
            let payload_arms = (0..10)
                .map(|arm| {
                    let pattern = format!("{echo_view}.{}", arm_names[arm]);
                    let render = match arm {
                        8 => "if value then \"true\" else \"false\"",
                        9 => "T.unpack value",
                        _ => "show value",
                    };
                    format!("          {pattern} value -> {render}\n")
                })
                .collect::<String>();
            let roundtrip = format!(
                "  mapM_ (\\sample -> do\n\
                 \x20   returned <- {echo_sum} pkg sample\n\
                 \x20   tag <- {classify} pkg returned\n\
                 \x20   let payload = case returned of\n{payload_arms}\
                 \x20   putStrLn (show tag ++ \" \" ++ payload)) [{samples}]\n"
            );
            let script = format!(
                "  {pair_swap} pkg (42, T.pack \"hello\") >>= \\({pair_ret} s i) -> putStrLn (T.unpack s ++ \" \" ++ show i)\n  {dispatch} pkg ({dispatch_0} 7) >>= TIO.putStrLn\n  {dispatch} pkg ({dispatch_1} (T.pack \"from-sum\")) >>= TIO.putStrLn\n  {rotate} pkg (1, (2, (3, (4, (5, (6, (7, (8, (9, (10, (11, 12))))))))))) >>= \\({rotate_ret} a b _ _ _ _ _ _ _ _ _ l) -> putStrLn (show a ++ \" \" ++ show b ++ \" \" ++ show l)\n  {classify} pkg ({classify_0} 1) >>= (putStrLn . show)\n  {classify} pkg ({classify_4} 5) >>= (putStrLn . show)\n  {classify} pkg ({classify_9} (T.pack \"ten\")) >>= (putStrLn . show)\n  {choose_first} pkg >>= {classify} pkg >>= (putStrLn . show)\n  {choose_middle} pkg >>= {classify} pkg >>= (putStrLn . show)\n  {choose_last} pkg >>= {classify} pkg >>= (putStrLn . show)\n",
                choose_first = pkg_export(owners, "testapi/main", "choose_first"),
                choose_middle = pkg_export(owners, "testapi/main", "choose_middle"),
                choose_last = pkg_export(owners, "testapi/main", "choose_last"),
            );
            script + &roundtrip
        }
        // `pack(I32, String) -> Tagged` and `first_or(I32, Tagged) -> I32`
        // exported in `testapi/main`, `Tagged = Pr | .`. Chaining them
        // round-trips a sum-arm-over-a-newtype-over-a-product; `first_or`
        // recovers the first field, printed as `7`.
        ExportDriver::NewtypeSumRoundtrip => format!(
            "  packed <- {} pkg 7 (T.pack \"hi\")\n  {} pkg 0 packed >>= (putStrLn . show)\n",
            pkg_export(owners, "testapi/main", "pack"),
            pkg_export(owners, "testapi/main", "first_or"),
        ),
        // `bump(Wrap) -> Wrap` exported in `testapi/main`, where `Wrap` is
        // a bare scalar-payload newtype (`type { Wrap: I32 }`). The
        // Haskell skin erases the bare scalar newtype at the boundary, so
        // the export takes / returns the raw `Int32` payload directly
        // (`Int32 -> m Int32`). Round-trip `7` through it; it prints as `7`.
        ExportDriver::NewtypeScalarRoundtrip => format!(
            "  {} pkg 7 >>= (putStrLn . show)\n",
            pkg_export(owners, "testapi/main", "bump"),
        ),
        ExportDriver::NewtypeIgnoredArgumentRoundtrip => format!(
            "  wrapped <- {} pkg 7\n  {} pkg wrapped >>= (putStrLn . show)\n",
            pkg_export(owners, "testapi/main", "from_i32"),
            pkg_export(owners, "testapi/main", "to_i32"),
        ),
        ExportDriver::RecursiveNewtypeBoundary => format!(
            "  payload <- {base_payload} pkg\n\
             \x20\x20root <- {mk_root} pkg payload\n\
             \x20\x20kept <- {keep} pkg root\n\
             \x20\x20projected <- {get_root} pkg kept\n\
             \x20\x20{accept_payload} pkg projected >>= (putStrLn . show)\n",
            base_payload = pkg_export(owners, "main", "base_payload"),
            mk_root = pkg_newtype_export(owners, "main", "Root", "mk"),
            keep = pkg_export(owners, "main", "keep"),
            get_root = pkg_newtype_export(owners, "main", "Root", "get"),
            accept_payload = pkg_export(owners, "main", "accept_payload"),
        ),
        ExportDriver::NewtypeVisibilityFacade => {
            let selected = host_types
                .iter()
                .find(|binding| matches!(binding.fixture, HostTypeFixture::SelectedRole(_)))
                .map(|binding| {
                    haskell_selected_role_type(target_namespace, binding.module, binding.leaf)
                })
                .expect("newtype-visibility protocol selects one exact host type");
            format!(
            "  a <- {make_a} pkg (KioRunnerSelectedI32 11)\n\
             \x20 KioRunnerSelectedI32 outA <- {read_a} pkg a\n\
             \x20 print outA\n\
             \x20 b <- {make_b} pkg (KioRunnerSelectedI32 22)\n\
             \x20 KioRunnerSelectedI32 outB <- {read_b} pkg b\n\
             \x20 print outB\n\
             \x20 c <- {make_constructor_only} pkg (KioRunnerSelectedI32 33)\n\
             \x20 KioRunnerSelectedI32 outC <- {read_constructor_only} pkg c\n\
             \x20 print outC\n\
             \x20 p <- {make_projector_only} pkg (KioRunnerSelectedI32 44)\n\
             \x20 KioRunnerSelectedI32 outP <- {read_projector_only} pkg p\n\
             \x20 print outP\n\
             \x20 both <- {make_both_public} pkg (KioRunnerSelectedI32 55)\n\
             \x20 KioRunnerSelectedI32 outBoth <- {read_both_public} pkg both\n\
             \x20 print outBoth\n\
             \x20 left <- {make_left} pkg (KioRunnerSelectedI32 66)\n\
             \x20 leftPayload <- {read_left} pkg left\n\
             \x20 leftReboxed <- {make_shared_left} pkg leftPayload\n\
             \x20 KioRunnerSelectedI32 outLeft <- {read_shared_left} pkg leftReboxed\n\
             \x20 print outLeft\n\
             \x20 right <- {make_right} pkg (KioRunnerSelectedI32 77)\n\
             \x20 rightPayload <- {read_right} pkg right\n\
             \x20 rightReboxed <- {make_shared_right} pkg rightPayload\n\
             \x20 KioRunnerSelectedI32 outRight <- {read_shared_right} pkg rightReboxed\n\
             \x20 print outRight\n\
             \x20 constructorPair <- {make_constructor_pair} pkg (KioRunnerSelectedI32 81, KioRunnerSelectedI32 82)\n\
             \x20 (KioRunnerSelectedI32 constructorPairLeft, KioRunnerSelectedI32 constructorPairRight) <- {read_constructor_pair} pkg constructorPair\n\
             \x20 putStrLn (show constructorPairLeft ++ \" \" ++ show constructorPairRight)\n\
             \x20 projectorPair <- {make_projector_pair} pkg (KioRunnerSelectedI32 constructorPairLeft, KioRunnerSelectedI32 constructorPairRight)\n\
             \x20 (KioRunnerSelectedI32 projectorPairLeft, KioRunnerSelectedI32 projectorPairRight) <- {read_projector_pair} pkg projectorPair\n\
             \x20 putStrLn (show projectorPairLeft ++ \" \" ++ show projectorPairRight)\n\
             \x20 constructorGeneric <- {make_constructor_generic} pkg (KioRunnerSelectedI32 85)\n\
             \x20 KioRunnerSelectedI32 constructorGenericOut <- {read_constructor_generic} pkg constructorGeneric\n\
             \x20 print constructorGenericOut\n\
             \x20 projectorGeneric <- {make_projector_generic} pkg (KioRunnerSelectedI32 86)\n\
             \x20 KioRunnerSelectedI32 projectorGenericOut <- {read_projector_generic} pkg projectorGeneric\n\
             \x20 print projectorGenericOut\n\
             \x20 packed <- {make_packed_function} pkg (\\(KioRunnerSelectedI32 l, KioRunnerSelectedI32 r) -> pure (KioRunnerSelectedI32 (l + r)))\n\
             \x20 unpacked <- {read_packed_function} pkg packed\n\
             \x20 unpacked (KioRunnerSelectedI32 constructorPairLeft, KioRunnerSelectedI32 constructorPairRight) >>= \\(KioRunnerSelectedI32 packedOut) -> print packedOut\n\
             \x20 existential <- {make_existential_unit} pkg\n\
             \x20 {read_existential_unit} pkg existential (pure (\\_ -> pure (89 :: Int))) >>= print\n\
             \x20 existentialEmpty <- {make_existential_empty} pkg\n\
             \x20 {read_existential_empty} pkg existentialEmpty (pure (pure (90 :: Int))) >>= print\n\
             \x20 recursiveBothPayload <- {recursive_both_base_payload} pkg\n\
             \x20 recursiveBoth <- {make_recursive_both} pkg recursiveBothPayload\n\
             \x20 recursiveBothOut <- {read_recursive_both} pkg recursiveBoth\n\
             \x20 {recursive_both_payload_is_base} pkg recursiveBothOut >>= \\(KioRunnerSelectedI32 n) -> print n\n\
             \x20 recursiveConstructorPayload <- {recursive_constructor_base_payload} pkg\n\
             \x20 recursiveConstructor <- {make_recursive_constructor} pkg recursiveConstructorPayload\n\
             \x20 recursiveConstructorOut <- {read_recursive_constructor} pkg recursiveConstructor\n\
             \x20 {recursive_constructor_payload_is_base} pkg recursiveConstructorOut >>= \\(KioRunnerSelectedI32 n) -> print n\n\
             \x20 recursiveProjector <- {make_recursive_projector_base} pkg\n\
             \x20 recursiveProjectorOut <- {read_recursive_projector} pkg recursiveProjector\n\
             \x20 {recursive_projector_payload_is_base} pkg recursiveProjectorOut >>= \\(KioRunnerSelectedI32 n) -> print n\n\
             \x20 inputs <- Data.IORef.newIORef ([] :: [Data.Int.Int32])\n\
             \x20 constructed <- {make_constructor_spread} pkg (pure (\\(KioRunnerSelectedI32 seed, _) -> Data.IORef.modifyIORef' inputs (++ [seed]) >> pure (KioRunnerSelectedI32 (seed + 3))))\n\
             \x20 KioRunnerSelectedI32 constructedI32 <- {invoke_constructor_i32} pkg constructed (KioRunnerSelectedI32 101)\n\
             \x20 KioRunnerSelectedI32 constructedUnit <- {invoke_constructor_unit} pkg constructed (KioRunnerSelectedI32 102)\n\
             \x20 constructorInputs <- Data.IORef.readIORef inputs\n\
             \x20 if constructedI32 == 104 && constructedUnit == 105 && constructorInputs == [101, 102] then pure () else fail \"constructor callback changed\"\n\
             \x20 projectorValue <- {make_projector_spread} pkg\n\
             \x20 projected <- {read_projector_spread} pkg projectorValue\n\
             \x20 projectedI32 <- projected @KioRunnerSelectedI32\n\
             \x20 projectedUnit <- projected @()\n\
             \x20 KioRunnerSelectedI32 outputI32 <- projectedI32 (KioRunnerSelectedI32 111, KioRunnerSelectedI32 1)\n\
             \x20 KioRunnerSelectedI32 outputUnit <- projectedUnit (KioRunnerSelectedI32 112, ())\n\
             \x20 if outputI32 == 111 && outputUnit == 112 then pure () else fail \"projector callback changed\"\n\
             \x20 spreadOpens <- Data.IORef.newIORef (0 :: Int)\n\
             \x20 recursiveOpens <- Data.IORef.newIORef (0 :: Int)\n\
             \x20 spreadValue <- {make_existential_spread} pkg\n\
             \x20 spreadResult <- {read_existential_spread} pkg spreadValue (pure (\\payload -> do {{ _ <- payload @(); Data.IORef.modifyIORef' spreadOpens (+ 1); pure (91 :: Int) }}))\n\
             \x20 recursiveValue <- {make_recursive_existential} pkg\n\
             \x20 recursiveResult <- {read_recursive_existential} pkg recursiveValue (pure (\\_ -> Data.IORef.modifyIORef' recursiveOpens (+ 1) >> pure (92 :: Int)))\n\
             \x20 spreadOpenCount <- Data.IORef.readIORef spreadOpens\n\
             \x20 recursiveOpenCount <- Data.IORef.readIORef recursiveOpens\n\
             \x20 if spreadResult == 91 && recursiveResult == 92 && spreadOpenCount == 1 && recursiveOpenCount == 1 then pure () else fail \"existential continuation count changed\"\n",
            make_constructor_spread = pkg_newtype_export(owners, "testapi/types", "Constructor_spread", "mk"),
            invoke_constructor_i32 = pkg_export(owners, "testapi/types", "invoke_constructor_spread_i32"),
            invoke_constructor_unit = pkg_export(owners, "testapi/types", "invoke_constructor_spread_unit"),
            make_projector_spread = pkg_export(owners, "testapi/types", "make_projector_spread_value"),
            read_projector_spread = pkg_newtype_export(owners, "testapi/types", "Projector_spread", "get"),
            make_existential_spread = pkg_export(owners, "testapi/types", "make_existential_spread_value"),
            read_existential_spread = pkg_newtype_export(owners, "testapi/types", "Existential_spread", "get"),
            make_recursive_existential = pkg_export(owners, "testapi/types", "make_recursive_existential_function_value"),
            read_recursive_existential = pkg_newtype_export(owners, "testapi/types", "Recursive_existential_function", "get"),
            make_a = pkg_export(owners, "testapi/types", "make_a"),
            read_a = pkg_export(owners, "testapi/types", "read_a"),
            make_b = pkg_export(owners, "testapi/types", "make_b"),
            read_b = pkg_export(owners, "testapi/types", "read_b"),
            make_constructor_only =
                pkg_newtype_export(owners, "testapi/types", "Constructor_only", "mk",),
            read_constructor_only = pkg_export(owners, "testapi/types", "read_constructor_only_value",),
            make_projector_only = pkg_export(owners, "testapi/types", "make_projector_only_value",),
            read_projector_only =
                pkg_newtype_export(owners, "testapi/types", "Projector_only", "get",),
            make_both_public =
                pkg_newtype_export(owners, "testapi/types", "Both_public", "mk",),
            read_both_public =
                pkg_newtype_export(owners, "testapi/types", "Both_public", "get",),
            make_left = pkg_export(owners, "testapi/left", "make"),
            read_left = pkg_export(owners, "testapi/left", "read"),
            make_shared_left = pkg_newtype_export(owners, "testapi/left", "Shared", "mk"),
            read_shared_left = pkg_newtype_export(owners, "testapi/left", "Shared", "get"),
            make_right = pkg_export(owners, "testapi/right", "make"),
            read_right = pkg_export(owners, "testapi/right", "read"),
            make_shared_right = pkg_newtype_export(owners, "testapi/right", "Shared", "mk"),
            read_shared_right = pkg_newtype_export(owners, "testapi/right", "Shared", "get"),
            make_constructor_pair =
                pkg_newtype_export(owners, "testapi/types", "Constructor_pair", "mk",),
            read_constructor_pair = pkg_export(owners, "testapi/types", "read_constructor_pair_value"),
            make_projector_pair = pkg_export(owners, "testapi/types", "make_projector_pair_value"),
            read_projector_pair =
                pkg_newtype_export(owners, "testapi/types", "Projector_pair", "get",),
            make_constructor_generic = pkg_newtype_export(owners,
                "testapi/types",
                "Constructor_generic",
                "mk",
            ),
            read_constructor_generic =
                pkg_export(owners, "testapi/types", "read_constructor_generic_value"),
            make_projector_generic = pkg_export(owners, "testapi/types", "make_projector_generic_value"),
            read_projector_generic = pkg_newtype_export(owners,
                "testapi/types",
                "Projector_generic",
                "get",
            ),
            make_packed_function =
                pkg_newtype_export(owners, "testapi/types", "Packed_function", "mk",),
            read_packed_function =
                pkg_newtype_export(owners, "testapi/types", "Packed_function", "get",),
            make_existential_unit = pkg_export(owners, "testapi/types", "make_existential_unit_value"),
            read_existential_unit =
                pkg_newtype_export(owners, "testapi/types", "Existential_unit", "get",),
            make_existential_empty = pkg_export(owners, "testapi/types", "make_existential_empty_value"),
            read_existential_empty = pkg_newtype_export(owners,
                "testapi/types",
                "Existential_empty",
                "get",
            ),
            recursive_both_base_payload =
                pkg_export(owners, "testapi/types", "recursive_both_base_payload"),
            make_recursive_both =
                pkg_newtype_export(owners, "testapi/types", "Recursive_both", "mk",),
            read_recursive_both =
                pkg_newtype_export(owners, "testapi/types", "Recursive_both", "get",),
            recursive_both_payload_is_base =
                pkg_export(owners, "testapi/types", "recursive_both_payload_is_base"),
            recursive_constructor_base_payload =
                pkg_export(owners, "testapi/types", "recursive_constructor_base_payload"),
            make_recursive_constructor = pkg_newtype_export(owners,
                "testapi/types",
                "Recursive_constructor",
                "mk",
            ),
            read_recursive_constructor =
                pkg_export(owners, "testapi/types", "read_recursive_constructor_value"),
            recursive_constructor_payload_is_base =
                pkg_export(owners, "testapi/types", "recursive_constructor_payload_is_base",),
            make_recursive_projector_base =
                pkg_export(owners, "testapi/types", "make_recursive_projector_base"),
            read_recursive_projector = pkg_newtype_export(owners,
                "testapi/types",
                "Recursive_projector",
                "get",
            ),
            recursive_projector_payload_is_base =
                pkg_export(owners, "testapi/types", "recursive_projector_payload_is_base"),
        )
            .replace("KioRunnerSelectedI32", &selected)
        }
        ExportDriver::CompoundInputOnce => {
            let direct_view = owners.export_view("testapi/main", "direct");
            let callback_view = owners.export_view("testapi/main", "callback");
            let inner_view = owners.member_view("testapi/main", "Inner", "get");
            let outer_view = owners.member_view("testapi/main", "Outer", "get");
            let choice = owners.member_view("testapi/main", "Choice", "get");
            format!(
                r#"  {call_direct} pkg >>= \({direct_view}.Result number text) -> print number >> TIO.putStrLn text
  {call_callback} pkg (putStrLn "callback" >> pure ({callback_view}.Input'CallbackResult 9 (T.pack "callback-value"))) >>= \({callback_view}.Result number text) -> print number >> TIO.putStrLn text
  {make_outer} pkg (T.pack "nest") 11 13 >>= {echo_outer} pkg >>= \({outer_view}.Result text ({inner_view}.Result left right)) -> TIO.putStrLn text >> print left >> print right
  let printChoice value = {echo_choice} pkg value >>= \result -> case result of
        {choice}.First number -> print number
        {choice}.IsInner ({inner_view}.Result left right) -> print left >> print right
        {choice}.IsOuter ({outer_view}.Result text ({inner_view}.Result left right)) -> TIO.putStrLn text >> print left >> print right
  {make_first} pkg 17 >>= printChoice
  {make_middle} pkg 19 23 >>= printChoice
  {make_last} pkg (T.pack "choice") 29 31 >>= printChoice
  {echo_text} pkg (T.pack "atomic") >>= TIO.putStrLn
"#,
                call_direct = pkg_export(owners, "testapi/main", "direct"),
                call_callback = pkg_export(owners, "testapi/main", "callback"),
                make_outer = pkg_export(owners, "testapi/main", "make_outer"),
                echo_outer = pkg_export(owners, "testapi/main", "echo_outer"),
                echo_choice = pkg_export(owners, "testapi/main", "echo_choice"),
                make_first = pkg_export(owners, "testapi/main", "first"),
                make_middle = pkg_export(owners, "testapi/main", "middle"),
                make_last = pkg_export(owners, "testapi/main", "last"),
                echo_text = pkg_export(owners, "testapi/main", "echo_text"),
            )
        }
        ExportDriver::NestedProductRoundtrip => format!(
            "  {} pkg (T.pack \"nest\") 7 9 >>= \\({}.Result s ({}.Result a b)) -> do\n    TIO.putStrLn s\n    putStrLn (show a)\n    putStrLn (show b)\n",
            pkg_export(owners, "testapi/main", "make"),
            owners.member_view("testapi/main", "Outer", "get"),
            owners.member_view("testapi/main", "Inner", "get"),
        ),
        ExportDriver::CurriedFacade => format!(
            "  {} pkg (T.pack \"ku\") (T.pack \"rz\") >>= TIO.putStrLn\n  {} pkg 1 2 3 >>= (putStrLn . show)\n",
            pkg_export(owners, "testapi/main", "pick"),
            pkg_export(owners, "testapi/main", "last"),
        ),
        ExportDriver::NestedCurriedRoundtrip => {
            let via_host = pkg_export(owners, "testapi/api", "via_host");
            let round_export = pkg_export(owners, "testapi/api", "round_export");
            format!(
                "  let join left = pure (\\right -> pure (left <> T.pack \"/\" <> right))\n\
                 \x20\x20viaHost <- {via_host} pkg join\n\
                 \x20\x20viaHostSecond <- viaHost (T.pack \"env-left\")\n\
                 \x20\x20viaHostSecond (T.pack \"env-right\") >>= TIO.putStrLn . (T.pack \"via host: \" <>)\n\
                 \x20\x20roundExport <- {round_export} pkg join\n\
                 \x20\x20roundExportSecond <- roundExport (T.pack \"export-left\")\n\
                 \x20\x20roundExportSecond (T.pack \"export-right\") >>= TIO.putStrLn . (T.pack \"round export: \" <>)\n"
            )
        }
        ExportDriver::TypeOnlyRoundtrip => format!(
            r#"  putStrLn "ready"
  direct <- ({direct} pkg :: IO (T.Text -> IO T.Text))
  putStrLn "specialized"
  direct (T.pack "direct-string") >>= TIO.putStrLn
  integer <- ({direct} pkg :: IO (Integer -> IO Integer))
  putStrLn "specialized-again"
  integer 42 >>= print
  delayed <- ({delayed} pkg :: IO (T.Text -> IO T.Text))
  putStrLn "unit-called"
  delayed (T.pack "unit-string") >>= TIO.putStrLn
  {ordinary} pkg (T.pack "ordinary-string") >>= TIO.putStrLn
  {phantom} pkg
  putStrLn "phantom-called"
  {phantom_unit} pkg
  putStrLn "phantom-unit-called"
  poly <- ({poly} pkg :: IO (forall b. IO (b -> IO b)))
  putStrLn "poly-returned"
  textIdentity <- poly @T.Text
  textIdentity (T.pack "poly-string") >>= TIO.putStrLn
  integerIdentity <- poly @Integer
  integerIdentity 73 >>= print
"#,
            direct = pkg_export(owners, "testapi/main", "direct"),
            delayed = pkg_export(owners, "testapi/main", "delayed"),
            ordinary = pkg_export(owners, "testapi/main", "ordinary"),
            phantom = pkg_export(owners, "testapi/main", "phantom"),
            phantom_unit = pkg_export(owners, "testapi/main", "phantom_unit"),
            poly = pkg_export(owners, "testapi/main", "poly"),
        ),
        ExportDriver::HostSubstitutedUnitCallback => format!(
            "  {} pkg (\\() -> pure (T.pack \"callback\")) >>= TIO.putStrLn\n",
            pkg_export(owners, "testapi/api", "via_host"),
        ),
        ExportDriver::ReturnedForallCallByValue => {
            format!("  {} pkg\n", pkg_export(owners, "testapi/main", "main"))
        }
        ExportDriver::ReturnedForallHostFailure => format!(
            "  {main} pkg\n\
             \x20\x20result <- Control.Exception.try ({main} pkg) :: IO (Either IOError ())\n\
             \x20\x20case result of\n\
             \x20\x20  Left err\n\
             \x20\x20    | System.IO.Error.ioeGetErrorString err == \"produce failed\" -> putStrLn \"caught\"\n\
             \x20\x20    | otherwise -> Control.Exception.throwIO err\n\
             \x20\x20  Right () -> error \"produce did not throw\"\n",
            main = pkg_export(owners, "testapi/main", "main"),
        ),
        ExportDriver::FacadeSelectorCollisions => format!(
            "  {pkg_fn} pkg\n\
             \x20\x20{value_fn} pkg\n\
             \x20\x20{host_value} pkg\n\
             \x20\x20{mod_api_value} pkg\n\
             \x20\x20{foo_bar_value} pkg 9 1 >>= (putStrLn . show)\n\
             \x20\x20{foo_ubar_value} pkg 10 2 >>= (putStrLn . show)\n\
             \x20\x20{i_value} pkg 41 1 >>= (putStrLn . show)\n\
             \x20\x20{child_fn} pkg\n\
             \x20\x20putStrLn \"api.child function\"\n\
             \x20\x20{child_module} pkg\n\
             \x20\x20putStrLn \"api/child module\"\n\
             \x20\x20child <- {make_child} pkg 30\n\
             \x20\x20_ <- {read_child} pkg child\n\
             \x20\x20putStrLn \"api.Child type\"\n",
            pkg_fn = pkg_export(owners, "testapi/api", "pkg"),
            value_fn = pkg_export(owners, "testapi/api", "value"),
            host_value = pkg_export(owners, "testapi/host", "value"),
            mod_api_value = pkg_export(owners, "testapi/mod_api_value", "value"),
            foo_bar_value = pkg_export(owners, "testapi/foo/bar", "value"),
            foo_ubar_value = pkg_export(owners, "testapi/foo_bar", "value"),
            i_value = pkg_export(owners, "testapi/i", "value"),
            child_fn = pkg_export(owners, "testapi/api", "child"),
            child_module = pkg_export(owners, "testapi/api/child", "value"),
            make_child = pkg_newtype_export(owners, "testapi/api", "Child", "mk"),
            read_child = pkg_newtype_export(owners, "testapi/api", "Child", "get"),
        ),
        ExportDriver::PublicWordNames => format!(
            "  {plain} pkg >>= print\n\
             \x20\x20{leading} pkg >>= print\n\
             \x20\x20{trailing} pkg >>= print\n\
             \x20\x20{both} pkg >>= print\n\
             \x20\x20{double} pkg >>= print\n\
             \x20\x20boxed <- {wrap} pkg (55 :: Data.Int.Int32)\n\
             \x20\x20{unwrap} pkg boxed >>= print\n\
             \x20\x20{keep} pkg (66 :: Data.Int.Int32) >>= print\n\
             \x20\x20firstBox <- {wrap} pkg (77 :: Data.Int.Int32)\n\
             \x20\x20secondBox <- {other_wrap} pkg (88 :: Data.Int.Int32)\n\
             \x20\x20{keep_pair} pkg (firstBox, secondBox) >>= \\(firstWord, secondWord) -> do\n\
             \x20\x20\x20\x20{unwrap} pkg firstWord >>= print\n\
             \x20\x20\x20\x20{other_unwrap} pkg secondWord >>= print\n",
            plain = pkg_export(owners, "word_api", "read_word"),
            leading = pkg_export(owners, "word_api", "_read_word"),
            trailing = pkg_export(owners, "word_api", "read_word_"),
            both = pkg_export(owners, "word_api", "_read_word_"),
            double = pkg_export(owners, "word_api", "read_word__"),
            wrap = pkg_newtype_export(owners, "word_api/word_nodes", "_Word_box__", "mk"),
            unwrap = pkg_newtype_export(owners, "word_api/word_nodes", "_Word_box__", "get"),
            other_wrap = pkg_newtype_export(owners, "word_api/other_nodes", "_Word_box__", "mk"),
            other_unwrap = pkg_newtype_export(owners, "word_api/other_nodes", "_Word_box__", "get"),
            keep = pkg_export(owners, "word_api/word_nodes", "keep_word"),
            keep_pair = pkg_export(owners, "word_api", "keep_pair"),
        ),
        ExportDriver::ModuleAliasScopeCollision => {
            let a_ret = format!("{}.Result", owners.export_view("testapi/a", "make"));
            let b_ret = format!("{}.Result", owners.export_view("testapi/b", "make"));
            format!(
                "  _ <- {make_a} pkg >>= \\({a_ret} a0 a1) -> {consume_a} pkg (a0, a1)\n\
                 \x20\x20_ <- {make_b} pkg >>= \\({b_ret} b0 b1 b2) -> {consume_b} pkg (b0, (b1, b2))\n\
                 \x20\x20pure ()\n",
                make_a = pkg_export(owners, "testapi/a", "make"),
                consume_a = pkg_export(owners, "testapi/a", "consume"),
                make_b = pkg_export(owners, "testapi/b", "make"),
                consume_b = pkg_export(owners, "testapi/b", "consume"),
            )
        }
        ExportDriver::WideCallable => {
            let arguments = (0..WIDE_CALLABLE_SLOT_COUNT)
                .map(|index| index.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            let callback_argument = (0..WIDE_CALLABLE_SLOT_COUNT - 1)
                .rev()
                .fold((WIDE_CALLABLE_SLOT_COUNT - 1).to_string(), |tail, head| {
                    format!("({head}, {tail})")
                });
            let ret = format!("{}.Result", owners.export_view("testapi/main", "select"));
            let callback_ret = format!(
                "{}.Result'CallbackResult",
                owners.export_view("testapi/main", "make_select")
            );
            format!(
                "  {select} pkg {arguments} >>= \\({ret} first middle last) -> do\n    print first\n    print middle\n    print last\n    callback <- {make_select} pkg\n    callback {callback_argument} >>= \\({callback_ret} callbackFirst callbackMiddle callbackLast) -> do\n      print callbackFirst\n      print callbackMiddle\n      print callbackLast\n",
                select = pkg_export(owners, "testapi/main", "select"),
                make_select = pkg_export(owners, "testapi/main", "make_select"),
            )
        }
        // `apply_via[K][R](f: K -> R, x: K) -> R` stays natively
        // polymorphic on the Haskell facade
        // (`(t_k -> m t_r) -> t_k -> m t_r`), so the driver instantiates it
        // at two ordinary Haskell types.
        ExportDriver::PolyCallbackRoundtrip => {
            let apply_via = pkg_export(owners, "testapi/main", "apply_via");
            format!(
                "  {apply_via} pkg (\\s -> pure (T.pack \"via: \" <> s)) (T.pack \"apply\") >>= TIO.putStrLn\n  {apply_via} pkg (\\n -> pure (n + 8)) (7 :: Int) >>= (putStrLn . show)\n"
            )
        }
        // `mk` constructs the exported `Pair` newtype's nominal carrier
        // from one tuple parameter; `get` projects
        // the product return through its boundary pattern.
        ExportDriver::TypeRoundtrip => format!(
            "  boxed <- {} pkg (T.pack \"export-type-left\", T.pack \"export-type-right\")\n  {} pkg boxed >>= \\({}.Result l r) -> do\n    TIO.putStrLn l\n    TIO.putStrLn r\n",
            pkg_newtype_export(owners, "testapi/types", "Pair", "mk"),
            pkg_newtype_export(owners, "testapi/types", "Pair", "get"),
            owners.member_view("testapi/types", "Pair", "get"),
        ),
        ExportDriver::Main { .. } | ExportDriver::Coexist => return None,
    };
    Some(body)
}

/// The exported `main` boundary-wrapper name for its exact declaring module.
fn main_wrapper_name(owners: &mut PublicOwners<'_>, module: &str) -> String {
    pkg_export(owners, module, "main")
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
        | HostFnBodyKind::SupplyPacked
        | HostFnBodyKind::ObservePacked { .. }
        | HostFnBodyKind::TraceUnit { .. }
        | HostFnBodyKind::StagedUnitCall
        | HostFnBodyKind::UnreachableI32Print { .. } => CanonicalKind::Custom,
    }
}

/// Render each protocol method in its public owner class. The fixture supplies
/// the concrete host types and GHC checks the body at the class signature.
fn render_haskell_body_for_binding(
    owners: &mut PublicOwners<'_>,
    binding: &HostFnBinding,
    kind: &CanonicalKind,
    target_namespace: &str,
    host_types: &[HostTypeBinding],
) -> String {
    match binding.body {
        HostFnBodyKind::InstanceMark { .. } => "\\arg0 -> putStrLn (exchangeLabel ++ \": \" ++ show arg0)".to_owned(),
        // `make_token(I32) -> Token` using the runner's exact Token newtype.
        HostFnBodyKind::MakeToken { value_i32, .. } => {
            let value =
                haskell_role_into_native(value_i32, host_types, target_namespace, "arg0");
            format!("\\arg0 -> pure (KioRunnerToken ({value}))")
        }
        // `token_value(Token) -> I32`: unwrap the fixture newtype.
        HostFnBodyKind::TokenValue { value_i32, .. } => {
            let value =
                haskell_role_from_native(value_i32, host_types, target_namespace, "arg0");
            format!("\\(KioRunnerToken arg0) -> pure ({value})")
        }
        // `box_make` / `box_get` wrap and unwrap the runner's exact Box type.
        HostFnBodyKind::BoxMake { box_type: _ } => "\\arg0 -> pure (KioRunnerBox arg0)".to_owned(),
        HostFnBodyKind::ChooseRight { .. } => "\\_ right -> putStrLn \"choose\" >> pure right".to_owned(),
        HostFnBodyKind::BoxGet { box_type: _ } => "\\(KioRunnerBox arg0) -> pure arg0".to_owned(),
        // The emitted polymorphic-function newtype crosses unchanged.
        HostFnBodyKind::RoundFunctor | HostFnBodyKind::RoundMonad | HostFnBodyKind::RoundPicker => {
            "\\arg0 -> pure arg0".to_owned()
        }
        HostFnBodyKind::RoundPolyThunk => {
            "\\arg0 -> kioPure @(forall (t :: Data.Kind.Type). IO (IO ())) arg0".to_owned()
        }
        HostFnBodyKind::RoundPolyUnitSlot => "\\arg0 -> pure arg0".to_owned(),
        HostFnBodyKind::SupplyPacked => {
            let mk = pkg_newtype_export(owners, "testapi/types", "Packed", "mk");
            format!(
                r#"do
    Data.IORef.modifyIORef' suppliedCounts (\(supplies, reads) -> (supplies + 1, reads))
    seed <- Data.IORef.newIORef ()
    let readSeed candidate = do
          Data.IORef.modifyIORef' suppliedCounts (\(supplies, reads) -> (supplies, reads + 1))
          if candidate == seed then pure 97 else fail "unexpected existential seed"
    {mk} pkg (seed, readSeed)"#
            )
        }
        HostFnBodyKind::ObservePacked { .. } => {
            let read = pkg_newtype_export(owners, "testapi/types", "Packed", "get");
            format!("\\arg0 -> do {{ Data.IORef.modifyIORef' existentialCounts (\\(observations, openings) -> (observations + 1, openings)); {read} pkg arg0 (pure (\\(seed, step) -> do {{ Data.IORef.modifyIORef' existentialCounts (\\(observations, openings) -> (observations, openings + 1)); step seed }})) }}")
        }
        HostFnBodyKind::StagedSecond { .. } => "\\_arg0 arg1 -> pure arg1".to_owned(),
        HostFnBodyKind::NestedCurriedRoundtrip { .. } => {
            "\\arg0 -> do { step <- arg0 (T.pack \"host-left\"); value <- step (T.pack \"host-right\"); TIO.putStrLn (T.pack \"round host probe: \" <> value); pure arg0 }".to_owned()
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { .. } => {
            "\\arg0 -> arg0 () >>= \\value -> pure (T.pack \"host/\" <> value)".to_owned()
        }
        HostFnBodyKind::ReturnedForallUnit => {
            "do { produced <- Data.IORef.readIORef returnedForallProduced; if produced then do { TIO.putStrLn (T.pack \"throw\"); Control.Exception.throwIO (System.IO.Error.userError \"produce failed\") } else do { Data.IORef.writeIORef returnedForallProduced True; TIO.putStrLn (T.pack \"produce\"); pure @IO @(forall (a :: Data.Kind.Type). IO ()) kioRunnerPolymorphicUnit } }".to_owned()
        }
        HostFnBodyKind::TraceUnit { text } => {
            format!("TIO.putStrLn (T.pack {text:?})")
        }
        HostFnBodyKind::ForallStageEffects => {
            "do { TIO.putStrLn (T.pack \"create\"); pure @IO @(forall (a :: Data.Kind.Type). IO ()) (TIO.putStrLn (T.pack \"apply\")) }".to_owned()
        }
        HostFnBodyKind::StagedUnitCall => {
            "\\_arg0 -> TIO.putStrLn (T.pack \"staged Unit host call\")".to_owned()
        }
        // `apply_poly(f) -> String`: instantiate the rank-N callback at Text,
        // sequence the observable type-application stage, then invoke the
        // resulting value function.
        HostFnBodyKind::ApplyPoly { .. } => {
            "\\arg0 -> arg0 @Data.Text.Text >>= \\__poly -> __poly (T.pack \"rank-n\\n\")"
                .to_owned()
        }
        // `make_step(delta) -> I32 -> I32`: return a native step closure.
        HostFnBodyKind::MakeStep { .. } => "\\arg0 -> pure (\\n -> pure (n + arg0))".to_owned(),
        HostFnBodyKind::MakePairStructural { .. } =>
            "\\arg0 arg1 -> pure (arg0, arg1)".to_owned(),
        HostFnBodyKind::ProducePair { .. } =>
            "putStrLn \"direct\" >> pure (7, T.pack \"direct-value\")".to_owned(),
        HostFnBodyKind::SumToString { .. } =>
            "\\arg0 -> pure (case arg0 of { Left n -> T.pack (show n); Right s -> s })".to_owned(),
        HostFnBodyKind::DirectSumForallEcho { .. } => "\\arg0 -> putStrLn \"echo\" >> pure arg0".to_owned(),
        // `call_step(step, seed) -> I32`: the callback takes one nested tuple.
        HostFnBodyKind::CallStep { .. } => {
            "\\arg0 arg1 -> arg0 (arg1, (T.pack \"compound-callback\", True))".to_owned()
        }
        HostFnBodyKind::MakePairCallback { .. } =>
            "\\arg0 arg1 -> fst <$> arg0 arg1".to_owned(),
        HostFnBodyKind::UnreachableI32Print { .. } => {
            "\\_ -> error \"unreachable host fixture\"".to_owned()
        }
        HostFnBodyKind::Print { string } => {
            let value = haskell_role_into_native(string, host_types, target_namespace, "arg0");
            format!("\\arg0 -> TIO.putStr ({value})")
        }
        HostFnBodyKind::Eprint { string } => {
            let value = haskell_role_into_native(string, host_types, target_namespace, "arg0");
            format!("\\arg0 -> hPutStr stderr (T.unpack ({value}))")
        }
        HostFnBodyKind::NumericToString { value, string } => {
            let native = haskell_role_into_native(value, host_types, target_namespace, "arg0");
            let rendered = match value.fixture.role() {
                "f32" => format!(
                    "T.pack (let {{ s = show (realToFrac ({native}) :: Double) }} in if Data.List.isSuffixOf \".0\" s then take (length s - 2) s else s)"
                ),
                "f64" => format!(
                    "T.pack (let {{ s = show ({native}) }} in if Data.List.isSuffixOf \".0\" s then take (length s - 2) s else s)"
                ),
                _ => format!("T.pack (show ({native}))"),
            };
            let result =
                haskell_role_from_native(string, host_types, target_namespace, &rendered);
            format!("\\arg0 -> pure ({result})")
        }
        HostFnBodyKind::Arithmetic {
            operation, number, ..
        } if matches!(
            number.resolve(host_types).fixture,
            HostTypeFixture::SelectedRole(_)
        ) =>
        {
            let left = haskell_role_into_native(number, host_types, target_namespace, "arg0");
            let right = haskell_role_into_native(number, host_types, target_namespace, "arg1");
            let value = match operation {
                "add" => format!("({left}) + ({right})"),
                "sub" => format!("({left}) - ({right})"),
                "mul" => format!("({left}) * ({right})"),
                "div" => format!("quot ({left}) ({right})"),
                "mod" => format!("rem ({left}) ({right})"),
                other => unreachable!(
                    "unsupported selected-role arithmetic operation `{other}` in Haskell runner"
                ),
            };
            let result =
                haskell_role_from_native(number, host_types, target_namespace, &value);
            format!("\\arg0 arg1 -> pure ({result})")
        }
        _ => render_haskell_body(kind, binding, owners),
    }
}

/// Render a native-typed Haskell host body (an `IO`-returning lambda) for
/// one canonical kind. The args arrive as native Haskell values (`arg0`,
/// `arg1`, …); the body returns `IO <native ret>`.
fn render_haskell_body(
    kind: &CanonicalKind,
    binding: &HostFnBinding,
    owners: &mut PublicOwners<'_>,
) -> String {
    let source_leaf = binding.leaf;
    let mut sum_arms = |prefix: &str| {
        let module = owners.host_view(binding.module, binding.leaf);
        (
            format!("{module}.{prefix}First"),
            format!("{module}.{prefix}Second"),
        )
    };
    match kind {
        CanonicalKind::Print => "\\arg0 -> TIO.putStr arg0".to_owned(),
        CanonicalKind::Eprint => "\\arg0 -> hPutStr stderr (T.unpack arg0)".to_owned(),
        CanonicalKind::PrintI32 => "\\arg0 -> TIO.putStr (T.pack (show arg0))".to_owned(),
        CanonicalKind::Exit => {
            // `exitWith :: ExitCode -> IO a` is return-polymorphic through
            // divergence, so it inhabits the emitted `IO Data.Void.Void`
            // field directly. A trailing concrete return would break that
            // boundary type.
            "\\arg0 -> let { n = fromIntegral arg0 :: Int; c = max 0 (min 125 n) } in \
             exitWith (if c == 0 then ExitSuccess else ExitFailure c)"
                .to_owned()
        }
        CanonicalKind::StringLen => "\\arg0 -> pure (fromIntegral (T.length arg0))".to_owned(),
        CanonicalKind::StringSlice => render_string_slice(),
        CanonicalKind::StringConcat => "\\arg0 arg1 -> pure (T.append arg0 arg1)".to_owned(),
        CanonicalKind::StringEq => "\\arg0 arg1 -> pure (arg0 == arg1)".to_owned(),
        CanonicalKind::BoolToString => {
            "\\arg0 -> pure (T.pack (if arg0 then \"true\" else \"false\"))".to_owned()
        }
        CanonicalKind::NumericToString { kind } => numeric_to_string_body(kind),
        CanonicalKind::Arith { op, kind } => int_arith_body(op, kind),
        CanonicalKind::FloatArith { op, .. } => float_arith_body(op),
        CanonicalKind::Cmp { cmp, kind } => cmp_body(cmp, kind),
        // Sum-returning host fns build their result through the emitted
        // declaration-local sum patterns, keeping
        // the bodies independent of the nested `Either` representation.
        CanonicalKind::StringCodeAt => render_string_code_at(sum_arms("")),
        CanonicalKind::StringToInt => render_string_to_int(sum_arms("")),
        CanonicalKind::ReadAsciiLine => render_read_ascii_line(sum_arms("")),
        CanonicalKind::Loop => render_loop_body(sum_arms("Arg1'CallbackResult'")),
        CanonicalKind::LoopReentry => {
            let (v0, v1) = sum_arms("Arg1'CallbackResult'");
            format!(
                "\\arg0 arg1 -> let {{ run state = arg0 (run, state) >>= \\next -> case next of \
                 {{ {v0} state' -> run state'; {v1} result -> pure result }} }} in run arg1"
            )
        }
        CanonicalKind::Array(op) => render_array_body(op, || sum_arms("")),
        // The runner chooses one ordinary tagged host type for the package's
        // exact non-role `Scalar` declaration.
        CanonicalKind::MakeScalar => render_make_scalar_body(),
        // `scalar_of_<kind>(v) -> Scalar`: inject the native value into the
        // runner's exact tagged Scalar type.
        CanonicalKind::ScalarOf { kind } => render_scalar_of_body(kind),
        // `scalar_as_<kind>(Scalar) -> . | <Kind>`: inspect the tagged
        // scalar; arm `_1` is the typed value when it holds that kind,
        // arm `_0` is unit otherwise.
        CanonicalKind::ScalarAs { kind } => render_scalar_as_body(kind, sum_arms("")),
        // `scalar_is_true(Scalar) -> Bool`: a bool-shaped scalar yields its
        // truth; any other shape is not true (a well-typed guest never asks).
        CanonicalKind::ScalarIsTrue => {
            "\\arg0 -> pure (case arg0 of { KioRunnerScalarBool b -> b; _ -> False })".to_owned()
        }
        CanonicalKind::Custom => unreachable!(
            "Haskell protocol body `{source_leaf}` reached canonical rendering without an exact body"
        ),
    }
}

/// `make_scalar(text, representation) -> Scalar`: use the fixture-private
/// representation key to parse the value text into the runner's chosen exact
/// `Scalar` host type.
fn render_make_scalar_body() -> String {
    "\\arg0 arg1 -> pure (case arg1 of \
     { _ | arg1 == T.pack \"I32\" || arg1 == T.pack \"Int\" -> KioRunnerScalarI32 (read (T.unpack arg0)) \
     ; _ | arg1 == T.pack \"F64\" || arg1 == T.pack \"F32\" -> KioRunnerScalarF64 (read (T.unpack arg0)) \
     ; _ | arg1 == T.pack \"String\" || arg1 == T.pack \"Str\" -> KioRunnerScalarString arg0 \
     ; _ | arg1 == T.pack \"Bool\" -> KioRunnerScalarBool (arg0 == T.pack \"t\") \
     ; _ -> error (\"make_scalar: unknown representation key \" ++ T.unpack arg1) })"
        .to_owned()
}

/// `scalar_of_<kind>(v) -> Scalar`: inject into the runner's exact scalar.
fn render_scalar_of_body(kind: &str) -> String {
    let wrap = match kind {
        "i32" => "KioRunnerScalarI32 arg0",
        "f64" => "KioRunnerScalarF64 arg0",
        "str" => "KioRunnerScalarString arg0",
        "bool" => "KioRunnerScalarBool arg0",
        other => return format!("\\arg0 -> error \"scalar_of_{other}: unsupported kind\""),
    };
    format!("\\arg0 -> pure ({wrap})")
}

/// `scalar_as_<kind>(Scalar) -> . | <Kind>`: project the erased scalar. Arm
/// `_1` is the typed value when the box holds that kind; arm `_0` is unit.
fn render_scalar_as_body(kind: &str, (v0, v1): (String, String)) -> String {
    match kind {
        "i32" => format!(
            "\\arg0 -> pure (case arg0 of {{ KioRunnerScalarI32 n -> {v1} n; _ -> {v0} () }})"
        ),
        "f64" => format!(
            "\\arg0 -> pure (case arg0 of {{ KioRunnerScalarF64 d -> {v1} d; _ -> {v0} () }})"
        ),
        "str" => format!(
            "\\arg0 -> pure (case arg0 of {{ KioRunnerScalarString s -> {v1} s; _ -> {v0} () }})"
        ),
        "bool" => format!(
            "\\arg0 -> pure (case arg0 of {{ KioRunnerScalarBool b -> {v1} b; _ -> {v0} () }})"
        ),
        other => format!("\\arg0 -> error \"scalar_as_{other}: unsupported kind\""),
    }
}

fn render_string_slice() -> String {
    // `string_slice(s, start, end) -> Str`: half-open byte slice; invalid
    // ranges fail loudly. Text indexes by character; Kio's canonical
    // strings here are ASCII, so char index == byte index.
    "\\arg0 arg1 arg2 -> let { st = fromIntegral arg1 :: Int; en = fromIntegral arg2 :: Int; \
     n = T.length arg0 } in if st < 0 || st > en || en > n \
     then (hPutStr stderr \"string_slice: invalid range\\n\" >> exitWith (ExitFailure 1) >> pure T.empty) \
     else pure (T.take (en - st) (T.drop st arg0))"
        .to_owned()
}

/// `string_code_at(s, i) -> Int | .`: arm `_0` is the byte value, arm `_1`
/// is unit. Build through the emitted per-arm pattern synonyms.
fn render_string_code_at((v0, v1): (String, String)) -> String {
    format!(
        "\\arg0 arg1 -> let {{ n = fromIntegral arg1 :: Int }} in \
         if n < 0 || n >= T.length arg0 then pure ({v1} ()) \
         else pure ({v0} (fromIntegral (Data.Char.ord (T.index arg0 n))))"
    )
}

/// `string_to_int(s) -> Int | .`: arm `_0` is the parsed i32, arm `_1` is
/// unit when the text is not a valid signed base-10 i32.
fn render_string_to_int((v0, v1): (String, String)) -> String {
    // `Text.Read.readMaybe` over the unpacked String, narrowed to Int32 so
    // out-of-range input yields the `()` arm (matching the JS / Go / Swift
    // runners' i32 parse).
    format!(
        "\\arg0 -> case (Text.Read.readMaybe (T.unpack arg0) :: Maybe Integer) of \
         {{ Just n | n >= -2147483648 && n <= 2147483647 -> pure ({v0} (fromInteger n)); \
         _ -> pure ({v1} ()) }}"
    )
}

/// `read_ascii_line() -> Str | .`: arm `_0` is the next ASCII line from
/// stdin, arm `_1` is unit at EOF. Non-ASCII input is a runner error.
fn render_read_ascii_line((v0, v1): (String, String)) -> String {
    format!(
        "do {{ eof <- isEOF; \
         if eof then pure ({v1} ()) else do {{ \
         line <- getLine; \
         if all (\\c -> Data.Char.ord c < 128) line \
         then pure ({v0} (T.pack line)) \
         else (hPutStr stderr \"read_ascii_line: non-ASCII input\\n\" >> exitWith (ExitFailure 1) >> pure ({v1} ())) }} }}"
    )
}

/// `loop[s][r](step, state) -> r`: drive the step callback until it returns
/// the exit arm. Its callback-result patterns distinguish continuation from exit.
fn render_loop_body((v0, v1): (String, String)) -> String {
    format!(
        "\\arg0 arg1 -> let {{ go st = arg0 st >>= \\res -> case res of \
         {{ {v0} next -> go next; {v1} result -> pure result }} }} in go arg1"
    )
}

/// Render an `array_*` host body. The runner's exact `Array[T]` type wraps an
/// `IORef [T]`; `array_pop_back` returns a `T | .` sum through its per-arm
/// pattern synonyms.
fn render_array_body(op: &ArrayOp, sum_arms: impl FnOnce() -> (String, String)) -> String {
    // The receiver array handle is `arg0`; bind its `IORef` once.
    let recv = "let KioRunnerArray r = arg0 in ";
    match op {
        ArrayOp::MakeEmpty => "fmap KioRunnerArray (Data.IORef.newIORef [])".to_owned(),
        ArrayOp::MakeFilled => {
            // arg0 = count (Int32), arg1 = fill element.
            "\\arg0 arg1 -> if arg0 < 0 then error \"array_make_filled: negative size\" \
             else fmap KioRunnerArray (Data.IORef.newIORef (replicate (fromIntegral arg0) arg1))"
                .to_owned()
        }
        ArrayOp::Len => {
            format!("\\arg0 -> {recv} fmap (fromIntegral . length) (Data.IORef.readIORef r)")
        }
        ArrayOp::Get => {
            format!(
                "\\arg0 arg1 -> {recv} do {{ xs <- Data.IORef.readIORef r; \
                 let {{ i = fromIntegral arg1 :: Int }}; \
                 if i < 0 || i >= length xs then error \"array_get: out of bounds\" \
                 else pure (xs !! i) }}"
            )
        }
        ArrayOp::Set => {
            format!(
                "\\arg0 arg1 arg2 -> {recv} do {{ xs <- Data.IORef.readIORef r; \
                 let {{ i = fromIntegral arg1 :: Int }}; \
                 if i < 0 || i >= length xs then error \"array_set: out of bounds\" \
                 else Data.IORef.writeIORef r (take i xs ++ [arg2] ++ drop (i + 1) xs) }}"
            )
        }
        ArrayOp::Push => {
            format!("\\arg0 arg1 -> {recv} Data.IORef.modifyIORef' r (++ [arg1])")
        }
        ArrayOp::PopBack => {
            let (v0, v1) = sum_arms();
            format!(
                "\\arg0 -> {recv} do {{ xs <- Data.IORef.readIORef r; \
                 if null xs then pure ({v1} ()) \
                 else do {{ Data.IORef.writeIORef r (init xs); pure ({v0} (last xs)) }} }}"
            )
        }
        ArrayOp::Swap => {
            format!(
                "\\arg0 arg1 arg2 -> {recv} do {{ xs <- Data.IORef.readIORef r; \
                 let {{ i = fromIntegral arg1 :: Int; j = fromIntegral arg2 :: Int; n = length xs }}; \
                 if i < 0 || i >= n || j < 0 || j >= n then error \"array_swap: out of bounds\" \
                 else Data.IORef.writeIORef r [ if k == i then xs !! j else if k == j then xs !! i else x | (k, x) <- zip [0..] xs ] }}"
            )
        }
        ArrayOp::Clear => {
            format!("\\arg0 -> {recv} Data.IORef.writeIORef r []")
        }
        ArrayOp::Clone => {
            format!(
                "\\arg0 -> {recv} do {{ xs <- Data.IORef.readIORef r; \
                 fmap KioRunnerArray (Data.IORef.newIORef xs) }}"
            )
        }
    }
}

fn int_arith_body(op: &str, kind: &str) -> String {
    if kind == "i128" || kind == "u128" {
        let signed = kind == "i128";
        let core = match op {
            "add" => "(arg0 + arg1)",
            "sub" => "(arg0 - arg1)",
            "mul" => "(arg0 * arg1)",
            "div" => "(quot arg0 arg1)",
            "mod" => "(rem arg0 arg1)",
            _ => "arg0",
        };
        // Wrap an Integer into the 128-bit two's-complement / modular range.
        let wrap = if signed {
            format!(
                "let {{ m = 340282366920938463463374607431768211456; h = 170141183460469231731687303715884105728; r0 = {core} `mod` m; r = if r0 < 0 then r0 + m else r0 }} in if r >= h then r - m else r"
            )
        } else {
            format!(
                "let {{ m = 340282366920938463463374607431768211456; r0 = {core} `mod` m }} in if r0 < 0 then r0 + m else r0"
            )
        };
        return format!("\\arg0 arg1 -> pure ({wrap})");
    }
    // Fixed-width Haskell integers wrap on overflow (the `Int8`/.../`Word64`
    // arithmetic is modular), matching Kio's width-mod semantics.
    let core = match op {
        "add" => "arg0 + arg1",
        "sub" => "arg0 - arg1",
        "mul" => "arg0 * arg1",
        "div" => "quot arg0 arg1",
        "mod" => "rem arg0 arg1",
        _ => "arg0",
    };
    format!("\\arg0 arg1 -> pure ({core})")
}

fn float_arith_body(op: &str) -> String {
    let core = match op {
        "add" => "arg0 + arg1",
        "sub" => "arg0 - arg1",
        "mul" => "arg0 * arg1",
        "div" => "arg0 / arg1",
        _ => "arg0",
    };
    format!("\\arg0 arg1 -> pure ({core})")
}

fn cmp_body(cmp: &str, _kind: &str) -> String {
    let op = match cmp {
        "eq" => "==",
        "lt" => "<",
        "leq" | "le" => "<=",
        "gt" => ">",
        "geq" | "ge" => ">=",
        _ => "==",
    };
    format!("\\arg0 arg1 -> pure (arg0 {op} arg1)")
}

fn numeric_to_string_body(kind: &str) -> String {
    match kind {
        "f32" | "f64" => float_to_string_body(kind),
        _ => "\\arg0 -> pure (T.pack (show arg0))".to_owned(),
    }
}

fn float_to_string_body(kind: &str) -> String {
    // The canonical Kio float string is the shortest round-trip form with no
    // trailing `.0` on a whole-valued float — what JS (`String(3.0)` → `"3"`)
    // and the Go runner (`strconv.FormatFloat(x, 'g', -1, 64)`) produce.
    // Haskell `show` on a `Double` prints the shortest decimal that
    // round-trips but keeps the `.0` (`3.0`, `1.5`, `0.1`); strip a trailing
    // `.0` so a whole-valued float matches (`3.0` → `3`). A non-whole value
    // (`562.406`) and scientific notation (`…e21`, never ending in `.0`) are
    // left as `show` gives them. An f32 widens to `Double` first so both
    // kinds format identically.
    let show_expr = if kind == "f32" {
        "show (realToFrac arg0 :: Double)"
    } else {
        "show arg0"
    };
    format!(
        "\\arg0 -> pure (T.pack (let {{ s = {show_expr} }} in \
         if Data.List.isSuffixOf \".0\" s then take (length s - 2) s else s))"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_project_disables_shared_libraries_for_all_local_packages() {
        let mut files = Vec::new();
        add_host_project(&mut files, &["first-library", "second-library"]);
        let (_, bytes) = files
            .iter()
            .find(|(path, _)| path == Path::new("cabal.project"))
            .unwrap();
        let project = std::str::from_utf8(bytes).unwrap();
        assert!(project.lines().any(|line| line == "shared: False"));
    }

    #[test]
    fn cabal_dependency_uses_the_declared_name() {
        let files = vec![
            (
                PathBuf::from("Imports.hs"),
                b"module Imports where".to_vec(),
            ),
            (
                PathBuf::from("local-name.cabal"),
                b"cabal-version: 2.4\nname: native-dependency\n".to_vec(),
            ),
        ];
        assert_eq!(cabal_dependency(&files), Ok("native-dependency"));
    }

    #[test]
    fn source_collection_preserves_a_dotted_facade_path() {
        let root = tempfile::tempdir().expect("create source tree");
        let nested = root.path().join("Foo");
        fs::create_dir_all(&nested).expect("create namespace directory");
        fs::write(nested.join("Runtime.hs"), b"module Foo.Runtime where\n")
            .expect("write dotted facade");

        let mut files = Vec::new();
        collect_haskell_files(root.path(), &mut files).expect("collect Haskell facade");

        assert_eq!(
            files,
            vec![(
                PathBuf::from("Foo/Runtime.hs"),
                b"module Foo.Runtime where\n".to_vec()
            )]
        );
    }

    #[test]
    fn main_wrapper_uses_the_exact_declaring_module() {
        let mut owners = PublicOwners::new("Pkg", "testapi");
        assert_eq!(
            main_wrapper_name(&mut owners, "testapi/main"),
            "Pkg.Main.main"
        );
        assert_eq!(main_wrapper_name(&mut owners, "testapi"), "Pkg.Source.main");
        assert_eq!(
            main_wrapper_name(&mut owners, "other/main"),
            "Pkg.Modules.Other.Main.main"
        );
    }

    fn assert_utf8_streams(driver: &str) {
        for stream in ["stdout", "stderr"] {
            let setup = format!("hSetEncoding {stream} utf8");
            assert!(driver.contains(&setup), "missing {setup}");
        }
    }

    #[test]
    fn single_package_drivers_use_only_the_public_package_module() {
        for &protocol in RunnerProtocol::ALL {
            if protocol == RunnerProtocol::Coexist {
                continue;
            }
            let namespace = "RunnerFixture";
            let host =
                haskell_host_api_for_protocol(protocol, &PublicOwners::new(namespace, "testapi"));
            let host_types = contract_host_types(protocol);
            let driver = build_driver(
                &host,
                protocol,
                namespace,
                "testapi",
                "testapi-package",
                &host_types,
            )
            .unwrap_or_else(|error| panic!("{protocol:?}: {error}"));

            if protocol.contract().execution != ProtocolExecution::CompileOnly {
                assert_utf8_streams(&driver);
                let reads_ascii =
                    protocol.contract().host_fns.iter().any(|binding| {
                        matches!(binding.body, HostFnBodyKind::ReadAsciiLine { .. })
                    });
                for setup in [
                    "hSetEncoding stdin latin1",
                    "hSetNewlineMode stdin universalNewlineMode",
                ] {
                    assert_eq!(driver.contains(setup), reads_ascii, "{protocol:?}: {setup}");
                }
            }
            for private_name in ["RunnerFixture.Runtime", "KioRuntime", "KioOpaque"] {
                for method in host.methods() {
                    assert!(
                        method
                            .arg_types
                            .iter()
                            .chain(std::iter::once(&method.ret_type))
                            .chain(std::iter::once(&method.where_clause))
                            .all(|part| !part.contains(private_name)),
                        "{protocol:?} host model depends on private `{private_name}`: {method:?}"
                    );
                }
                assert!(
                    !driver.contains(private_name),
                    "{protocol:?} runner depends on private `{private_name}`:\n{driver}"
                );
            }
        }
    }

    #[test]
    fn rejects_removed_main_entry_option() {
        assert_eq!(run(&["--main-entry=function".to_owned()]), EXIT_USAGE);
    }

    #[test]
    fn canonical_exit_uses_the_void_result_without_a_concrete_tail() {
        let contract = RunnerProtocol::TestApiIo.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::Exit { .. }))
            .expect("exit binding");
        let method = haskell_canonical_method(
            binding,
            contract.host_types,
            &PublicOwners::new("Pkg", "testapi"),
        );
        assert_eq!(method.ret_type, "Data.Void.Void");

        let body = render_haskell_body(
            &CanonicalKind::Exit,
            binding,
            &mut PublicOwners::new("Pkg", "testapi"),
        );
        assert!(body.contains("exitWith"));
        assert!(!body.contains("pure"));
    }

    #[test]
    fn module_alias_driver_matches_exact_products_before_grouped_calls() {
        let contract = RunnerProtocol::ModuleAliasScopeCollision.contract();
        let driver = render_export_driver(
            &mut PublicOwners::new("Fixture", "testapi"),
            ExportDriver::ModuleAliasScopeCollision,
            "Fixture",
            contract.host_types,
        )
        .expect("module-alias driver");
        let mut owners = PublicOwners::new("Fixture", "testapi");
        let a_ret = format!("{}.Result", owners.export_view("testapi/a", "make"));
        let b_ret = format!("{}.Result", owners.export_view("testapi/b", "make"));

        assert!(driver.contains(&format!("\\({a_ret} a0 a1)")), "{driver}");
        assert!(
            driver.contains(&format!("\\({b_ret} b0 b1 b2)")),
            "{driver}"
        );
        assert!(driver.contains("pkg (a0, a1)"), "{driver}");
        assert!(driver.contains("pkg (b0, (b1, b2))"), "{driver}");
    }

    #[test]
    fn public_word_names_driver_constructs_and_projects_generic_nominals() {
        let contract = RunnerProtocol::PublicWordNames.contract();
        let driver = render_export_driver(
            &mut PublicOwners::new("Fixture", "word_api"),
            ExportDriver::PublicWordNames,
            "Fixture",
            contract.host_types,
        )
        .expect("public-word-names driver");
        let first_wrap = pkg_newtype_export(
            &mut PublicOwners::new("Fixture", "word_api"),
            "word_api/word_nodes",
            "_Word_box__",
            "mk",
        );
        let second_wrap = pkg_newtype_export(
            &mut PublicOwners::new("Fixture", "word_api"),
            "word_api/other_nodes",
            "_Word_box__",
            "mk",
        );
        let first_unwrap = pkg_newtype_export(
            &mut PublicOwners::new("Fixture", "word_api"),
            "word_api/word_nodes",
            "_Word_box__",
            "get",
        );
        let second_unwrap = pkg_newtype_export(
            &mut PublicOwners::new("Fixture", "word_api"),
            "word_api/other_nodes",
            "_Word_box__",
            "get",
        );
        for literal in [
            format!("firstBox <- {first_wrap} pkg (77 :: Data.Int.Int32)"),
            format!("secondBox <- {second_wrap} pkg (88 :: Data.Int.Int32)"),
            "pkg (firstBox, secondBox) >>= ".to_owned(),
            format!("{first_unwrap} pkg firstWord >>= print"),
            format!("{second_unwrap} pkg secondWord >>= print"),
        ] {
            assert!(driver.contains(&literal), "{driver}");
        }
    }

    fn coexisting_package<'a>(
        namespace: &'a str,
        dependency: &'a str,
        host_module: &'a str,
        host_types: &'a [ContractHostType],
    ) -> CoexistingPackage<'a> {
        CoexistingPackage {
            namespace,
            source_package: "greeter",
            dependency,
            host_module,
            host_types,
        }
    }

    #[test]
    fn coexist_driver_uses_owner_modules_and_distinct_contexts() {
        let types = contract_host_types(RunnerProtocol::Coexist);
        let src = coexist_driver_source(
            coexisting_package("Com.Acme.Alpha", "acme-local-alpha", "HostA", &types),
            coexisting_package("Com.Acme.Beta", "acme-local-beta", "HostB", &types),
        )
        .unwrap();
        assert!(
            src.main
                .contains("PkgA.create (HostA.KioRunnerHostTypes \"first\")")
        );
        assert!(
            src.main
                .contains("PkgB.create (HostB.KioRunnerHostTypes \"second\")")
        );
        assert_utf8_streams(&src.main);
        assert!(src.main.contains("Com.Acme.Alpha.Main as ApiA"));
        assert!(src.main.contains("Com.Acme.Beta.Main as ApiB"));
        assert!(
            src.host_a
                .contains("instance H.Types KioRunnerHostTypes where")
        );
        assert!(
            src.host_a
                .contains("type String KioRunnerHostTypes = Data.Text.Text")
        );
        assert!(src.host_a.contains("instance H.Host KioRunnerHostTypes IO"));
    }

    #[test]
    fn coexist_driver_disambiguates_standard_package_modules() {
        let types = contract_host_types(RunnerProtocol::Coexist);
        let src = coexist_driver_source(
            coexisting_package("Data.Text", "local-text-client", "HostA", &types),
            coexisting_package("Data.Text.Runtime", "local-text-runtime", "HostB", &types),
        )
        .unwrap();
        assert!(
            src.main
                .contains("import qualified \"text\" Data.Text as T")
        );
        assert!(
            src.main
                .contains("import qualified \"local-text-client\" Data.Text as PkgA")
        );
        assert!(
            src.main
                .contains("import qualified \"local-text-runtime\" Data.Text.Runtime as PkgB")
        );
    }

    #[test]
    fn coexist_driver_helper_modules_do_not_collide_with_package_modules() {
        let files = vec![(PathBuf::from("KioRunnerHostA.hs"), Vec::new())];
        let (host_a, host_b) = coexist_host_module_names(&files);
        assert_eq!(host_a, "KioRunnerHostA1");
        assert_eq!(host_b, "KioRunnerHostB");
        let types = contract_host_types(RunnerProtocol::Coexist);
        let src = coexist_driver_source(
            coexisting_package("KioRunnerHostA", "local-alpha", &host_a, &types),
            coexisting_package("PkgBeta", "local-beta", &host_b, &types),
        )
        .unwrap();
        assert!(
            src.main
                .contains("import qualified KioRunnerHostA1 as HostA")
        );
        assert!(src.host_a.contains("module KioRunnerHostA1"));
    }

    #[test]
    fn contract_host_types_reconstruct_exact_family_names_and_fixtures() {
        let host_types = contract_host_types(RunnerProtocol::HostGenericTypeRoundtrip);
        let box_type = host_types
            .iter()
            .find(|host_type| host_type.source_name == "Box")
            .expect("Box contract binding");
        assert_eq!(box_type.module_path, "testapi");
        assert_eq!(box_type.fixture, HostTypeFixture::Box);
        assert_eq!(box_type.param_kind_arities, vec![0]);
        assert_eq!(box_type.assoc.name, "Box");

        let (decls, equations) = render_runner_host_types(&host_types, "Pkg")
            .expect("contract Box declaration is renderable");
        assert!(decls.contains("newtype KioRunnerBox a = KioRunnerBox a"));
        assert!(equations.contains("type Box KioRunnerHostTypes = KioRunnerBox"));
    }

    #[test]
    fn selected_role_fixture_drives_the_distinct_i32_host_type() {
        let host_types = contract_host_types(RunnerProtocol::NewtypeVisibilityFacade);
        assert_eq!(host_types.len(), 1);
        assert_eq!(
            host_types[0].fixture,
            HostTypeFixture::SelectedRole(RoleFixture::I32)
        );

        let (decls, equations) = render_runner_host_types(&host_types, "Pkg")
            .expect("selected I32 declaration is renderable");
        let selected_type = haskell_selected_role_type("Pkg", "testapi", "I32");
        assert!(decls.contains(&format!("newtype {selected_type}")));
        assert!(equations.contains(&format!("= {selected_type}")));

        let selected = HostRoleRef::new("testapi", "I32", RoleFixture::I32);
        let ordinary = HostRoleRef::new("testapi", "Int", RoleFixture::I32);
        let exact_types = [
            HostTypeBinding::selected_role("testapi", "I32", RoleFixture::I32),
            HostTypeBinding::role("testapi", "Int", RoleFixture::I32),
        ];
        assert_eq!(
            haskell_role_ref_type(selected, &exact_types, "Pkg"),
            selected_type
        );
        assert_eq!(
            haskell_role_ref_type(ordinary, &exact_types, "Pkg"),
            "Data.Int.Int32"
        );
        let binding = HostFnBinding {
            module: "testapi/io",
            leaf: "print_i32",
            body: HostFnBodyKind::PrintI32 { value: selected },
        };
        assert_eq!(
            haskell_method(&binding, &exact_types, &PublicOwners::new("Pkg", "testapi")).arg_types,
            [haskell_selected_role_type("Pkg", "testapi", "I32")]
        );
    }

    #[test]
    fn selected_role_markers_preserve_each_exact_host_type_identity() {
        let host_types = contract_host_types(RunnerProtocol::HostTypeRoundtrip);
        let (decls, equations) = render_runner_host_types(&host_types, "Pkg")
            .expect("host-type roundtrip markers are renderable");
        let count = haskell_selected_role_type("Pkg", "testapi", "Count");
        let i32_ = haskell_selected_role_type("Pkg", "testapi", "I32");
        let string = haskell_selected_role_type("Pkg", "testapi", "String");

        assert_ne!(count, i32_);
        assert_ne!(i32_, string);
        for selected in [&count, &i32_, &string] {
            assert!(decls.contains(&format!("newtype {selected}")), "{decls}");
            assert!(equations.contains(&format!("= {selected}")), "{equations}");
        }
    }

    #[test]
    fn same_leaf_contract_types_keep_distinct_module_identity() {
        let host_types = contract_host_types(RunnerProtocol::SameLeafHostLiteralRoles);
        let shared: Vec<_> = host_types
            .iter()
            .filter(|host_type| host_type.source_name == "Shared")
            .collect();
        assert_eq!(shared.len(), 2);
        assert_ne!(shared[0].module_path, shared[1].module_path);
        let protocol = RunnerProtocol::SameLeafHostLiteralRoles;
        let owners = PublicOwners::new("Fixture", "same_leaf");
        let host = haskell_host_api_for_protocol(protocol, &owners);
        let driver = build_driver(
            &host,
            protocol,
            owners.namespace,
            owners.package,
            "same-leaf",
            &host_types,
        )
        .unwrap();
        assert!(driver.contains("instance Fixture.Host.Modules.Left.Types KioRunnerHostTypes where\n  type Shared KioRunnerHostTypes = Data.Int.Int64"));
        assert!(driver.contains("instance Fixture.Host.Modules.Right.Types KioRunnerHostTypes where\n  type Shared KioRunnerHostTypes = Data.Int.Int32"));
    }

    #[test]
    fn nominal_host_fn_signatures_use_their_exact_type_identity() {
        let token_binding = RunnerProtocol::HostTypeRoundtrip
            .contract()
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::MakeToken { .. }))
            .expect("make-token binding");
        let HostFnBodyKind::MakeToken { token, .. } = token_binding.body else {
            unreachable!()
        };
        let token_contract = RunnerProtocol::HostTypeRoundtrip.contract();
        assert_eq!(
            haskell_method(
                token_binding,
                token_contract.host_types,
                &PublicOwners::new("Pkg", "testapi")
            )
            .ret_type,
            haskell_assoc_ref(&PublicOwners::new("Pkg", "testapi"), token, &[])
        );

        let box_contract = RunnerProtocol::HostGenericTypeRoundtrip.contract();
        let box_binding = box_contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::BoxMake { .. }))
            .expect("box-make binding");
        let HostFnBodyKind::BoxMake { box_type } = box_binding.body else {
            unreachable!()
        };
        assert_eq!(
            haskell_method(
                box_binding,
                box_contract.host_types,
                &PublicOwners::new("Pkg", "testapi")
            )
            .ret_type,
            haskell_assoc_ref(&PublicOwners::new("Pkg", "testapi"), box_type, &["t"])
        );

        let array_contract = RunnerProtocol::TestApiArray.contract();
        let array_binding = array_contract
            .host_fns
            .iter()
            .find(|binding| {
                matches!(
                    binding.body,
                    HostFnBodyKind::Array {
                        operation: "make-empty",
                        ..
                    }
                )
            })
            .expect("array-make-empty binding");
        let HostFnBodyKind::Array { array, .. } = array_binding.body else {
            unreachable!()
        };
        assert_eq!(
            haskell_method(
                array_binding,
                array_contract.host_types,
                &PublicOwners::new("Pkg", "testapi")
            )
            .ret_type,
            haskell_assoc_ref(&PublicOwners::new("Pkg", "testapi"), array, &["t"])
        );

        let scalar_contract = RunnerProtocol::TestApiDynLoad.contract();
        let scalar_binding = scalar_contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::MakeScalar { .. }))
            .expect("make-scalar binding");
        let HostFnBodyKind::MakeScalar { scalar, .. } = scalar_binding.body else {
            unreachable!()
        };
        assert_eq!(
            haskell_method(
                scalar_binding,
                scalar_contract.host_types,
                &PublicOwners::new("Pkg", "testapi")
            )
            .ret_type,
            haskell_assoc_ref(&PublicOwners::new("Pkg", "testapi"), scalar, &[])
        );
    }

    #[test]
    fn host_functor_dictionary_roundtrip_preserves_the_nominal_value() {
        let contract = RunnerProtocol::HostFunctorDictRoundtrip.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| binding.body == HostFnBodyKind::RoundFunctor)
            .expect("round-functor contract binding");

        let body = render_haskell_body_for_binding(
            &mut PublicOwners::new("Pkg", "testapi"),
            binding,
            &CanonicalKind::Custom,
            "Pkg",
            contract.host_types,
        );

        assert_eq!(body, "\\arg0 -> pure arg0");
    }

    #[test]
    fn rank_n_protocol_sequences_the_public_type_application_stage() {
        let contract = RunnerProtocol::HostRanknRoundtrip.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::ApplyPoly { .. }))
            .expect("rank-N host binding");
        let method = haskell_method(
            binding,
            contract.host_types,
            &PublicOwners::new("Pkg", "testapi"),
        );
        assert_eq!(
            method.arg_types,
            ["(forall (t :: Data.Kind.Type). m (t -> m t))"]
        );
        let body = render_haskell_body_for_binding(
            &mut PublicOwners::new("Pkg", "testapi"),
            binding,
            &CanonicalKind::Custom,
            "Pkg",
            contract.host_types,
        );
        assert!(body.contains("arg0 @Data.Text.Text >>= \\__poly"), "{body}");
        assert!(body.contains("__poly (T.pack \"rank-n\\n\")"), "{body}");
    }

    #[test]
    fn loop_body_uses_the_emitted_callback_sum_patterns() {
        let binding = HostFnBinding {
            module: "testapi/iter",
            leaf: "loop",
            body: HostFnBodyKind::Loop,
        };
        let body = render_haskell_body(
            &CanonicalKind::Loop,
            &binding,
            &mut PublicOwners::new("Pkg", "testapi"),
        );
        assert!(body.contains("Pkg.Interface.Views.Host.Iter.Loop.Arg1'CallbackResult'First next"));
        assert!(
            body.contains("Pkg.Interface.Views.Host.Iter.Loop.Arg1'CallbackResult'Second result")
        );
        assert!(!body.contains("Left next"));
        assert!(!body.contains("Right result"));
    }

    #[test]
    fn array_pop_back_body_uses_the_emitted_return_sum_patterns() {
        let contract = RunnerProtocol::TestApiArray.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| binding.leaf == "array_pop_back")
            .expect("array pop protocol binding");
        let body = render_haskell_body(
            &CanonicalKind::Array(ArrayOp::PopBack),
            binding,
            &mut PublicOwners::new("Pkg", "testapi"),
        );
        assert!(body.contains("Pkg.Interface.Views.Host.Array.Array_pop_back.First (last xs)"));
        assert!(body.contains("Pkg.Interface.Views.Host.Array.Array_pop_back.Second ()"));
        assert!(!body.contains("Left (last xs)"));
        assert!(!body.contains("Right ()"));
    }
}
