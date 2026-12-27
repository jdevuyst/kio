//! `kio-test-runner-java` — pointed at a `kio build java` output
//! directory, compiles the emitted typed facade together with a
//! synthesized typed driver and reports the exit code.
//!
//! The Java package directory is relative to `src/main/java` for Maven
//! or the output root for `output source`. The corpus harness supplies
//! the Java namespace and Kio package name independently of emitted
//! source. The runner derives the handle from the Kio package name,
//! places `Driver.java` beside the copied package tree in a temporary
//! build directory and runs `javac` and `java`.
//!
//! The protocol is the sole semantic authority: it supplies the exact host
//! types and functions, their native fixtures and bodies, and the export
//! driver. The runner never reads the emitted interface to discover or
//! filter members. Its `StubHost` implements the protocol contract
//! method-for-method; if the emitted FFI drifts, `javac` fails. Shaped slots
//! are spelled through the documented generic semantic shells in `Shapes`
//! (see `specs/backends/java.md` § FFI surface), never by scraping emitted
//! source.
//!
//! Exits 0 on success, 1 on a `javac` / runtime error; the CLI tier is 2
//! per `specs/exit-codes.md`. A module call to host `exit(n)` propagates
//! `n` through the spawned JVM's exit code (clamped to 0..=125).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use kio_ci_scheduler as compiler_admission;

#[path = "../shared/artifact_identity.rs"]
mod artifact_identity;
#[path = "../shared/build_cache/mod.rs"]
mod build_cache;
#[path = "../shared/canonical.rs"]
mod canonical;
#[path = "../java/class_cache.rs"]
mod class_cache;
#[path = "../shared/compiler_failure.rs"]
mod compiler_failure;
#[path = "../shared/compiler_observer.rs"]
mod compiler_observer;
#[path = "../shared/host_api.rs"]
mod host_api;
#[path = "../shared/path_display.rs"]
mod path_display;
#[path = "../shared/protocol.rs"]
mod protocol;
#[path = "../shared/runner.rs"]
mod runner;
#[path = "../shared/runner_cache_env.rs"]
mod runner_cache_env;

use artifact_identity::{ArtifactIdentity, ArtifactIdentityArgs, source_package_type_name};
use canonical::{ArrayOp, CanonicalKind};
use compiler_observer::CompilerObserver;
use host_api::{AssocType, HostApi, TraitMethod};
use protocol::{
    ExportDriver, HostFnBinding, HostFnBodyKind, HostRoleRef, HostTypeBinding, HostTypeFixture,
    NUMERIC_LITERAL_SAMPLES, NumericLiteralExpected, ProtocolExecution, RoleFixture,
    RunnerProtocol, WIDE_CALLABLE_SLOT_COUNT,
};
use runner::{EXIT_RUNTIME_FAILURE, EXIT_USAGE, TestRunner};

const USAGE: &str = "\
Usage: kio-test-runner-java --package-name <name> [options] <output-dir>
       kio-test-runner-java --protocol coexist --package-name <first>
           --package-name <second> [options] <first-dir> <second-dir>

Compile and run the Java package emitted by `kio build java`.

Arguments:
  <output-dir>   Directory containing the generated Maven project
                 (sources under `src/main/java`) or the Java source
                 tree itself for `output source`. See `specs/backends/java.md`.

Environment:
  KIO_TEST_RUNNER_BUILD_CACHE_DIR
                 Optional directory for reusing compiled Java classes.
  KIO_TEST_RUNNER_BUILD_CACHE_SIZE
                 Optional per-cache size limit in bytes or K/M/G/T.
  KIO_TEST_RUNNER_CACHE_DISABLE
                 Set to 1 to compile directly on every invocation.
  KIO_TEST_RUNNER_JAVAC_SERIAL_GC
                 Set to 1 to use Serial GC for javac on HotSpot.
                 This leaves the runtime JVM unchanged.
  KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER
                 Optional internal debug executable placed outermost
                 around each actual `javac` compile. The value is one
                 opaque executable, not shell syntax.

Options:
  --package-name <name>
                 Kio source package name supplied by the corpus harness.
                 Repeat exactly twice for `--protocol coexist`.
  --artifact-namespace <namespace>
                 Effective namespace of the preceding package artifact.
  --protocol <name>
                 Host/Kio interaction protocol to run. Defaults to
                 `empty-main`, the exact empty-host contract. See the
                 runner README for the protocol catalogue.
  -h, --help     Show this help and exit.
";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    process::exit(run(&args));
}

fn run(args: &[String]) -> i32 {
    let mut positional: Vec<&str> = Vec::new();
    let mut protocol = RunnerProtocol::default();
    let mut protocol_seen = false;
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
                    Ok(protocol) => protocol,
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
                    Ok(protocol) => protocol,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return EXIT_USAGE;
                    }
                };
                protocol_seen = true;
            }
            s if s.starts_with("--") => {
                eprintln!("error: unknown option: {s}");
                return EXIT_USAGE;
            }
            s => positional.push(s),
        }
    }

    let coexist = matches!(
        protocol.contract().execution,
        ProtocolExecution::Invoke(ExportDriver::Coexist)
    );
    let expected_packages = if coexist { 2 } else { 1 };
    let identities = match identity_args.resolve("java", expected_packages) {
        Ok(identities) => identities,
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
    let compiler_observer = match CompilerObserver::from_env() {
        Ok(observer) => observer,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };

    let compiler = match class_cache::JavaCompiler::new(compiler_admission, compiler_observer) {
        Ok(compiler) => compiler,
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
                &compiler,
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

    JavaRunner {
        compiler,
        protocol,
        identity: identities.into_iter().next().unwrap(),
    }
    .run(dir, protocol)
}

/// The `coexist` protocol's two-artifact execution (`shared/protocol.rs`
/// § The coexist protocol): both package trees compile in one `javac`
/// invocation — the maximal-collision shape the namespace rule exists
/// for — and one driver hosts both behind independent implementations of each
/// artifact's exact generic host interface. Their `print` methods prefix the
/// package's namespace.
fn run_coexist(
    dir_a: &Path,
    identity_a: &ArtifactIdentity,
    dir_b: &Path,
    identity_b: &ArtifactIdentity,
    compiler: &class_cache::JavaCompiler,
) -> Result<i32, String> {
    let a = emitted_package(dir_a, identity_a)?;
    let b = emitted_package(dir_b, identity_b)?;
    if a.namespace == b.namespace {
        return Err(format!(
            "coexist requires two distinct package namespaces; both artifacts are `{}`",
            a.namespace
        ));
    }
    let build_dir = temp_dir("coexist")?;
    let mut java_files: Vec<PathBuf> = Vec::new();
    let mut input = compiler_admission::NativeCompileInput::from_lengths([]);
    copy_package_tree(&a, &build_dir, &mut java_files, &mut input)?;
    copy_package_tree(&b, &build_dir, &mut java_files, &mut input)?;
    let contract = RunnerProtocol::Coexist.contract();
    let root_arguments = java_root_binding_arguments(contract);
    let root_use = if root_arguments.is_empty() {
        String::new()
    } else {
        format!("<{}>", root_arguments.join(", "))
    };
    let mut driver = String::new();
    driver.push_str("public final class Driver {\n");
    driver.push_str(&render_coexist_host(
        "HostA",
        &a.namespace,
        &a.handle,
        "first: ",
        contract,
    ));
    driver.push_str(&render_coexist_host(
        "HostB",
        &b.namespace,
        &b.handle,
        "second: ",
        contract,
    ));
    driver.push_str("  public static void main(String[] args) {\n");
    driver.push_str(&format!(
        "    {ns_a}.{h_a}{root_use} pa = {ns_a}.{h_a}.create(new HostA());\n",
        ns_a = a.namespace,
        h_a = a.handle,
    ));
    driver.push_str(&format!(
        "    {ns_b}.{h_b}{root_use} pb = {ns_b}.{h_b}.create(new HostB());\n",
        ns_b = b.namespace,
        h_b = b.handle,
    ));
    // Both packages export the same `pair() -> (I32 & String)`. Reading the
    // generic product shell through both live package handles proves that
    // equal structural facades coexist without coupling artifact identity.
    let main = java_module_selector("main", false);
    driver.push_str(&format!(
        "    pa.greeter.{main}.main();\n    pb.greeter.{main}.main();\n    pa.greeter.{main}.main();\n    var qa = pa.greeter.{main}.pair();\n    System.out.println(\"first pair: \" + qa.left() + \" \" + qa.right());\n    var qb = pb.greeter.{main}.pair();\n    System.out.println(\"second pair: \" + qb.left() + \" \" + qb.right());\n    qa = pa.greeter.{main}.pair();\n    System.out.println(\"first pair: \" + qa.left() + \" \" + qa.right());\n  }}\n}}\n"
    ));
    input = input.with_bytes(driver.len() as u64);
    fs::write(build_dir.join("Driver.java"), driver)
        .map_err(|e| format!("writing Java driver in {}: {e}", build_dir.display()))?;
    java_files.push(PathBuf::from("Driver.java"));
    compile_and_run_driver(&build_dir, &mut java_files, compiler, input, &[])
}

fn render_coexist_host(
    class_name: &str,
    namespace: &str,
    handle: &str,
    prefix: &str,
    contract: protocol::ProtocolContract,
) -> String {
    assert_eq!(
        contract.execution,
        ProtocolExecution::Invoke(ExportDriver::Coexist),
        "the Java coexist host renderer accepts only the coexist contract"
    );
    let root_arguments = java_root_binding_arguments(contract);
    let root_use = if root_arguments.is_empty() {
        String::new()
    } else {
        format!("<{}>", root_arguments.join(", "))
    };
    let mut out = format!(
        "  static final class {class_name} implements {namespace}.{handle}Host{root_use} {{\n"
    );
    let owners = java_callable_owners(contract);
    let owner_names = java_owner_names(&owners, handle);
    let print = contract
        .host_fns
        .iter()
        .find(|binding| matches!(binding.body, HostFnBodyKind::Print { .. }))
        .unwrap_or_else(|| unreachable!("the coexist protocol has no print host function"));
    let method = java_method(print, contract.host_types);
    assert_eq!(method.arg_types.len(), 1, "coexist print has one argument");
    for owner in &owners {
        let (getter, ty) = &owner_names[owner];
        out.push_str(&format!("  @Override public {namespace}.{handle}Host.{ty}{root_use} {getter}() {{ return new {namespace}.{handle}Host.{ty}{root_use}() {{\n"));
        for binding in contract
            .host_types
            .iter()
            .filter(|binding| binding.module == owner.as_str())
        {
            out.push_str(&render_host_binding_adapters(binding));
        }
        if print.module == owner.as_str() {
            out.push_str(&format!(
                "  @Override public void {}({} p0) {{ System.out.print({prefix:?} + p0); }}\n",
                host_api::host_name_core(print.leaf),
                method.arg_types[0]
            ));
        }
        out.push_str("  }; }\n");
    }
    out.push_str("  }\n\n");
    out
}

/// Copy an emitted package's namespace tree into the build dir (javac
/// wants the source layout intact), appending each copied file's
/// build-dir-relative path to `java_files`.
fn copy_package_tree(
    artifact: &EmittedPackage,
    build_dir: &Path,
    java_files: &mut Vec<PathBuf>,
    input: &mut compiler_admission::NativeCompileInput,
) -> Result<(), String> {
    let ns_rel: PathBuf = artifact.namespace.split('.').collect();
    let dest_ns_dir = build_dir.join(&ns_rel);
    fs::create_dir_all(&dest_ns_dir)
        .map_err(|e| format!("creating {}: {e}", dest_ns_dir.display()))?;
    let mut copied = 0usize;
    for entry in fs::read_dir(&artifact.ns_dir)
        .map_err(|e| format!("reading {}: {e}", artifact.ns_dir.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().is_some_and(|x| x == "java") {
            let name = path.file_name().unwrap();
            let dest = dest_ns_dir.join(name);
            let bytes = fs::copy(&path, &dest)
                .map_err(|e| format!("copying {} into build dir: {e}", path.display()))?;
            *input = input.with_bytes(bytes);
            java_files.push(ns_rel.join(name));
            copied += 1;
        }
    }
    if copied == 0 {
        return Err(format!("no .java files in {}", artifact.ns_dir.display()));
    }
    Ok(())
}

/// `javac` the collected sources in `build_dir`, run `Driver`, and
/// return the process exit code. Shared by the one-artifact path and
/// the coexist path.
fn compile_and_run_driver(
    build_dir: &Path,
    java_files: &mut [PathBuf],
    compiler: &class_cache::JavaCompiler,
    input: compiler_admission::NativeCompileInput,
    java_args: &[&str],
) -> Result<i32, String> {
    java_files.sort();
    compiler.prepare_classes(build_dir, java_files, input)?;
    let mut child = java_command()
        .args(java_args)
        .arg("-cp")
        .arg(build_dir)
        .arg("Driver")
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("spawning java: {e}"))?;
    let status = child.wait().map_err(|e| format!("waiting for java: {e}"))?;
    let _ = fs::remove_dir_all(build_dir);
    Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
}

fn compile_classes(
    build_dir: &Path,
    java_files: &[PathBuf],
    observer: &CompilerObserver,
    compiler_admission: &compiler_admission::CompilerAdmission,
    input: compiler_admission::NativeCompileInput,
    vm_args: &[&str],
) -> Result<(), String> {
    let mut compile = javac_compile_command(observer, vm_args);
    for f in java_files {
        compile.arg(f);
    }
    compile.current_dir(build_dir);
    let admitted = compiler_admission
        .acquire_native_for(&mut compile, input)
        .map_err(|e| format!("acquiring compiler admission: {e}"))?;
    let compile = admitted
        .output()
        .map_err(|e| format!("spawning {}: {e}", javac_command()))?;
    if !compile.status.success() {
        return Err(format!(
            "javac failed in {}: {}",
            build_dir.display(),
            compiler_failure::describe(&compile)
        ));
    }
    Ok(())
}

fn javac_compile_command(compiler_observer: &CompilerObserver, vm_args: &[&str]) -> Command {
    let mut cmd = compiler_observer.command(std::ffi::OsStr::new(javac_command()), None);
    cmd.args(vm_args);
    cmd
}

struct JavaRunner {
    compiler: class_cache::JavaCompiler,
    protocol: RunnerProtocol,
    identity: ArtifactIdentity,
}

impl TestRunner for JavaRunner {
    fn host_api(&self) -> HostApi {
        java_host_api_for_protocol(self.protocol)
    }

    fn execute_artifact(
        &self,
        output_dir: &Path,
        host_api: &HostApi,
        protocol: RunnerProtocol,
    ) -> Result<i32, String> {
        let artifact = emitted_package(output_dir, &self.identity)?;
        let build_dir = temp_dir("build")?;
        let mut java_files: Vec<PathBuf> = Vec::new();
        let mut input = compiler_admission::NativeCompileInput::from_lengths([]);
        copy_package_tree(&artifact, &build_dir, &mut java_files, &mut input)?;
        let driver = build_driver_source(host_api, protocol, &artifact);
        input = input.with_bytes(driver.len() as u64);
        fs::write(build_dir.join("Driver.java"), driver)
            .map_err(|e| format!("writing Java driver in {}: {e}", build_dir.display()))?;
        java_files.push(PathBuf::from("Driver.java"));
        let java_args = if protocol == RunnerProtocol::FacadeSelectorCollisions {
            &["-Duser.language=tr", "-Duser.country=TR"][..]
        } else {
            &[]
        };
        compile_and_run_driver(
            &build_dir,
            &mut java_files,
            &self.compiler,
            input,
            java_args,
        )
    }
}

/// The exact emitted package location derived from the independently
/// supplied artifact identity.
struct EmittedPackage {
    namespace: String,
    handle: String,
    ns_dir: PathBuf,
}

fn handle_name(package: &str) -> String {
    let mut name = source_package_type_name(package);
    if name.eq_ignore_ascii_case("Shapes")
        || name.eq_ignore_ascii_case("KioRuntime")
        || artifact_identity::windows_device_stem(&name)
    {
        name.push_str("Package");
    }
    name.truncate(255 - "Host.class".len());
    name
}

fn emitted_package(dir: &Path, identity: &ArtifactIdentity) -> Result<EmittedPackage, String> {
    let handle = handle_name(&identity.package_name);
    let ns_rel: PathBuf = identity.namespace.split('.').collect();
    let ns_dir = if dir.join("pom.xml").is_file() {
        dir.join("src/main/java").join(ns_rel)
    } else {
        dir.join(ns_rel)
    };
    let handle_file = ns_dir.join(format!("{handle}.java"));
    let host_iface = ns_dir.join(format!("{handle}Host.java"));
    if !handle_file.is_file() || !host_iface.is_file() {
        return Err(format!(
            "expected Java facade pair `{}` and `{}` for artifact namespace `{}`",
            handle_file.display(),
            host_iface.display(),
            identity.namespace
        ));
    }
    Ok(EmittedPackage {
        namespace: identity.namespace.clone(),
        handle,
        ns_dir,
    })
}

// =========================================================================
// Host API construction (Java-typed).
// =========================================================================

/// The runner-selected boxed Java binding for one role declaration. Java
/// generics cannot carry primitives, so even canonical fixtures use their
/// reference counterparts at the public facade.
fn java_role_type(role: RoleFixture) -> &'static str {
    match role {
        RoleFixture::I8 => "Byte",
        RoleFixture::I16 => "Short",
        RoleFixture::I32 => "Integer",
        RoleFixture::I64 => "Long",
        RoleFixture::U8 => "Short",
        RoleFixture::U16 => "Integer",
        RoleFixture::U32 => "Long",
        RoleFixture::I128 | RoleFixture::U64 | RoleFixture::U128 => "java.math.BigInteger",
        RoleFixture::F32 => "Float",
        RoleFixture::F64 => "Double",
        RoleFixture::Bool => "Boolean",
        RoleFixture::String => "String",
    }
}

fn java_selected_role_type(binding: &HostTypeBinding) -> String {
    format!(
        "KioSelected_{}",
        java_host_type_identity(binding.module, binding.leaf)
    )
}

fn java_role_ref_type(role: HostRoleRef, host_types: &[HostTypeBinding]) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::Role(role) => java_role_type(role).to_owned(),
        HostTypeFixture::SelectedRole(_) => java_selected_role_type(binding),
        other => unreachable!("role reference resolved to non-role fixture {other:?}"),
    }
}

fn java_host_type_identity(module: &str, leaf: &str) -> String {
    fn encode(source: &str) -> String {
        let source = source
            .split('/')
            .map(host_api::host_name_core)
            .collect::<Vec<_>>()
            .join("/");
        let mut encoded = String::with_capacity(source.len());
        for byte in source.bytes() {
            match byte {
                b'_' => encoded.push_str("_u"),
                b'/' => encoded.push_str("_s"),
                _ => encoded.push(char::from(byte)),
            }
        }
        encoded
    }
    format!("{}__{}", encode(module), encode(leaf))
}

// Fixed protocol members have no competing source siblings. The
// independent Java clients exercise collisions and recorded allocations.
fn java_module_selector(source: &str, root: bool) -> String {
    let name = host_api::host_name_core(source);
    if root && name == "java" {
        return "java_".to_owned();
    }
    if JAVA_KEYWORDS.contains(&name.as_str()) {
        format!("{name}_")
    } else {
        name
    }
}

const JAVA_KEYWORDS: &[&str] = &[
    "_",
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
];
/// The fixed typed fixture declarations use these source-owned paths. The
/// collision protocols spell their competing entries in the individual driver.
fn java_nominal_type(module: &str, leaf: &str, role: &str) -> String {
    let mut path = vec!["Shapes".to_owned()];
    for segment in module.split('/') {
        let mut holder = java_owner_type(segment);
        while path.iter().any(|owner| owner.eq_ignore_ascii_case(&holder)) {
            holder.push('_');
        }
        path.push(holder);
    }
    let mut ty = host_api::host_name_core(leaf);
    while path.iter().any(|owner| owner.eq_ignore_ascii_case(&ty)) {
        ty.push('_');
    }
    let storage = if role == "Host" {
        java_storage_leaf(
            path.iter()
                .map(String::as_str)
                .chain(std::iter::once(ty.as_str())),
        )
        .len()
            + 1
    } else {
        0
    };
    let prefix = path.join("$").len() + "$.class".len() + storage;
    let budget = 255usize.saturating_sub(prefix);
    ty.truncate(budget);
    if ty.is_empty() {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in format!("{role}:{module}/{leaf}").bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        return format!("Shapes.KioNominal_{role}_H{hash:016x}");
    }
    path.push(ty);
    path.join(".")
}

fn java_host_marker(binding: &HostTypeBinding) -> String {
    java_nominal_type(binding.module, binding.leaf, "Host")
}

fn java_host_application(binding: &HostTypeBinding, argument: &str) -> String {
    format!("Shapes.Apply1<{}, {argument}>", java_host_marker(binding))
}

fn java_storage_leaf<'a>(ancestors: impl Iterator<Item = &'a str> + Clone) -> String {
    let used = |name: &str| {
        ancestors
            .clone()
            .any(|part| part.eq_ignore_ascii_case(name))
    };
    if !used("Storage") {
        return "Storage".to_owned();
    }
    let mut helper = "KioStorage".to_owned();
    while used(&helper) {
        helper.push('_')
    }
    helper
}

fn java_host_storage(binding: &HostTypeBinding) -> String {
    let nominal = java_host_marker(binding);
    let helper = java_storage_leaf(nominal.split('.'));
    format!("{nominal}.{helper}")
}

fn java_nullary_host_selection(binding: &HostTypeBinding) -> String {
    assert_eq!(
        binding.type_arity, 0,
        "a Java package-root selection must be nullary"
    );
    match binding.fixture {
        HostTypeFixture::Role(role) => java_role_type(role).to_owned(),
        HostTypeFixture::SelectedRole(_) => java_selected_role_type(binding),
        HostTypeFixture::Token => "TokenValue".to_owned(),
        HostTypeFixture::Scalar => "java.util.Map<String, Object>".to_owned(),
        HostTypeFixture::Array | HostTypeFixture::Box => {
            unreachable!("a parameterized Java fixture cannot be a nullary root selection")
        }
    }
}

fn java_host_binding(
    identity: protocol::HostTypeIdentity,
    host_types: &[HostTypeBinding],
) -> &HostTypeBinding {
    let mut matches = host_types
        .iter()
        .filter(|binding| binding.module == identity.module && binding.leaf == identity.leaf);
    let binding = matches.next().unwrap_or_else(|| {
        unreachable!(
            "Java protocol references undeclared host type `{}/{}`",
            identity.module, identity.leaf
        )
    });
    assert!(
        matches.next().is_none(),
        "Java protocol host type `{}/{}` resolves more than once",
        identity.module,
        identity.leaf
    );
    binding
}

fn java_host_ref_type(
    identity: protocol::HostTypeIdentity,
    host_types: &[HostTypeBinding],
) -> String {
    java_nullary_host_selection(java_host_binding(identity, host_types))
}

fn java_newtype_type(
    module: &str,
    leaf: &str,
    host_types: &[HostTypeBinding],
    declaration_arguments: &[&str],
) -> String {
    let mut arguments = host_types
        .iter()
        .filter(|binding| binding.type_arity == 0)
        .collect::<Vec<_>>();
    arguments.sort_by_key(|binding| (binding.module, binding.leaf));
    let roots = arguments
        .into_iter()
        .map(java_nullary_host_selection)
        .collect::<Vec<_>>();
    let carrier = java_nominal_type(module, leaf, "Newtype");
    if declaration_arguments.is_empty() {
        if roots.is_empty() {
            carrier
        } else {
            format!("{carrier}<{}>", roots.join(", "))
        }
    } else {
        let marker = java_newtype_constructor_marker(module, leaf, host_types);
        declaration_arguments
            .iter()
            .fold(marker, |index, argument| {
                format!("Shapes.Apply1<{index}, {argument}>")
            })
    }
}

fn java_newtype_constructor(module: &str, leaf: &str, host_types: &[HostTypeBinding]) -> String {
    let carrier = java_nominal_type(module, leaf, "Newtype");
    if host_types.iter().any(|binding| binding.type_arity == 0) {
        format!("new {carrier}<>")
    } else {
        format!("new {carrier}")
    }
}

fn java_newtype_constructor_marker(
    module: &str,
    leaf: &str,
    host_types: &[HostTypeBinding],
) -> String {
    let marker = java_nominal_type(module, leaf, "Newtype");
    let mut roots = host_types
        .iter()
        .filter(|binding| binding.type_arity == 0)
        .collect::<Vec<_>>();
    roots.sort_by_key(|binding| (binding.module, binding.leaf));
    let roots = roots
        .into_iter()
        .map(java_nullary_host_selection)
        .collect::<Vec<_>>();
    if roots.is_empty() {
        marker
    } else {
        format!("{marker}<{}>", roots.join(", "))
    }
}

fn java_structural_type(kind: &str, types: &[&str]) -> String {
    assert!(
        types.len() >= 2,
        "a structural {kind} needs at least two members"
    );
    let mut result = types[types.len() - 1].to_owned();
    for member in types[..types.len() - 1].iter().rev() {
        result = format!("Shapes.{kind}<{member}, {result}>");
    }
    result
}

fn java_product_value(values: &[String]) -> String {
    assert!(values.len() >= 2);
    let mut value = values.last().expect("nonempty product").clone();
    for left in values[..values.len() - 1].iter().rev() {
        value = format!("new Shapes.Product<>({left}, {value})");
    }
    value
}

fn java_product_field(value: &str, index: usize, arity: usize) -> String {
    assert!(arity >= 2 && index < arity);
    if index == arity - 1 {
        format!("{value}{}", ".right()".repeat(index))
    } else {
        format!("{value}{}.left()", ".right()".repeat(index))
    }
}

fn java_staged_product_values(arity: usize) -> String {
    assert!(arity >= 2);
    let mut source = format!("    Integer callbackArg{} = {};\n", arity - 1, arity - 1);
    for index in (0..arity - 1).rev() {
        source.push_str(&format!(
            "    var callbackArg{index} = new Shapes.Product<>({index}, callbackArg{});\n",
            index + 1
        ));
    }
    source
}

fn java_sum_value(arity: usize, arm: usize, value: &str) -> String {
    assert!(arity >= 2 && arm < arity);
    let mut result = if arm == arity - 1 {
        value.to_owned()
    } else {
        format!("new Shapes.Left<>({value})")
    };
    for _ in 0..arm {
        result = format!("new Shapes.Right<>({result})");
    }
    result
}

fn java_sum_payload_match(value: &str, arity: usize) -> String {
    assert!(arity >= 2);
    if arity == 2 {
        format!(
            "switch ({value}) {{ case Shapes.Left(var item) -> item.toString(); case Shapes.Right(var item) -> item; }}"
        )
    } else {
        let tail = format!("tail{arity}");
        format!(
            "switch ({value}) {{ case Shapes.Left(var item{arity}) -> item{arity}.toString(); case Shapes.Right(var {tail}) -> {}; }}",
            java_sum_payload_match(&tail, arity - 1)
        )
    }
}

fn java_product_type(types: &[&str]) -> String {
    java_structural_type("Product", types)
}

fn java_sum_type(types: &[&str]) -> String {
    java_structural_type("Sum", types)
}

fn java_function_type(params: &[&str], ret: &str) -> String {
    params.iter().rev().fold(ret.to_owned(), |result, param| {
        format!("Shapes.Fn1<{param}, {result}>")
    })
}

const DIRECT_SUM_CALLBACK: &str = "Shapes.Callbacks.Callback";

fn java_apply_poly_type(binding: &HostFnBinding) -> String {
    assert_eq!(
        (binding.module, binding.leaf),
        ("testapi/arith", "apply_poly"),
        "the Java rank-N API oracle names its exact protocol site"
    );
    "Shapes.Callbacks.ApplyPolyF".to_owned()
}

fn java_returned_forall_type(binding: &HostFnBinding) -> String {
    assert_eq!(
        (binding.module, binding.leaf),
        ("testapi/main", "produce"),
        "the Java returned-forall oracle names its exact protocol site"
    );
    "Shapes.Callbacks.ProduceResult<Shapes.Unit>".to_owned()
}

/// The protocol's exact [`HostApi`], rendered for Java. Member identity,
/// native fixtures, and the function inventory all come from
/// [`RunnerProtocol::contract`].
fn java_host_api_for_protocol(protocol: RunnerProtocol) -> HostApi {
    let contract = protocol.contract();
    host_api::project_host_api(
        contract,
        |binding| AssocType {
            name: binding.leaf.to_owned(),
            boundary_name: None,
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
        |binding| java_method(binding, contract.host_types),
    )
}

fn java_method(binding: &HostFnBinding, host_types: &[HostTypeBinding]) -> TraitMethod {
    let member = java_module_selector(binding.leaf, false);
    let method = |args: Vec<String>, ret: &str| TraitMethod {
        name: member.clone(),
        type_params: Vec::new(),
        arg_types: args,
        ret_type: ret.to_owned(),
        where_clause: String::new(),
    };
    let role = |role: HostRoleRef| java_role_ref_type(role, host_types);
    match binding.body {
        HostFnBodyKind::DirectSumForallEcho { number } => {
            let value = format!(
                "Shapes.Sum<{}, {DIRECT_SUM_CALLBACK}>",
                java_function_type(&["Shapes.Unit"], &role(number))
            );
            method(vec![value.clone()], &value)
        }
        HostFnBodyKind::CallStep { i32, string, bool_ } => {
            let i32 = role(i32);
            let string = role(string);
            let bool_ = role(bool_);
            method(
                vec![
                    java_function_type(&[&java_product_type(&[&i32, &string, &bool_])], &i32),
                    i32.clone(),
                ],
                &i32,
            )
        }
        HostFnBodyKind::MakePairCallback { i32, string } => {
            let i32 = role(i32);
            let string = role(string);
            let product = java_product_type(&[&i32, &string]);
            method(
                vec![java_function_type(&[&i32], &product), i32.clone()],
                &i32,
            )
        }
        HostFnBodyKind::MakeStep { i32 } => {
            let i32 = role(i32);
            method(vec![i32.clone()], &java_function_type(&[&i32], &i32))
        }
        HostFnBodyKind::BoxMake { box_type } => {
            let carrier =
                java_host_application(java_host_binding(box_type, host_types), "KioCallType_0");
            TraitMethod {
                name: member,
                type_params: vec!["KioCallType_0".to_owned()],
                arg_types: vec!["KioCallType_0".to_owned()],
                ret_type: carrier,
                where_clause: String::new(),
            }
        }
        HostFnBodyKind::ChooseRight { i32 } => {
            let value = format!("Shapes.Apply1<F, Shapes.Product<{0}, {0}>>", role(i32));
            TraitMethod {
                name: member,
                type_params: vec!["F".to_owned()],
                arg_types: vec![value.clone(); 2],
                ret_type: value,
                where_clause: String::new(),
            }
        }
        HostFnBodyKind::BoxGet { box_type } => {
            let carrier =
                java_host_application(java_host_binding(box_type, host_types), "KioCallType_0");
            TraitMethod {
                name: member,
                type_params: vec!["KioCallType_0".to_owned()],
                arg_types: vec![carrier],
                ret_type: "KioCallType_0".to_owned(),
                where_clause: String::new(),
            }
        }
        HostFnBodyKind::ApplyPoly { string } => {
            let string = role(string);
            method(vec![java_apply_poly_type(binding)], &string)
        }
        HostFnBodyKind::MakeToken { value_i32, token } => {
            let token = java_host_ref_type(token, host_types);
            method(vec![role(value_i32)], &token)
        }
        HostFnBodyKind::TokenValue { token, value_i32 } => {
            let value_i32 = role(value_i32);
            method(vec![java_host_ref_type(token, host_types)], &value_i32)
        }
        HostFnBodyKind::RoundFunctor | HostFnBodyKind::RoundMonad => {
            let name = match binding.body {
                HostFnBodyKind::RoundFunctor => "Functor",
                HostFnBodyKind::RoundMonad => "Monad",
                _ => unreachable!(),
            };
            let box_constructor =
                java_newtype_constructor_marker("testapi/types", "Box", host_types);
            let dictionary =
                java_newtype_type("testapi/types", name, host_types, &[&box_constructor]);
            method(vec![dictionary.clone()], &dictionary)
        }
        HostFnBodyKind::RoundPicker => {
            let picker = java_newtype_type("testapi/types", "Pick_first", host_types, &[]);
            method(vec![picker.clone()], &picker)
        }
        HostFnBodyKind::RoundPolyThunk => {
            let thunk = java_newtype_type("testapi/types", "Poly_thunk", host_types, &[]);
            method(vec![thunk.clone()], &thunk)
        }
        HostFnBodyKind::RoundPolyUnitSlot => {
            let slot =
                java_newtype_type("testapi/types", "Unit_slot", host_types, &["Shapes.Unit"]);
            method(vec![slot.clone()], &slot)
        }
        HostFnBodyKind::NestedCurriedRoundtrip { string } => {
            let string = role(string);
            let inner = java_function_type(&[&string], &string);
            let callback = java_function_type(&[&string], &inner);
            method(vec![callback.clone()], &callback)
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { text } => {
            let text = role(text);
            let callback = java_function_type(&["Shapes.Unit"], &text);
            method(vec![callback], &text)
        }
        HostFnBodyKind::ReturnedForallUnit => {
            method(Vec::new(), &java_returned_forall_type(binding))
        }
        HostFnBodyKind::ForallStageEffects => {
            method(Vec::new(), &java_returned_forall_type(binding))
        }
        HostFnBodyKind::SupplyPacked => method(
            Vec::new(),
            &java_newtype_type("testapi/types", "Packed", host_types, &[]),
        ),
        HostFnBodyKind::ObservePacked { i32 } => method(
            vec![java_newtype_type(
                "testapi/types",
                "Packed",
                host_types,
                &[],
            )],
            &role(i32),
        ),
        HostFnBodyKind::TraceUnit { .. } => method(Vec::new(), "()"),
        HostFnBodyKind::StagedUnitCall => method(vec!["Object".to_owned()], "()"),
        HostFnBodyKind::StagedSecond { string } => {
            let string = role(string);
            method(vec![string.clone(), string.clone()], &string)
        }
        HostFnBodyKind::MakePairStructural { i32, string } => {
            let i32 = role(i32);
            let string = role(string);
            method(
                vec![i32.clone(), string.clone()],
                &java_product_type(&[&i32, &string]),
            )
        }
        HostFnBodyKind::ProducePair { i32, string } => {
            method(Vec::new(), &java_product_type(&[&role(i32), &role(string)]))
        }
        HostFnBodyKind::SumToString { string, i32 } => {
            let string = role(string);
            let i32 = role(i32);
            method(vec![java_sum_type(&[&i32, &string])], &string)
        }
        HostFnBodyKind::UnreachableI32Print { i32 } => method(vec![role(i32)], "()"),
        _ => java_canonical_method(binding, host_types),
    }
}

/// Build one canonical host fn's Java-typed [`TraitMethod`].
fn java_canonical_method(binding: &HostFnBinding, host_types: &[HostTypeBinding]) -> TraitMethod {
    let m = |args: Vec<String>, ret: String| TraitMethod {
        name: java_module_selector(binding.leaf, false),
        type_params: Vec::new(),
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let role = |role: HostRoleRef| java_role_ref_type(role, host_types);
    match binding.body {
        HostFnBodyKind::Print { string } | HostFnBodyKind::Eprint { string } => {
            m(vec![role(string)], "()".to_owned())
        }
        HostFnBodyKind::PrintI32 { value } | HostFnBodyKind::InstanceMark { value } => {
            m(vec![role(value)], "()".to_owned())
        }
        HostFnBodyKind::Exit { status_i32 } => m(vec![role(status_i32)], "Void".to_owned()),
        HostFnBodyKind::NumericToString { value, string } => m(vec![role(value)], role(string)),
        HostFnBodyKind::BoolToString { bool_, string } => m(vec![role(bool_)], role(string)),
        HostFnBodyKind::StringConcat { string } => {
            let string = role(string);
            m(vec![string.clone(), string.clone()], string)
        }
        HostFnBodyKind::StringEq { string, bool_ } => {
            let string = role(string);
            m(vec![string.clone(), string], role(bool_))
        }
        HostFnBodyKind::StringLen { string, index } => m(vec![role(string)], role(index)),
        HostFnBodyKind::StringSlice { string, index } => {
            let index = role(index);
            m(vec![role(string), index.clone(), index], role(string))
        }
        HostFnBodyKind::StringCodeAt { string, index } => {
            let index = role(index);
            m(
                vec![role(string), index.clone()],
                java_sum_type(&[&index, "Shapes.Unit"]),
            )
        }
        HostFnBodyKind::StringToInt { string, int } => {
            let int = role(int);
            m(vec![role(string)], java_sum_type(&[&int, "Shapes.Unit"]))
        }
        HostFnBodyKind::ReadAsciiLine { string } => {
            let string = role(string);
            m(vec![], java_sum_type(&[&string, "Shapes.Unit"]))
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
            name: java_module_selector(binding.leaf, false),
            type_params: vec!["s".to_owned(), "r".to_owned()],
            arg_types: vec![
                java_function_type(&["s"], &java_sum_type(&["s", "r"])),
                "s".to_owned(),
            ],
            ret_type: "r".to_owned(),
            where_clause: format!("__cbret={}", java_sum_type(&["s", "r"])),
        },
        HostFnBodyKind::LoopReentry => TraitMethod {
            name: java_module_selector(binding.leaf, false),
            type_params: vec!["s".to_owned(), "r".to_owned()],
            arg_types: vec![
                java_function_type(
                    &[&java_product_type(&[&java_function_type(&["s"], "r"), "s"])],
                    &java_sum_type(&["s", "r"]),
                ),
                "s".to_owned(),
            ],
            ret_type: "r".to_owned(),
            where_clause: String::new(),
        },
        HostFnBodyKind::Array {
            operation,
            array,
            index,
        } => java_array_method(binding.leaf, operation, array, index, host_types),
        HostFnBodyKind::MakeScalar { string, scalar } => {
            let string = role(string);
            m(
                vec![string.clone(), string],
                java_host_ref_type(scalar, host_types),
            )
        }
        HostFnBodyKind::ScalarOf { value, scalar } => {
            m(vec![role(value)], java_host_ref_type(scalar, host_types))
        }
        HostFnBodyKind::ScalarAs { value, scalar } => {
            let fixture = value.fixture;
            let value = role(value);
            let ret = match fixture {
                RoleFixture::I32 | RoleFixture::String | RoleFixture::Bool | RoleFixture::F64 => {
                    java_sum_type(&["Shapes.Unit", &value])
                }
                other => unreachable!("unknown protocol scalar projection fixture `{other:?}`"),
            };
            m(vec![java_host_ref_type(scalar, host_types)], ret)
        }
        HostFnBodyKind::ScalarIsTrue { scalar, bool_ } => {
            m(vec![java_host_ref_type(scalar, host_types)], role(bool_))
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
                "bespoke Java host body `{}` reached canonical signature rendering",
                binding.leaf
            )
        }
    }
}

/// One `array_*` host fn's Java-typed method. The array slots use the exact
/// declaration-owned `Apply1<Shapes.Module.Type, T>` index and retain the
/// element as a method type parameter; only the adapter's private body side
/// is `Object`.
fn java_array_method(
    leaf: &str,
    operation: &str,
    array: protocol::HostTypeIdentity,
    index: Option<HostRoleRef>,
    host_types: &[HostTypeBinding],
) -> TraitMethod {
    let m = |args: Vec<String>, ret: String| TraitMethod {
        name: java_module_selector(leaf, false),
        type_params: vec!["KioCallType_0".to_owned()],
        arg_types: args,
        ret_type: ret,
        where_clause: String::new(),
    };
    let arr = java_host_application(java_host_binding(array, host_types), "KioCallType_0");
    let index = index
        .map(|role| java_role_ref_type(role, host_types).to_owned())
        .unwrap_or_else(|| "Integer".to_owned());
    let element = "KioCallType_0".to_owned();
    let unit = "Shapes.Unit".to_owned();
    match operation {
        "make-empty" => m(vec![], arr),
        "make-filled" => m(vec![index, element], arr),
        "len" => m(vec![arr], index),
        "get" => m(vec![arr, index], element),
        "set" => m(vec![arr, index, element], "()".to_owned()),
        "push" => m(vec![arr, element], "()".to_owned()),
        "pop-back" => m(vec![arr], java_sum_type(&[&element, &unit])),
        "swap" => m(vec![arr, index.clone(), index], "()".to_owned()),
        "clear" => m(vec![arr], "()".to_owned()),
        "clone" => m(vec![arr.clone()], arr),
        other => unreachable!("unknown protocol array operation `{other}`"),
    }
}

// =========================================================================
// Driver synthesis.
// =========================================================================

/// Build the Java `Driver.java`: a `StubHost` implementing the emitted
/// `<Handle>Host` interface (each method a canonical body) plus a `main`
/// that instantiates the package and runs the protocol.
fn build_driver_source(
    host: &HostApi,
    protocol: RunnerProtocol,
    artifact: &EmittedPackage,
) -> String {
    let contract = protocol.contract();
    if contract.execution == ProtocolExecution::CompileOnly {
        return "public final class Driver {\n  public static void main(String[] args) {}\n}\n"
            .to_owned();
    }
    let ns = &artifact.namespace;
    let handle = &artifact.handle;
    let root_arguments = java_root_binding_arguments(contract);
    let root_use = if root_arguments.is_empty() {
        String::new()
    } else {
        format!("<{}>", root_arguments.join(", "))
    };
    let mut out = String::new();
    out.push_str("// Generated by kio-test-runner-java - do not edit by hand.\n");
    out.push_str(&format!("import static {ns}.{handle}.create;\n"));
    out.push_str(&format!("import {ns}.{handle}Host;\n"));
    out.push_str(&format!("import {ns}.Shapes;\n\n"));

    let needs_stdin = host
        .methods()
        .zip(contract.host_fns)
        .any(|(_, binding)| matches!(binding.body, HostFnBodyKind::ReadAsciiLine { .. }));
    let needs_float = contract.host_fns.iter().any(|binding| {
        matches!(
            binding.body,
            HostFnBodyKind::NumericToString {
                value: HostRoleRef {
                    fixture: RoleFixture::F32 | RoleFixture::F64,
                    ..
                },
                ..
            }
        )
    });
    let needs_wrap = contract.host_fns.iter().any(|binding| {
        matches!(
            binding.body,
            HostFnBodyKind::Arithmetic {
                number: HostRoleRef {
                    fixture: RoleFixture::I128 | RoleFixture::U128 | RoleFixture::U64,
                    ..
                },
                ..
            }
        )
    });
    let needs_returned_forall = contract
        .host_fns
        .iter()
        .any(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit));

    out.push_str("record TokenValue(int value) {}\n");
    for binding in contract.host_types {
        if let HostTypeFixture::SelectedRole(role) = binding.fixture {
            out.push_str(&format!(
                "record {}({} value) {{}}\n",
                java_selected_role_type(binding),
                java_role_type(role)
            ));
        }
    }
    for binding in contract.host_types {
        match binding.fixture {
            HostTypeFixture::Array => {
                out.push_str("record KioRunnerArray<T>(java.util.ArrayList<T> value) {}\n")
            }
            HostTypeFixture::Box => out.push_str("record KioRunnerBox<T>(T value) {}\n"),
            _ => {}
        }
    }
    out.push('\n');
    out.push_str(&format!(
        "final class StubHost implements {handle}Host{root_use} {{\n"
    ));
    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str("  String exchangeLabel = \"first\";\n");
    }
    if needs_returned_forall {
        out.push_str("  boolean returnedForallProduced;\n\n");
    }
    if protocol == RunnerProtocol::HostExistentialRoundtrip {
        let packed = java_newtype_type("testapi/types", "Packed", contract.host_types, &[]);
        out.push_str(&format!(
            "  java.util.function.Function<{packed}, Integer> observePacked;\n  int observations;\n  int supplies;\n  int reads;\n"
        ));
    }
    let owners = java_callable_owners(contract);
    let owner_names = java_owner_names(&owners, handle);
    for owner in &owners {
        let (getter, ty) = &owner_names[owner];
        out.push_str(&format!("  @Override public {handle}Host.{ty}{root_use} {getter}() {{\n    return new {handle}Host.{ty}{root_use}() {{\n"));
        for binding in contract
            .host_types
            .iter()
            .filter(|binding| binding.module == owner.as_str())
        {
            out.push_str(&render_host_binding_adapters(binding));
        }
        for (method, binding) in host
            .methods()
            .zip(contract.host_fns)
            .filter(|(_, binding)| binding.module == owner.as_str())
        {
            let kind = canonical_kind(binding.body);
            out.push_str(&render_method(method, &kind, binding, contract.host_types));
        }
        out.push_str("    };\n  }\n");
    }
    out.push_str("}\n\n");

    out.push_str("public final class Driver {\n");
    if needs_stdin {
        out.push_str(
            r"  static final java.io.BufferedInputStream STDIN = new java.io.BufferedInputStream(System.in);

  static String readLine() {
    try {
      StringBuilder line = new StringBuilder();
      for (int b; (b = STDIN.read()) != -1;) {
        if (b == '\n') {
          if (!line.isEmpty() && line.charAt(line.length() - 1) == '\r') {
            line.setLength(line.length() - 1);
          }
          return line.toString();
        }
        line.append((char) b);
      }
      return line.isEmpty() ? null : line.toString();
    } catch (java.io.IOException e) {
      throw new RuntimeException(e);
    }
  }

",
        );
    }
    if needs_float {
        // Long.MAX_VALUE rounds up to 2^63 as a double, so that bound is exclusive.
        out.push_str(
            "  static String floatToString(double value) {\n    if (value == Math.rint(value) && value >= -0x1.0p63 && value < 0x1.0p63) {\n      return Long.toString((long) value);\n    }\n    return Double.toString(value);\n  }\n\n",
        );
    }
    if needs_wrap {
        out.push_str(
            "  static java.math.BigInteger wrapInt(java.math.BigInteger value, int bits, boolean signed) {\n    java.math.BigInteger modulus = java.math.BigInteger.ONE.shiftLeft(bits);\n    value = value.mod(modulus);\n    if (signed && value.compareTo(java.math.BigInteger.ONE.shiftLeft(bits - 1)) >= 0) {\n      value = value.subtract(modulus);\n    }\n    return value;\n  }\n\n  static java.math.BigInteger truncDiv(java.math.BigInteger a, java.math.BigInteger b) {\n    java.math.BigInteger q = a.abs().divide(b.abs());\n    return a.signum() != b.signum() ? q.negate() : q;\n  }\n\n  static java.math.BigInteger truncMod(java.math.BigInteger a, java.math.BigInteger b) {\n    return a.subtract(truncDiv(a, b).multiply(b));\n  }\n\n",
        );
    }
    out.push_str("  public static void main(String[] args) {\n");
    if protocol == RunnerProtocol::SameArtifactExchange {
        out.push_str("    var firstHost = new StubHost();\n    var secondHost = new StubHost();\n    secondHost.exchangeLabel = \"second\";\n    var pkg = create(firstHost);\n    var pkgSecond = create(secondHost);\n");
    } else if protocol == RunnerProtocol::HostExistentialRoundtrip {
        out.push_str("    var host = new StubHost();\n    var pkg = create(host);\n");
    } else {
        out.push_str("    var pkg = create(new StubHost());\n");
    }
    out.push_str(&render_main_body(contract));
    out.push_str("  }\n}\n");
    out
}

fn java_root_binding_arguments(contract: protocol::ProtocolContract) -> Vec<String> {
    let mut bindings = contract
        .host_types
        .iter()
        .filter(|binding| binding.type_arity == 0)
        .collect::<Vec<_>>();
    bindings.sort_by_key(|binding| (binding.module, binding.leaf));
    bindings
        .into_iter()
        .map(java_nullary_host_selection)
        .collect()
}

fn java_owner_member(source: &str) -> String {
    let mut stem = host_api::host_name_core(source);
    if let Some((at, ch)) = stem.char_indices().find(|(_, ch)| ch.is_ascii_alphabetic()) {
        stem.replace_range(at..at + 1, &ch.to_ascii_lowercase().to_string());
    }
    stem
}

fn java_owner_type(source: &str) -> String {
    let mut stem = host_api::host_name_core(source);
    if let Some((at, ch)) = stem.char_indices().find(|(_, ch)| ch.is_ascii_alphabetic()) {
        stem.replace_range(at..at + 1, &ch.to_ascii_uppercase().to_string());
    }
    stem
}

fn java_owner_getter(path: &str) -> String {
    let mut parts = path.split('/');
    let mut stem = host_api::host_name_core(parts.next().unwrap_or_default());
    for segment in parts {
        stem.push_str(&java_owner_type(segment));
    }
    stem
}

fn java_callable_owners(
    contract: protocol::ProtocolContract,
) -> std::collections::BTreeSet<String> {
    let mut owners = std::collections::BTreeSet::new();
    owners.extend(
        contract
            .host_fns
            .iter()
            .map(|binding| binding.module.to_owned()),
    );
    owners.extend(
        contract
            .host_types
            .iter()
            .filter(|binding| {
                matches!(
                    binding.fixture,
                    HostTypeFixture::Role(_) | HostTypeFixture::SelectedRole(_)
                )
            })
            .map(|binding| binding.module.to_owned()),
    );
    owners
}

// The protocol fixes the actual owner identities independently of generated
// sources. Allocate all preferred spellings before suffixing collisions.
fn java_owner_names(
    owners: &std::collections::BTreeSet<String>,
    handle: &str,
) -> std::collections::BTreeMap<String, (String, String)> {
    fn allocate(
        owners: &std::collections::BTreeSet<String>,
        preferred: impl Fn(&str) -> String,
        mut used: std::collections::BTreeSet<String>,
    ) -> std::collections::BTreeMap<String, String> {
        let mut names = std::collections::BTreeMap::new();
        let mut collisions = Vec::new();
        for owner in owners {
            let name = preferred(owner);
            if used.insert(name.clone()) {
                names.insert(owner.clone(), name);
            } else {
                collisions.push((owner, name));
            }
        }
        for (owner, preferred) in collisions {
            let mut name = preferred;
            loop {
                name.push('_');
                if used.insert(name.clone()) {
                    names.insert(owner.clone(), name);
                    break;
                }
            }
        }
        names
    }
    let getters = allocate(
        owners,
        java_owner_getter,
        JAVA_KEYWORDS
            .iter()
            .copied()
            .chain([
                "clone",
                "finalize",
                "getClass",
                "wait",
                "notify",
                "notifyAll",
                "hashCode",
                "toString",
            ])
            .map(str::to_owned)
            .collect(),
    );
    let types = allocate(
        owners,
        |owner| java_owner_type(&java_owner_getter(owner)),
        [format!("{handle}Host")].into_iter().collect(),
    );
    owners
        .iter()
        .map(|owner| {
            (
                owner.clone(),
                (getters[owner].clone(), types[owner].clone()),
            )
        })
        .collect()
}

fn render_host_binding_adapters(binding: &HostTypeBinding) -> String {
    let (role, from_kio, to_kio) = match binding.fixture {
        HostTypeFixture::Role(role) => (role, "value".to_owned(), "value"),
        HostTypeFixture::SelectedRole(role) => (
            role,
            format!("new {}(value)", java_selected_role_type(binding)),
            "value.value()",
        ),
        _ => return String::new(),
    };
    let stem = java_owner_member(binding.leaf);
    let public = java_nullary_host_selection(binding);
    let body = java_role_type(role);
    format!(
        "  @Override\n  public {public} {stem}FromKio({body} value) {{\n    return {from_kio};\n  }}\n\n  @Override\n  public {body} {stem}ToKio({public} value) {{\n    return {to_kio};\n  }}\n"
    )
}

/// Render the `main` body that invokes the package for `protocol`.
fn render_main_body(contract: protocol::ProtocolContract) -> String {
    let export_root = contract.testapi_conformed.then_some("testapi");
    let root_ns = match export_root {
        Some(root) => format!("pkg.{}", java_module_selector(root, true)),
        None => "pkg".to_owned(),
    };
    match contract.execution {
        ProtocolExecution::CompileOnly | ProtocolExecution::ConstructOnly => String::new(),
        ProtocolExecution::Invoke(ExportDriver::Main { module }) => java_main_call(module),
        ProtocolExecution::Invoke(ExportDriver::Coexist) => {
            unreachable!("--protocol coexist dispatches through run_coexist")
        }
        ProtocolExecution::Invoke(driver) => {
            render_export_driver(driver, &root_ns, export_root.is_some(), contract.host_types)
                .unwrap_or_else(|| unreachable!("non-main Java export driver has no renderer"))
        }
    }
}

fn java_main_call(module: &str) -> String {
    let path = module
        .split('/')
        .enumerate()
        .map(|(index, segment)| java_module_selector(segment, index == 0))
        .collect::<Vec<_>>()
        .join(".");
    format!("    pkg.{path}.main();\n")
}

/// The export-surface roundtrip drivers: typed calls through the
/// namespace fields, printing results to match each golden's
/// `expected.stdout`. Mirrors the Go runner's drivers.
fn render_export_driver(
    driver: ExportDriver,
    root_ns: &str,
    has_export_root: bool,
    host_types: &[HostTypeBinding],
) -> Option<String> {
    let module = |source| {
        format!(
            "{root_ns}.{}",
            java_module_selector(source, !has_export_root)
        )
    };
    let api_ns = module("api");
    let second_api_ns = api_ns.replacen("pkg.", "pkgSecond.", 1);
    let main_ns = module("main");
    let utils_ns = module("utils");
    let types_ns = module("types");
    let nominal = |module, leaf| java_nominal_type(module, leaf, "Newtype");
    let construct = |module, leaf| java_newtype_constructor(module, leaf, host_types);
    let selected_i32 = host_types
        .iter()
        .find(|binding| {
            binding.module == "testapi"
                && binding.leaf == "I32"
                && matches!(
                    binding.fixture,
                    HostTypeFixture::SelectedRole(RoleFixture::I32)
                )
        })
        .map(java_selected_role_type)
        .unwrap_or_else(|| "Integer".to_owned());

    let body = match driver {
        ExportDriver::IncomingCallableViews => "    throw new IllegalArgumentException(\"this runner has no incoming-callable-views driver\");\n".to_owned(),
        ExportDriver::IncomingCallableStages => "    throw new IllegalArgumentException(\"this runner has no incoming-callable-stages driver\");\n".to_owned(),
        ExportDriver::RustCallbackAliases => "    throw new IllegalArgumentException(\"rust-callback-aliases tests the Rust public naming contract only\");\n".to_owned(),
        ExportDriver::ModuleRoundtrip => format!(
            "    System.out.println({api_ns}.tag());\n    System.out.println({api_ns}.value());\n    System.out.println({api_ns}.echo(\"module-echo\"));\n"
        ),
        ExportDriver::NamespaceRoundtrip => format!(
            "    System.out.println({main_ns}.answer());\n    System.out.println({utils_ns}.echo(\"namespace-utils\"));\n"
        ),
        ExportDriver::PolyRoundtrip => format!(
            "    System.out.println({root_ns}.polyEcho(\"poly-string\"));\n    System.out.println({root_ns}.polyEcho(java.math.BigInteger.valueOf(42)));\n    System.out.println({root_ns}.keepLeft(\"left\", java.math.BigInteger.valueOf(99)));\n"
        ),
        ExportDriver::CallbackRoundtrip => format!(
            "    System.out.println({main_ns}.applyTwice(n -> n + 3, 10));\n    var step = {main_ns}.makeStep(4);\n    System.out.println(step.apply(5));\n"
        ),
        ExportDriver::PositionalProductRoundtrip => format!(
            "    var q = {main_ns}.makePair(7, \"hello\");\n    System.out.println(q.left() + \" \" + q.right());\n"
        ),
        ExportDriver::MultilabelRoundtrip => {
            let a = construct("testapi/main", "A");
            let b = construct("testapi/main", "B");
            format!(
                "    {main_ns}.say(new Shapes.Product<>({a}(42), {b}(\"shown\\n\")));\n\
                 \x20   var row = {main_ns}.echoPair(new Shapes.Product<>({a}(88), {b}(\"99\")));\n\
                 \x20   System.out.println(row.left().value());\n\
                 \x20   System.out.println(row.right().value());\n\
                 \x20   System.out.println({main_ns}.echoA({a}(111)).value());\n"
            )
        }
        ExportDriver::HostExistentialRoundtrip => {
            let opener = "Shapes.Callbacks.PackedOpeningInput";
            format!(r#"    int[] openings = {{0}};
    host.observePacked = value -> value.value().<Integer>advance().apply(new {opener}<Integer, Integer>() {{
      @Override public <U> Shapes.Fn1<Shapes.Product<U, Shapes.Fn1<U, Integer>>, Integer> advance() {{
        return pair -> {{ openings[0]++; return pair.right().apply(pair.left()); }};
      }}
    }});
    var result = {main_ns}.exercise();
    if (result.left() != 37 || result.right() != 83 || host.observations != 2 || openings[0] != 2) throw new AssertionError("existential host observations changed");
    System.out.println("existential host opening ok");
    if ({main_ns}.readSupplied() != 97 || host.supplies != 1 || host.reads != 1) throw new AssertionError("existential host supply changed");
    System.out.println("existential package opening ok");
"#)
        }
        ExportDriver::FunctorDictRoundtrip => {
            let box_type = nominal("testapi/types", "Box");
            let functor = nominal("testapi/types", "Functor");
            let monad = nominal("testapi/types", "Monad");
            let box_marker = java_newtype_constructor_marker("testapi/types", "Box", host_types);
            let monad_type =
                java_newtype_type("testapi/types", "Monad", host_types, &[&box_marker]);
            let outer_stage = "Shapes.Callbacks.FunctorPayload";
            let inner_stage = "Shapes.Callbacks.FunctorPayloadStage2";
            format!(
                r#"    var integers = new java.util.ArrayList<Integer>();
    var texts = new java.util.ArrayList<String>();
    Shapes.Fn1<Integer, String> toText = value -> {{ integers.add(value); return "v:" + value; }};
    Shapes.Fn1<String, Integer> toInteger = value -> {{ texts.add(value); return value.length(); }};
    var dict = {main_ns}.echoFunctor({main_ns}.boxFunctor());
    var first = {main_ns}.applyFunctor(dict, toText, {box_type}.of(new Shapes.Product<>(42, new Shapes.Unit())));
    if (!{box_type}.value(first).left().equals("v:42")) throw new AssertionError("functor integer input");
    var second = {main_ns}.applyFunctor(dict, toInteger, {box_type}.of(new Shapes.Product<>("apple", new Shapes.Unit())));
    if ({box_type}.value(second).left() != 5) throw new AssertionError("functor text input");
    var map = {functor}.value(dict);
    var third = map.<Integer>advance().<String>advance().apply(new Shapes.Product<>(toText, {box_type}.of(new Shapes.Product<>(7, new Shapes.Unit()))));
    if (!{box_type}.value(third).left().equals("v:7")) throw new AssertionError("projected functor integer input");
    var fourth = map.<String>advance().<Integer>advance().apply(new Shapes.Product<>(toInteger, {box_type}.of(new Shapes.Product<>("pear", new Shapes.Unit()))));
    if ({box_type}.value(fourth).left() != 4) throw new AssertionError("projected functor text input");
    var constructorMap = new {outer_stage}<{box_marker}, {box_marker}>() {{
      @Override public <A> {inner_stage}<A, Shapes.Apply1<{box_marker}, A>, {box_marker}> advance() {{
        return new {inner_stage}<A, Shapes.Apply1<{box_marker}, A>, {box_marker}>() {{
          @Override public <B> Shapes.Fn1<Shapes.Product<Shapes.Fn1<A, B>, Shapes.Apply1<{box_marker}, A>>, Shapes.Apply1<{box_marker}, B>> advance() {{
            return pair -> map.<A>advance().<B>advance().apply(pair);
          }}
        }};
      }}
    }};
    var fifth = {main_ns}.applyFunctor({functor}.of(constructorMap), toText, {box_type}.of(new Shapes.Product<>(19, new Shapes.Unit())));
    if (!{box_type}.value(fifth).left().equals("v:19")) throw new AssertionError("reconstructed functor integer input");
    if (!integers.equals(java.util.List.of(42, 7, 19)) || !texts.equals(java.util.List.of("apple", "pear"))) throw new AssertionError("functor callback events");
    var bound = new java.util.ArrayList<Integer>();
    int[] nativeBinds = {{0}};
    var hostBind = new Shapes.Callbacks.MonadPayload<{box_marker}, {box_marker}, {box_marker}>() {{
      @Override public <A> Shapes.Callbacks.MonadPayloadStage2<Shapes.Apply1<{box_marker}, A>, A, {box_marker}, {box_marker}> advance() {{
        return new Shapes.Callbacks.MonadPayloadStage2<Shapes.Apply1<{box_marker}, A>, A, {box_marker}, {box_marker}>() {{
          @Override public <B> Shapes.Fn1<Shapes.Product<Shapes.Apply1<{box_marker}, A>, Shapes.Fn1<A, Shapes.Apply1<{box_marker}, B>>>, Shapes.Apply1<{box_marker}, B>> advance() {{
            return pair -> {{
              nativeBinds[0]++;
              return pair.right().apply({box_type}.value(pair.left()).left());
            }};
          }}
        }};
      }}
    }};
    java.util.List<{monad_type}> dictionaries = java.util.List.of({main_ns}.boxMonad(), {monad}.of(hostBind));
    for (int index = 0; index < dictionaries.size(); index++) {{
      var result = {main_ns}.<Integer, String>applyMonad(dictionaries.get(index),
          {box_type}.of(new Shapes.Product<>(23, new Shapes.Unit())),
          value -> {{
            bound.add(value);
            return {box_type}.of(new Shapes.Product<>("m:" + value, new Shapes.Unit()));
          }});
      if (!{box_type}.value(result).left().equals("m:23") || nativeBinds[0] != index) throw new AssertionError("monad bind crossing");
    }}
    if (!bound.equals(java.util.List.of(23, 23))) throw new AssertionError("monad continuation events");
    System.out.println("functor dictionary ok");
"#
            )
        }
        ExportDriver::DirectSumForallBoundary => format!(r#"
    Shapes.Fn1<Shapes.Unit, Integer> thunk = unit -> {{ System.out.println("unit call"); return 17; }};
    var identity = new {DIRECT_SUM_CALLBACK}() {{
      @Override public <A> Shapes.Fn1<A, A> advance() {{
        return value -> {{ System.out.println("poly call"); return value; }};
      }}
    }};
    Shapes.Sum<Shapes.Fn1<Shapes.Unit, Integer>, {DIRECT_SUM_CALLBACK}> unit = new Shapes.Left<>(thunk);
    Shapes.Sum<Shapes.Fn1<Shapes.Unit, Integer>, {DIRECT_SUM_CALLBACK}> poly = new Shapes.Right<>(identity);
    Shapes.Fn1<Shapes.Sum<Shapes.Fn1<Shapes.Unit, Integer>, {DIRECT_SUM_CALLBACK}>, Shapes.Sum<Shapes.Fn1<Shapes.Unit, Integer>, {DIRECT_SUM_CALLBACK}>> callback = value -> {{ System.out.println("callback"); return value; }};
    for (boolean viaCallback : new boolean[] {{false, true}}) {{
      var left = viaCallback ? {api_ns}.throughCallback(unit, callback) : {api_ns}.relay(unit);
      System.out.println("unit ready");
      int number = switch (left) {{
        case Shapes.Left(var step) -> step.apply(new Shapes.Unit());
        case Shapes.Right(var ignored) -> throw new AssertionError("Unit arm changed");
      }};
      if (number != 17) throw new AssertionError("Unit callback result changed");
      System.out.println(number);
      var right = viaCallback ? {api_ns}.throughCallback(poly, callback) : {api_ns}.relay(poly);
      System.out.println("poly ready");
      switch (right) {{
        case Shapes.Right(var step) -> {{
          int integer = step.<Integer>advance().apply(23);
          if (integer != 23) throw new AssertionError("polymorphic Number result changed");
          System.out.println(integer);
          String text = step.<String>advance().apply("identity");
          if (!text.equals("identity")) throw new AssertionError("polymorphic Text result changed");
          System.out.println(text);
        }}
        case Shapes.Left(var ignored) -> throw new AssertionError("polymorphic arm changed");
      }}
    }}
"#),
        ExportDriver::CallableSlotsRoundtrip => format!(
            "    int[] calls = {{0, 0}};\n\
             \x20   Shapes.Fn1<Integer, Integer> productStep = value -> {{ calls[0]++; return value + 5; }};\n\
             \x20   if ({main_ns}.applyProduct(new Shapes.Product<>(productStep, 11)) != 16) throw new AssertionError(\"product callback input\");\n\
             \x20   var echoedProduct = {main_ns}.echoProduct(new Shapes.Product<>(productStep, 17));\n\
             \x20   if (echoedProduct.right() != 17 || echoedProduct.left().apply(echoedProduct.right()) != 22) throw new AssertionError(\"product callback roundtrip\");\n\
             \x20   var madeProduct = {main_ns}.makeProduct(23);\n\
             \x20   if (madeProduct.right() != 23 || madeProduct.left().apply(29) != 29) throw new AssertionError(\"package product callback\");\n\
             \x20   Shapes.Fn1<Integer, Integer> sumStep = value -> {{ calls[1]++; return value + 7; }};\n\
             \x20   Shapes.Sum<Shapes.Fn1<Integer, Integer>, Integer> sum = new Shapes.Left<>(sumStep);\n\
             \x20   if ({main_ns}.applySum(sum, 31) != 38) throw new AssertionError(\"sum callback input\");\n\
             \x20   int echoedResult = switch ({main_ns}.echoSum(sum)) {{ case Shapes.Left(var step) -> step.apply(37); case Shapes.Right(var value) -> throw new AssertionError(\"callable sum arm changed\"); }};\n\
             \x20   if (echoedResult != 44) throw new AssertionError(\"sum callback roundtrip\");\n\
             \x20   int madeResult = switch ({main_ns}.makeCallableSum()) {{ case Shapes.Left(var step) -> step.apply(41); case Shapes.Right(var value) -> throw new AssertionError(\"callable sum arm changed\"); }};\n\
             \x20   if (madeResult != 41) throw new AssertionError(\"package sum callback\");\n\
             \x20   var scalar = {main_ns}.makeScalarSum(97);\n\
             \x20   int scalarValue = switch (scalar) {{ case Shapes.Left(var step) -> throw new AssertionError(\"scalar sum arm changed\"); case Shapes.Right(var value) -> value; }};\n\
             \x20   if (scalarValue != 97 || {main_ns}.applySum(scalar, 43) != 97) throw new AssertionError(\"scalar sum input\");\n\
             \x20   int echoedScalar = switch ({main_ns}.echoSum(scalar)) {{ case Shapes.Left(var step) -> throw new AssertionError(\"scalar sum arm changed\"); case Shapes.Right(var value) -> value; }};\n\
             \x20   if (echoedScalar != 97 || calls[0] != 2 || calls[1] != 2) throw new AssertionError(\"callable observations changed\");\n\
             \x20   System.out.println(\"callable slots ok\");\n"
        ),
        ExportDriver::NumericLiteralValues => {
            let mut script = String::new();
            for (leaf, expected) in NUMERIC_LITERAL_SAMPLES {
                        let member = host_api::host_name_core(leaf);
                let call = format!("{main_ns}.{member}()");
                let differs = match expected {
                    NumericLiteralExpected::Integer(RoleFixture::I128 | RoleFixture::U128 | RoleFixture::U64, value) => format!(
                        "!{call}.equals(new java.math.BigInteger(\"{value}\"))"),
                    NumericLiteralExpected::Integer(_, value) => format!("{call} != {value}L"),
                    NumericLiteralExpected::F32(bits) => format!(
                        "Float.floatToRawIntBits({call}) != 0x{bits:08x}"),
                    NumericLiteralExpected::F64(bits) => format!(
                        "Double.doubleToRawLongBits({call}) != 0x{bits:016x}L"),
                };
                script.push_str(&format!("    if ({differs}) throw new AssertionError(\"{leaf}\");\n"));
            }
            script.push_str("    System.out.println(\"numeric literals ok\");\n");
            script
        }
        ExportDriver::ScalarRoundtrip => format!(
            "    var signed = new java.math.BigInteger(\"-1208925819614629174706299\");\n\
             \x20   var unsigned = new java.math.BigInteger(\"2417851639229258349412391\");\n\
             \x20   if (!{main_ns}.echoI128(signed).equals(signed) || !{main_ns}.echoU128(unsigned).equals(unsigned)) throw new AssertionError(\"wide integer payload changed\");\n\
             \x20   for (float value : new float[] {{1.5f, -2.25f}}) if ({main_ns}.echoF32(value) != value) throw new AssertionError(\"F32 payload changed\");\n\
             \x20   for (double value : new double[] {{1.0000000000000002, -3.125}}) if ({main_ns}.echoF64(value) != value) throw new AssertionError(\"F64 payload changed\");\n\
             \x20   System.out.println(\"scalar payloads ok\");\n"
        ),
        ExportDriver::SameArtifactExchange => format!("var apiFirst = {api_ns};\nvar apiSecond = {second_api_ns};\nvar result0 = apiSecond.readHidden(apiFirst.makeHidden(17));\nif (result0 != 17) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"direct: \" + result0);\nvar result1 = apiFirst.readHidden(apiSecond.makeHidden(29));\nif (result1 != 29) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"direct: \" + result1);\nvar result2 = apiSecond.readBox(apiFirst.boxed(apiFirst.makeHidden(17)));\nif (result2 != 17) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"box: \" + result2);\nvar result3 = apiFirst.readBox(apiSecond.boxed(apiSecond.makeHidden(29)));\nif (result3 != 29) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"box: \" + result3);\nvar result4 = apiSecond.readPacked(apiFirst.makePacked(23));\nif (result4 != 23) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"packed: \" + result4);\nvar result5 = apiFirst.readPacked(apiSecond.makePacked(31));\nif (result5 != 31) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"packed: \" + result5);\nvar result6 = apiSecond.runBox(apiFirst.boxedLater(apiFirst.makeHidden(17)));\nif (result6 != 17) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"callback: \" + result6);\nvar result7 = apiFirst.runBox(apiSecond.boxedLater(apiSecond.makeHidden(29)));\nif (result7 != 29) throw new AssertionError(\"exchange payload changed\");\nSystem.out.println(\"callback: \" + result7);\n"),
        ExportDriver::HostOwnedRoundtrip => {
            let box_storage = host_types
                .iter()
                .find(|binding| binding.module == "testapi" && binding.leaf == "Box")
                .map(java_host_storage)
                .expect("host-owned roundtrip requires the exact public Box binding");
            format!(
                "    for (int value : new int[] {{7, 19}}) if ({main_ns}.echoToken(new TokenValue(value)).value() != value) throw new AssertionError(\"token payload changed\");\n\
                 \x20   var integer = {main_ns}.<Integer>echoBox({box_storage}.<Integer>fromNative(new KioRunnerBox<Integer>(42)));\n\
                 \x20   if (((KioRunnerBox<Integer>) {box_storage}.toNative(integer)).value() != 42) throw new AssertionError(\"integer box payload changed\");\n\
                 \x20   var text = {main_ns}.<String>echoBox({box_storage}.<String>fromNative(new KioRunnerBox<String>(\"box-value\")));\n\
                 \x20   if (!((KioRunnerBox<String>) {box_storage}.toNative(text)).value().equals(\"box-value\")) throw new AssertionError(\"string box payload changed\");\n\
                 \x20   System.out.println(\"host-owned payloads ok\");\n"
            )
        }
        ExportDriver::GenericNominalOpaqueRoundtrip => {
            let storage = host_types.iter()
                .find(|binding| binding.module == "testapi" && binding.leaf == "Box")
                .map(java_host_storage).expect("generic nominal protocol requires Box");
            let wrapped = nominal("testapi/main", "Wrapped");
            let nominal_type = java_newtype_type("testapi/main", "Wrapped", host_types, &[&selected_i32]);
            format!(r#"
    {nominal_type} nominal = {wrapped}.of(new {selected_i32}(37));
    var host = {storage}.<{nominal_type}>fromNative(new KioRunnerBox<>(nominal));
    System.out.println({main_ns}.read(host).value());
    var kio = {main_ns}.make(new {selected_i32}(61));
    System.out.println({main_ns}.read(kio).value());
    var nativeNominal = ((KioRunnerBox<{nominal_type}>) {storage}.toNative(kio)).value();
    System.out.println({main_ns}.unwrap(nativeNominal).value());
"#)
        }
        ExportDriver::OpaqueProductRoundtrip | ExportDriver::OpaqueCompoundRoundtrip => {
            let storage = host_types.iter()
                .find(|binding| binding.module == "testapi" && binding.leaf == "Box")
                .map(java_host_storage).expect("opaque compound protocol requires Box");
            if driver == ExportDriver::OpaqueProductRoundtrip {
                format!(r#"
    var host = {storage}.<Shapes.Product<Integer, Integer>>fromNative(new KioRunnerBox<>(new Shapes.Product<>(11, 17)));
    for (var value : java.util.List.of({main_ns}.direct(host), {main_ns}.relayed(host))) System.out.println(value.left() + " " + value.right());
    var kio = {main_ns}.make();
    for (var value : java.util.List.of({main_ns}.direct(kio), {main_ns}.relayed(kio))) System.out.println(value.left() + " " + value.right());
    var fromHost = {main_ns}.direct({main_ns}.choose(host, kio));
    System.out.println(fromHost.left() + " " + fromHost.right());
    var fromKio = {main_ns}.chooseBox(kio, host);
    System.out.println(fromKio.left() + " " + fromKio.right());
"#)
            } else {
                let wrapped = construct("testapi/main", "Wrapped");
                let nominal_type = java_newtype_type("testapi/main", "Wrapped", host_types, &[]);
                format!(r#"
    System.out.println({main_ns}.readSum({storage}.<Shapes.Sum<{selected_i32}, Shapes.Unit>>fromNative(new KioRunnerBox<>(new Shapes.Left<>(new {selected_i32}(19))))).value());
    System.out.println({main_ns}.readSum({storage}.<Shapes.Sum<{selected_i32}, Shapes.Unit>>fromNative(new KioRunnerBox<>(new Shapes.Right<>(new Shapes.Unit())))).value());
    System.out.println({main_ns}.readSum({main_ns}.makeSum()).value());
    System.out.println({main_ns}.readSum({main_ns}.makeEmpty()).value());
    int[] calls = {{0}};
    Shapes.Fn1<{selected_i32}, {selected_i32}> step = value -> {{ calls[0]++; System.out.println("call"); return new {selected_i32}(value.value() + 1); }};
    var host = {storage}.<Shapes.Fn1<{selected_i32}, {selected_i32}>>fromNative(new KioRunnerBox<>(step));
    if (calls[0] != 0) throw new AssertionError("opaque callback called during construction");
    System.out.println({main_ns}.call(host, new {selected_i32}(31)).value());
    System.out.println({main_ns}.call(host, new {selected_i32}(43)).value());
    if (calls[0] != 2) throw new AssertionError("opaque callback count changed");
    System.out.println({main_ns}.call({main_ns}.makeCallable(), new {selected_i32}(47)).value());
    var nominal = {wrapped}(new Shapes.Product<>(new {selected_i32}(41), new {selected_i32}(43)));
    var boxed = {storage}.<{nominal_type}>fromNative(new KioRunnerBox<>(nominal));
    for (var value : java.util.List.of({main_ns}.readNominal(boxed), {main_ns}.readNominal({main_ns}.makeNominal()))) System.out.println(value.left().value() + " " + value.right().value());
"#)
            }
        }
        ExportDriver::StructuralRoundtrip => {
            let sum_type = java_structural_type(
                "Sum",
                &[
                    "Byte", "Short", "Integer", "Long", "Short", "Integer", "Long",
                    "java.math.BigInteger", "Boolean", "String",
                ],
            );
            let samples = [
                (0, "(byte) -101"),
                (1, "(short) -12345"),
                (2, "-123456789"),
                (3, "-9007199254740993L"),
                (4, "(short) 201"),
                (5, "54321"),
                (6, "3456789012L"),
                (7, "new java.math.BigInteger(\"18014398509481987\")"),
                (8, "false"),
                (8, "true"),
                (9, "\"sum-value\""),
            ]
            .into_iter()
            .map(|(arm, value)| java_sum_value(10, arm, value))
            .collect::<Vec<_>>()
            .join(", ");
            let payload_match = java_sum_payload_match("returned", 10);
            let roundtrip = format!(
                r#"    for (var sample : java.util.List.<{sum_type}>of({samples})) {{
      var returned = {main_ns}.echoSum(sample);
      String payload = {payload_match};
      System.out.println({main_ns}.classify(returned) + " " + payload);
    }}
"#
            );
            let rotated_arg = java_product_value(
                &(1..=12).map(|value| value.to_string()).collect::<Vec<_>>(),
            );
            let first = java_product_field("rotated", 0, 12);
            let second = java_product_field("rotated", 1, 12);
            let last = java_product_field("rotated", 11, 12);
            let sum_first = java_sum_value(10, 0, "(byte) 1");
            let sum_middle = java_sum_value(10, 4, "(short) 5");
            let sum_last = java_sum_value(10, 9, "\"ten\"");
            let script = format!(
                "    var q = {main_ns}.pairSwap(new Shapes.Product<>(42, \"hello\"));\n    System.out.println(q.left() + \" \" + q.right());\n    System.out.println({main_ns}.dispatchLeft(new Shapes.Left<Integer, String>(7)));\n    System.out.println({main_ns}.dispatchLeft(new Shapes.Right<Integer, String>(\"from-sum\")));\n    var rotated = {main_ns}.rotate({rotated_arg});\n    System.out.println({first} + \" \" + {second} + \" \" + {last});\n    System.out.println({main_ns}.classify({sum_first}));\n    System.out.println({main_ns}.classify({sum_middle}));\n    System.out.println({main_ns}.classify({sum_last}));\n    System.out.println({main_ns}.classify({main_ns}.chooseFirst()));\n    System.out.println({main_ns}.classify({main_ns}.chooseMiddle()));\n    System.out.println({main_ns}.classify({main_ns}.chooseLast()));\n"
            );
            script + &roundtrip
        }
        ExportDriver::NewtypeSumRoundtrip => {
            format!("    System.out.println({main_ns}.firstOr(0, {main_ns}.pack(7, \"hi\")));\n")
        }
        ExportDriver::CurriedFacade => format!(
            "    System.out.println({main_ns}.pick(\"ku\", \"rz\"));\n    System.out.println({main_ns}.last(1, 2, 3));\n"
        ),
        ExportDriver::NestedCurriedRoundtrip => {
            let inner = java_function_type(&["String"], "String");
            let callback = java_function_type(&["String"], &inner);
            format!(
                "    {callback} join = left -> right -> left + \"/\" + right;\n\
                     {callback} viaHost = {api_ns}.viaHost(join);\n\
                     System.out.println(\"via host: \" + viaHost.apply(\"env-left\").apply(\"env-right\"));\n\
                     {callback} roundExport = {api_ns}.roundExport(join);\n\
                     System.out.println(\"round export: \" + roundExport.apply(\"export-left\").apply(\"export-right\"));\n"
            )
        }
        ExportDriver::TypeOnlyRoundtrip => format!(
            r#"    System.out.println("ready");
    var direct = {main_ns}.<String>direct();
    System.out.println("specialized");
    String directText = direct.apply("direct-string");
    System.out.println(directText);
    var integer = {main_ns}.<Integer>direct();
    System.out.println("specialized-again");
    Integer directInteger = integer.apply(42);
    System.out.println(directInteger);
    var delayed = {main_ns}.<String>delayed();
    System.out.println("unit-called");
    String delayedText = delayed.apply("unit-string");
    System.out.println(delayedText);
    String ordinaryText = {main_ns}.ordinary("ordinary-string");
    System.out.println(ordinaryText);
    {main_ns}.<String>phantom();
    System.out.println("phantom-called");
    {main_ns}.<String>phantomUnit();
    System.out.println("phantom-unit-called");
    var poly = {main_ns}.<String>poly();
    System.out.println("poly-returned");
    String polyText = poly.<String>advance().apply("poly-string");
    System.out.println(polyText);
    Integer polyInteger = poly.<Integer>advance().apply(73);
    System.out.println(polyInteger);
"#
        ),
        ExportDriver::HostSubstitutedUnitCallback => {
            format!("    System.out.println({api_ns}.viaHost(_unit -> \"callback\"));\n")
        }
        ExportDriver::ReturnedForallCallByValue => format!("    {main_ns}.main();\n"),
        ExportDriver::ReturnedForallHostFailure => format!(
            "    {main_ns}.main();\n\
                 try {{\n\
                   {main_ns}.main();\n\
                   throw new AssertionError(\"produce did not throw\");\n\
                 }} catch (IllegalStateException error) {{\n\
                   if (!\"produce failed\".equals(error.getMessage())) throw error;\n\
                   System.out.println(\"caught\");\n\
                 }}\n"
        ),
        ExportDriver::FacadeSelectorCollisions => {
            let child_module = java_module_selector("child", false);
            let child_type = construct("testapi/api", "Child");
            let foo_module = module("foo");
            let foo_bar = module("foo_bar");
            let i = module("i");
            let host = module("host");
            let mod_api_value = module("mod_api_value");
            let bar = java_module_selector("bar", false);
            format!(
                "    {api_ns}.pkg();\n\
                     {api_ns}.value();\n\
                     {host}.value();\n\
                     {mod_api_value}.value();\n\
                     System.out.println({foo_module}.{bar}.value(9, 1));\n\
                     System.out.println({foo_bar}.value(10, 2));\n\
                     System.out.println({i}.value(41, 1));\n\
                     {api_ns}.child();\n\
                     System.out.println(\"api.child function\");\n\
                     {api_ns}.{child_module}.value();\n\
                     System.out.println(\"api/child module\");\n\
                     var child = {child_type}(30);\n\
                     child.value();\n\
                     System.out.println(\"api.Child type\");\n"
            )
        }
        ExportDriver::ModuleAliasScopeCollision => {
            let a = module("a");
            let b = module("b");
            format!(
                "    var aValue = {a}.make();\n\
                     {a}.consume(aValue);\n\
                     var bValue = {b}.make();\n\
                     {b}.consume(bValue);\n"
            )
        }
        ExportDriver::WideCallable => {
            let setters = (0..WIDE_CALLABLE_SLOT_COUNT)
                .map(|index| format!("._{index}({index})"))
                .collect::<String>();
            let callback_args = java_staged_product_values(WIDE_CALLABLE_SLOT_COUNT);
            format!(
                "    var wideArgs = {main_ns}.selectArguments(){setters}.build();\n    var out = {main_ns}.select(wideArgs);\n    System.out.println(out.left());\n    System.out.println(out.right().left());\n    System.out.println(out.right().right());\n{callback_args}    var callbackOut = {main_ns}.makeSelect().apply(callbackArg0);\n    System.out.println(callbackOut.left());\n    System.out.println(callbackOut.right().left());\n    System.out.println(callbackOut.right().right());\n"
            )
        }
        // `apply_via[K][R](f: K -> R, x: K) -> R` retains `K` and `R` as
        // method parameters and uses the generic `Shapes.Fn1<K, R>` SAM.
        // Each call independently selects its concrete instantiation.
        ExportDriver::PolyCallbackRoundtrip => format!(
            "    System.out.println((String) {main_ns}.applyVia(v -> \"via: \" + (String) v, \"apply\"));\n    System.out.println((Integer) {main_ns}.applyVia(v -> (Integer) v + 8, 7));\n"
        ),
        ExportDriver::NewtypeScalarRoundtrip => format!(
            "    var wrapped = {wrap}(7);\n    var bumped = {main_ns}.bump(wrapped);\n    System.out.println(bumped.value());\n",
            wrap = construct("testapi/main", "Wrap"),
        ),
        ExportDriver::NewtypeIgnoredArgumentRoundtrip => {
            format!("    System.out.println({main_ns}.toI32({main_ns}.fromI32(7)));\n")
        }
        ExportDriver::RecursiveNewtypeBoundary => format!(
            "    var payload = {main_ns}.basePayload();\n\
             \x20   var root = {root}(payload);\n\
             \x20   var kept = {main_ns}.keep(root);\n\
             \x20   var projected = kept.value();\n\
             \x20   System.out.println({main_ns}.acceptPayload(projected));\n",
            root = construct("main", "Root"),
        ),
        ExportDriver::NewtypeVisibilityFacade => {
            let left_ns = module("left");
            let right_ns = module("right");
            let constructor_only = construct("testapi/types", "Constructor_only");
            let both_public = construct("testapi/types", "Both_public");
            let opaque_a = java_newtype_type("testapi/types", "Opaque_a", host_types, &[]);
            let opaque_b = java_newtype_type("testapi/types", "Opaque_b", host_types, &[]);
            let left_shared = construct("testapi/left", "Shared");
            let right_shared = construct("testapi/right", "Shared");
            let constructor_pair = construct("testapi/types", "Constructor_pair");
            let constructor_generic = nominal("testapi/types", "Constructor_generic");
            let projector_generic = nominal("testapi/types", "Projector_generic");
            let packed_function = java_newtype_type("testapi/types", "Packed_function", host_types, &[]);
            let recursive_both = construct("testapi/types", "Recursive_both");
            let recursive_constructor = construct("testapi/types", "Recursive_constructor");
            let constructor_spread = construct("testapi/types", "Constructor_spread");
            let recursive_existential_type = java_newtype_type(
                "testapi/types",
                "Recursive_existential_function",
                host_types,
                &[],
            );
            let unit_opener = "Shapes.Callbacks.ExistentialUnitOpeningInput";
            let empty_opener = "Shapes.Callbacks.ExistentialEmptyOpeningInput";
            let spread = "Shapes.Callbacks.Callback";
            let spread_opener = "Shapes.Callbacks.ExistentialSpreadOpeningInput";
            let recursive_opener = "Shapes.Callbacks.RecursiveExistentialFunctionOpeningInput";
            format!(
            "    {opaque_a} a = {types_ns}.makeA(new {selected_i32}(11));\n\
             \x20   System.out.println({types_ns}.readA(a).value());\n\
             \x20   {opaque_b} b = {types_ns}.makeB(new {selected_i32}(22));\n\
             \x20   System.out.println({types_ns}.readB(b).value());\n\
             \x20   var c = {constructor_only}(new {selected_i32}(33));\n\
             \x20   System.out.println({types_ns}.readConstructorOnlyValue(c).value());\n\
             \x20   var p = {types_ns}.makeProjectorOnlyValue(new {selected_i32}(44));\n\
             \x20   System.out.println(p.value().value());\n\
             \x20   var d = {both_public}(new {selected_i32}(55));\n\
             \x20   System.out.println(d.value().value());\n\
             \x20   var leftShared = {left_ns}.make(new {selected_i32}(66));\n\
             \x20   var outL = {left_shared}({left_ns}.read(leftShared)).value();\n\
             \x20   System.out.println(outL.value());\n\
             \x20   var rightShared = {right_ns}.make(new {selected_i32}(77));\n\
             \x20   var outR = {right_shared}({right_ns}.read(rightShared)).value();\n\
             \x20   System.out.println(outR.value());\n\
             \x20   var cp = {constructor_pair}(new Shapes.Product<>(new {selected_i32}(81), new {selected_i32}(82)));\n\
             \x20   var cpOut = {types_ns}.readConstructorPairValue(cp);\n\
             \x20   System.out.println(cpOut.left().value() + \" \" + cpOut.right().value());\n\
             \x20   var pp = {types_ns}.makeProjectorPairValue(cpOut);\n\
             \x20   var ppOut = pp.value();\n\
             \x20   System.out.println(ppOut.left().value() + \" \" + ppOut.right().value());\n\
             \x20   System.out.println({types_ns}.readConstructorGenericValue({constructor_generic}.of(85)));\n\
             \x20   var pg = {types_ns}.makeProjectorGenericValue(86);\n\
             \x20   System.out.println({projector_generic}.value(pg));\n\
             \x20   var packed = new {packed_function}(pair -> new {selected_i32}(pair.left().value() + pair.right().value()));\n\
             \x20   System.out.println(packed.value().apply(cpOut).value());\n\
             \x20   var existentialUnit = {types_ns}.makeExistentialUnitValue();\n\
             \x20   // Java lambdas cannot implement these generic SAM methods.\n\
             \x20   var openUnit = new {unit_opener}<Object>() {{\n\
             \x20     @Override public <U> Shapes.Fn1<U, Object> advance() {{ return value -> 89; }}\n\
             \x20   }};\n\
             \x20   Object openedUnit = existentialUnit.value().<Object>advance().apply(openUnit);\n\
             \x20   System.out.println(openedUnit);\n\
             \x20   var existentialEmpty = {types_ns}.makeExistentialEmptyValue();\n\
             \x20   var openEmpty = new {empty_opener}<Shapes.Fn1<Shapes.Unit, Object>>() {{\n\
             \x20     @Override public <U> Shapes.Fn1<Shapes.Unit, Object> advance() {{ return _unit -> 90; }}\n\
             \x20   }};\n\
             \x20   Object openedEmpty = existentialEmpty.value().<Object>advance().apply(openEmpty);\n\
             \x20   System.out.println(openedEmpty);\n\
             \x20   var rbPayload = {types_ns}.recursiveBothBasePayload();\n\
             \x20   var rb = {recursive_both}(rbPayload);\n\
             \x20   System.out.println({types_ns}.recursiveBothPayloadIsBase(rb.value()).value());\n\
             \x20   var rcPayload = {types_ns}.recursiveConstructorBasePayload();\n\
             \x20   var rc = {recursive_constructor}(rcPayload);\n\
             \x20   System.out.println({types_ns}.recursiveConstructorPayloadIsBase({types_ns}.readRecursiveConstructorValue(rc)).value());\n\
             \x20   var rp = {types_ns}.makeRecursiveProjectorBase();\n\
             \x20   System.out.println({types_ns}.recursiveProjectorPayloadIsBase(rp.value()).value());\n\
             \x20   var inputs = new java.util.ArrayList<Integer>();\n\
             \x20   var spread = new {spread}<{selected_i32}, {selected_i32}>() {{\n\
             \x20     @Override public <A> Shapes.Fn1<Shapes.Product<{selected_i32}, A>, {selected_i32}> advance() {{ return pair -> {{ inputs.add(pair.left().value()); return new {selected_i32}(pair.left().value() + 3); }}; }}\n\
             \x20   }};\n\
             \x20   var constructed = {constructor_spread}(spread);\n\
             \x20   if ({types_ns}.invokeConstructorSpreadI32(constructed, new {selected_i32}(101)).value() != 104 || {types_ns}.invokeConstructorSpreadUnit(constructed, new {selected_i32}(102)).value() != 105 || !inputs.equals(java.util.List.of(101, 102))) throw new AssertionError(\"constructor callback changed\");\n\
             \x20   var projected = {types_ns}.makeProjectorSpreadValue().value();\n\
             \x20   if (projected.<{selected_i32}>advance().apply(new Shapes.Product<>(new {selected_i32}(111), new {selected_i32}(1))).value() != 111 || projected.<Shapes.Unit>advance().apply(new Shapes.Product<>(new {selected_i32}(112), new Shapes.Unit())).value() != 112) throw new AssertionError(\"projector callback changed\");\n\
             \x20   int[] opens = {{0, 0}};\n\
             \x20   var openSpread = new {spread_opener}<Integer>() {{\n\
             \x20     @Override public <U> Shapes.Fn1<{spread}<U, U>, Integer> advance() {{ return payload -> {{ opens[0]++; return 91; }}; }}\n\
             \x20   }};\n\
             \x20   var openRecursive = new {recursive_opener}<{recursive_existential_type}, Integer>() {{\n\
             \x20     @Override public <U> Shapes.Fn1<Shapes.Fn1<U, {recursive_existential_type}>, Integer> advance() {{ return payload -> {{ opens[1]++; return 92; }}; }}\n\
             \x20   }};\n\
             \x20   if ({types_ns}.makeExistentialSpreadValue().value().<Integer>advance().apply(openSpread) != 91 || {types_ns}.makeRecursiveExistentialFunctionValue().value().<Integer>advance().apply(openRecursive) != 92 || opens[0] != 1 || opens[1] != 1) throw new AssertionError(\"existential continuation count changed\");\n"
            )
        }
        // `make(String, I32, I32) -> Outer`, where the exact public
        // `Inner` carrier wraps `(I32 & I32)` and the exact `Outer`
        // carrier wraps `(String & Inner)`. Type inference retains both
        // carrier identities while `var` lets the driver read the
        // generated generic structural payload without duplicating it.
        ExportDriver::NestedProductRoundtrip => format!(
            "    var p = {main_ns}.make(\"nest\", 7, 9).value();\n    System.out.println(p.left());\n    var q = p.right().value();\n    System.out.println(q.left());\n    System.out.println(q.right());\n"
        ),
        ExportDriver::PublicWordNames => format!(
            "    System.out.println({root_ns}.wordApi.readWord());\n\
             \x20   System.out.println({root_ns}.wordApi._readWord());\n\
             \x20   System.out.println({root_ns}.wordApi.readWord_());\n\
             \x20   System.out.println({root_ns}.wordApi._readWord_());\n\
             \x20   System.out.println({root_ns}.wordApi.readWord__());\n\
             \x20   var boxed = {word_nodes_type}.of(55);\n\
             \x20   System.out.println({word_nodes_type}.value(boxed));\n\
             \x20   var unitBox = {word_nodes_type}.of(new Shapes.Unit());\n\
             \x20   Shapes.Unit projectedUnit = {word_nodes_type}.value(unitBox);\n\
             \x20   if (projectedUnit == null) throw new AssertionError(\"missing generic Unit payload\");\n\
             \x20   System.out.println({root_ns}.wordApi.wordNodes.keepWord(66));\n\
             \x20   var pair = {root_ns}.wordApi.keepPair(new Shapes.Product<>({word_nodes_type}.of(77), {other_nodes_type}.of(88)));\n\
             \x20   System.out.println({word_nodes_type}.value(pair.left()));\n\
             \x20   System.out.println({other_nodes_type}.value(pair.right()));\n",
            word_nodes_type = nominal("word_api/word_nodes", "_Word_box__"),
            other_nodes_type = nominal("word_api/other_nodes", "_Word_box__"),
        ),
        ExportDriver::CompoundInputOnce => format!(
            r#"    var direct = {main_ns}.direct();
    System.out.println(direct.left());
    System.out.println(direct.right());
    var callback = {main_ns}.callback(_unit -> {{
      System.out.println("callback");
      return new Shapes.Product<>(9, "callback-value");
    }});
    System.out.println(callback.left());
    System.out.println(callback.right());
    var outer = {main_ns}.echoOuter({main_ns}.makeOuter("nest", 11, 13)).value();
    System.out.println(outer.left());
    System.out.println(outer.right().value().left());
    System.out.println(outer.right().value().right());
    for (var choice : java.util.List.of({main_ns}.first(17), {main_ns}.middle(19, 23), {main_ns}.last("choice", 29, 31))) {{
      switch ({main_ns}.echoChoice(choice).value()) {{
        case Shapes.Left(var value) -> System.out.println(value);
        case Shapes.Right(var remaining) -> {{
          switch (remaining) {{
            case Shapes.Left(var value) -> {{
              System.out.println(value.value().left());
              System.out.println(value.value().right());
            }}
            case Shapes.Right(var value) -> {{
              var product = value.value();
              System.out.println(product.left());
              System.out.println(product.right().value().left());
              System.out.println(product.right().value().right());
            }}
          }}
        }}
      }}
    }}
    System.out.println({main_ns}.echoText("atomic"));
"#
        ),
        ExportDriver::TypeRoundtrip => format!(
            "    var boxed = {pair}.of(new Shapes.Product<>(\"export-type-left\", \"export-type-right\"));\n    var outp = {pair}.value(boxed);\n    System.out.println(outp.left());\n    System.out.println(outp.right());\n",
            pair = nominal("testapi/types", "Pair"),
        ),
        ExportDriver::Main { .. } | ExportDriver::Coexist => return None,
    };
    Some(body)
}

/// Render one `StubHost` method: the Java signature + a canonical body.
fn render_method(
    m: &TraitMethod,
    kind: &CanonicalKind,
    binding: &HostFnBinding,
    host_types: &[HostTypeBinding],
) -> String {
    let sig = render_method_sig(m);
    let body = render_java_body_for_binding(binding, kind, m, host_types);
    format!(
        "  @Override\n  @SuppressWarnings(\"unchecked\")\n  public {sig} {{\n    {body}\n  }}\n"
    )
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

/// Render the Java method signature for `m`: params `p0`, `p1`, …; a
/// `()` return renders `void`. Method-local type parameters remain real
/// Java method parameters so the external host witnesses the same generic
/// relationship as the generated Host surface.
fn render_method_sig(m: &TraitMethod) -> String {
    let mut params = Vec::with_capacity(m.arg_types.len());
    for (i, ty) in m.arg_types.iter().enumerate() {
        params.push(format!("{ty} p{i}"));
    }
    let ret = m.ret_type.clone();
    let ret = if ret == "()" { "void".to_owned() } else { ret };
    let generics = if m.type_params.is_empty() {
        String::new()
    } else {
        format!("<{}> ", m.type_params.join(", "))
    };
    format!("{generics}{ret} {}({})", m.name, params.join(", "))
}

/// Every binary sum uses the same two canonical arm constructors.
fn sum_ctors() -> (&'static str, &'static str) {
    ("Shapes.Left", "Shapes.Right")
}

/// Render the Java body for `m`, honoring the protocol's bespoke host
/// fns before the canonical-kind dispatch. Mirrors the Go runner's
/// semantics; typed shaped slots are built / matched through the emitted
/// generic `Shapes` shells.
fn render_java_body_for_binding(
    binding: &HostFnBinding,
    kind: &CanonicalKind,
    m: &TraitMethod,
    host_types: &[HostTypeBinding],
) -> String {
    if let Some(body) = render_selected_role_body(binding.body, host_types) {
        return body;
    }
    match binding.body {
        HostFnBodyKind::InstanceMark { .. } => "System.out.println(exchangeLabel + \": \" + p0);".to_owned(),
        HostFnBodyKind::CallStep { .. } => {
            "return p0.apply(new Shapes.Product<>(p1, new Shapes.Product<>(\"compound-callback\", true)));".to_owned()
        }
        HostFnBodyKind::MakePairCallback { .. } => "return p0.apply(p1).left();".to_owned(),
        HostFnBodyKind::DirectSumForallEcho { .. } => "System.out.println(\"echo\"); return p0;".to_owned(),
        HostFnBodyKind::MakeStep { .. } => "return n -> n + p0;".to_owned(),
        HostFnBodyKind::BoxMake { box_type } => format!(
            "return {}.fromNative(new KioRunnerBox<>(p0));",
            java_host_storage(java_host_binding(box_type, host_types))
        ),
        HostFnBodyKind::ChooseRight { .. } => "System.out.println(\"choose\"); return p1;".to_owned(),
        HostFnBodyKind::BoxGet { box_type } => {
            format!(
                "return ((KioRunnerBox<KioCallType_0>) {}.toNative(p0)).value();",
                java_host_storage(java_host_binding(box_type, host_types))
            )
        }
        HostFnBodyKind::MakeToken { .. } => "return new TokenValue(p0);".to_owned(),
        HostFnBodyKind::TokenValue { .. } => "return p0.value();".to_owned(),
        HostFnBodyKind::RoundFunctor
        | HostFnBodyKind::RoundMonad
        | HostFnBodyKind::RoundPicker
        | HostFnBodyKind::RoundPolyThunk
        | HostFnBodyKind::RoundPolyUnitSlot => "return p0;".to_owned(),
        HostFnBodyKind::SupplyPacked => {
            let packed = java_nominal_type("testapi/types", "Packed", "Newtype");
            format!(r#"supplies++;
    var seed = new Object();
    Shapes.Fn1<Object, Integer> reader = value -> {{
      reads++;
      if (value != seed) throw new AssertionError("hidden seed");
      return 97;
    }};
    return new {packed}<>(new Shapes.Product<>(seed, reader));"#)
        }
        HostFnBodyKind::ObservePacked { .. } => "observations++; return observePacked.apply(p0);".to_owned(),
        HostFnBodyKind::StagedSecond { .. } => "return p1;".to_owned(),
        HostFnBodyKind::NestedCurriedRoundtrip { .. } => {
            "System.out.println(\"round host probe: \" + p0.apply(\"host-left\").apply(\"host-right\"));\n    return p0;".to_owned()
        }
        HostFnBodyKind::InvokeSubstitutedUnitCallback { .. } => {
            "return \"host/\" + p0.apply(new Shapes.Unit());".to_owned()
        }
        HostFnBodyKind::ReturnedForallUnit => {
            format!(
                "if (returnedForallProduced) {{\n      System.out.println(\"throw\");\n      throw new IllegalStateException(\"produce failed\");\n    }}\n    returnedForallProduced = true;\n    System.out.println(\"produce\");\n    return new {}() {{\n      @Override\n      public <KioPolyType_0> Shapes.Unit advance() {{\n        return new Shapes.Unit();\n      }}\n    }};",
                m.ret_type
            )
        }
        HostFnBodyKind::TraceUnit { text } => format!("System.out.println({text:?});"),
        HostFnBodyKind::ForallStageEffects => format!(
            "System.out.println(\"create\");\n    return new {}() {{\n      @Override\n      public <A> Shapes.Unit advance() {{\n        System.out.println(\"apply\");\n        return new Shapes.Unit();\n      }}\n    }};",
            m.ret_type
        ),
        HostFnBodyKind::StagedUnitCall => {
            "System.out.println(\"staged Unit host call\");".to_owned()
        }
        HostFnBodyKind::ApplyPoly { .. } => {
            "return p0.<String>advance().apply(\"rank-n\\n\");".to_owned()
        }
        HostFnBodyKind::MakePairStructural { .. } => {
            "return new Shapes.Product<>(p0, p1);".to_owned()
        }
        HostFnBodyKind::ProducePair { .. } => {
            "System.out.println(\"direct\");\n    return new Shapes.Product<>(7, \"direct-value\");".to_owned()
        }
        HostFnBodyKind::SumToString { .. } => {
            "return switch (p0) { case Shapes.Left(var value) -> String.valueOf(value); case Shapes.Right(var value) -> value; };".to_owned()
        }
        HostFnBodyKind::UnreachableI32Print { .. } => {
            "throw new RuntimeException(\"unreachable host function\");".to_owned()
        }
        HostFnBodyKind::Array { array, .. } => {
            let CanonicalKind::Array(op) = kind else {
                unreachable!("array host body must retain its canonical array operation")
            };
            render_array_body(
                op,
                &java_host_storage(java_host_binding(array, host_types)),
            )
        }
        _ => render_java_body(kind, m),
    }
}

fn unwrap_role_value(
    role: HostRoleRef,
    expression: &str,
    host_types: &[HostTypeBinding],
) -> String {
    match role.resolve(host_types).fixture {
        HostTypeFixture::SelectedRole(_) => format!("({expression}).value()"),
        HostTypeFixture::Role(_) => expression.to_owned(),
        other => unreachable!("Java role value resolved to non-role fixture {other:?}"),
    }
}

fn wrap_role_value(role: HostRoleRef, expression: &str, host_types: &[HostTypeBinding]) -> String {
    let binding = role.resolve(host_types);
    match binding.fixture {
        HostTypeFixture::SelectedRole(_) => {
            format!("new {}({expression})", java_selected_role_type(binding))
        }
        HostTypeFixture::Role(_) => expression.to_owned(),
        other => unreachable!("Java role value resolved to non-role fixture {other:?}"),
    }
}

fn wrap_return_role(body: String, role: HostRoleRef, host_types: &[HostTypeBinding]) -> String {
    let Some(expression) = body
        .strip_prefix("return ")
        .and_then(|body| body.strip_suffix(';'))
    else {
        unreachable!("a selected Java direct-role body has one return expression")
    };
    format!("return {};", wrap_role_value(role, expression, host_types))
}

fn render_selected_role_body(
    body: HostFnBodyKind,
    host_types: &[HostTypeBinding],
) -> Option<String> {
    let has_selected = |role: HostRoleRef| {
        matches!(
            role.resolve(host_types).fixture,
            HostTypeFixture::SelectedRole(_)
        )
    };
    match body {
        HostFnBodyKind::Print { string } if has_selected(string) => Some(format!(
            "System.out.print({});\n    System.out.flush();",
            unwrap_role_value(string, "p0", host_types)
        )),
        HostFnBodyKind::Eprint { string } if has_selected(string) => Some(format!(
            "System.err.print({});\n    System.err.flush();",
            unwrap_role_value(string, "p0", host_types)
        )),
        HostFnBodyKind::PrintI32 { value } if has_selected(value) => Some(format!(
            "System.out.print(String.valueOf({}));\n    System.out.flush();",
            unwrap_role_value(value, "p0", host_types)
        )),
        HostFnBodyKind::NumericToString { value, string }
            if has_selected(value) || has_selected(string) =>
        {
            let body = numeric_to_string_body(value.fixture.role())
                .replace("p0", &unwrap_role_value(value, "p0", host_types));
            Some(wrap_return_role(body, string, host_types))
        }
        HostFnBodyKind::Arithmetic { operation, number } if has_selected(number) => {
            let body = int_arith_body(operation, number.fixture.role())
                .replace("p0", &unwrap_role_value(number, "p0", host_types))
                .replace("p1", &unwrap_role_value(number, "p1", host_types));
            Some(wrap_return_role(body, number, host_types))
        }
        HostFnBodyKind::MakeToken { value_i32, .. } if has_selected(value_i32) => Some(format!(
            "return new TokenValue({});",
            unwrap_role_value(value_i32, "p0", host_types)
        )),
        HostFnBodyKind::TokenValue { value_i32, .. } if has_selected(value_i32) => Some(format!(
            "return {};",
            wrap_role_value(value_i32, "p0.value()", host_types)
        )),
        _ => None,
    }
}

/// Render a Java body for one canonical kind. Semantics mirror the other
/// runners' canonical bodies (wrap-at-width integer arithmetic, the
/// shortest-integer float formatting, ASCII stdin).
fn render_java_body(kind: &CanonicalKind, m: &TraitMethod) -> String {
    match kind {
        CanonicalKind::Print => "System.out.print(p0);\n    System.out.flush();".to_owned(),
        CanonicalKind::Eprint => "System.err.print(p0);\n    System.err.flush();".to_owned(),
        CanonicalKind::Exit => {
            "System.exit((int) Math.max(0, Math.min(125, (long) p0)));\n    return null;"
                .to_owned()
        }
        CanonicalKind::ReadAsciiLine => {
            let (v0, v1) = sum_ctors();
            format!(
                "String line = Driver.readLine();\n    if (line == null) {{\n      return new {v1}<>(new Shapes.Unit());\n    }}\n    for (int i = 0; i < line.length(); i++) {{\n      if (line.charAt(i) > 0x7f) {{\n        System.err.println(\"read_ascii_line: non-ASCII input\");\n        System.exit(1);\n      }}\n    }}\n    return new {v0}<>(line);"
            )
        }
        CanonicalKind::StringLen => "return p0.length();".to_owned(),
        CanonicalKind::StringSlice => {
            "if (p1 < 0 || p1 > p2 || p2 > p0.length()) {\n      throw new RuntimeException(\"string_slice: invalid range [\" + p1 + \", \" + p2 + \") for len \" + p0.length());\n    }\n    return p0.substring(p1, p2);"
                .to_owned()
        }
        CanonicalKind::StringCodeAt => {
            let (v0, v1) = sum_ctors();
            format!(
                "if (p1 < 0 || p1 >= p0.length()) {{\n      return new {v1}<>(new Shapes.Unit());\n    }}\n    return new {v0}<>((int) p0.charAt(p1));"
            )
        }
        CanonicalKind::StringConcat => "return p0 + p1;".to_owned(),
        CanonicalKind::StringEq => "return p0.equals(p1);".to_owned(),
        CanonicalKind::StringToInt => {
            let (v0, v1) = sum_ctors();
            format!(
                "if (!p0.matches(\"^[+-]?\\\\d+$\")) {{\n      return new {v1}<>(new Shapes.Unit());\n    }}\n    java.math.BigInteger n = new java.math.BigInteger(p0);\n    if (n.bitLength() > 31) {{\n      return new {v1}<>(new Shapes.Unit());\n    }}\n    return new {v0}<>(n.intValue());"
            )
        }
        CanonicalKind::BoolToString => "return String.valueOf(p0);".to_owned(),
        CanonicalKind::PrintI32 => {
            "System.out.print(String.valueOf(p0));\n    System.out.flush();".to_owned()
        }
        CanonicalKind::NumericToString { kind } => numeric_to_string_body(kind),
        CanonicalKind::Arith { op, kind } => int_arith_body(op, kind),
        CanonicalKind::FloatArith { op, .. } => float_arith_body(op),
        CanonicalKind::Cmp { cmp, kind } => cmp_body(cmp, kind),
        CanonicalKind::Loop => render_loop_body(m),
        CanonicalKind::LoopReentry => {
            "class Driver {\n      r run(s state) {\n        while (true) {\n          switch (p0.apply(new Shapes.Product<>(this::run, state))) {\n            case Shapes.Left(var next) -> state = next;\n            case Shapes.Right(var result) -> { return result; }\n          }\n        }\n      }\n    }\n    return new Driver().run(p1);".to_owned()
        }
        CanonicalKind::Array(_) => unreachable!("array bodies need their exact host declaration"),
        CanonicalKind::MakeScalar => {
            "java.util.Map<String, Object> s = new java.util.HashMap<>();\n    switch (p1) {\n      case \"I32\", \"Int\" -> { s.put(\"k\", \"i32\"); s.put(\"v\", Integer.parseInt(p0)); }\n      case \"F64\", \"F32\" -> { s.put(\"k\", \"f64\"); s.put(\"v\", Double.valueOf(p0)); }\n      case \"String\", \"Str\" -> { s.put(\"k\", \"str\"); s.put(\"v\", p0); }\n      case \"Bool\" -> { s.put(\"k\", \"bool\"); s.put(\"v\", p0.equals(\"t\")); }\n      default -> throw new RuntimeException(\"make_scalar: unknown representation key \" + p1);\n    }\n    return s;"
                .to_owned()
        }
        CanonicalKind::ScalarOf { kind } => format!(
            "java.util.Map<String, Object> s = new java.util.HashMap<>();\n    s.put(\"k\", \"{kind}\");\n    s.put(\"v\", p0);\n    return s;"
        ),
        CanonicalKind::ScalarAs { kind } => {
            let (v0, v1) = sum_ctors();
            let project = match kind.as_str() {
                "i32" => "((Number) __m.get(\"v\")).intValue()",
                "f64" => "((Number) __m.get(\"v\")).doubleValue()",
                "str" => "(String) __m.get(\"v\")",
                "bool" => "(Boolean) __m.get(\"v\")",
                _ => "__m.get(\"v\")",
            };
            format!(
                "java.util.Map<?, ?> __m = (java.util.Map<?, ?>) p0;\n    if (\"{kind}\".equals(__m.get(\"k\"))) {{\n      return new {v1}<>({project});\n    }}\n    return new {v0}<>(new Shapes.Unit());"
            )
        }
        CanonicalKind::ScalarIsTrue => {
            "return Boolean.TRUE.equals(((java.util.Map<?, ?>) p0).get(\"v\"));".to_owned()
        }
        CanonicalKind::Custom => format!(
            "throw new RuntimeException(\"kio-test-runner-java: no canonical impl for host fn `{}`\");",
            m.name
        ),
    }
}

fn numeric_to_string_body(kind: &str) -> String {
    match kind {
        "f32" => "return Driver.floatToString((double) p0);".to_owned(),
        "f64" => "return Driver.floatToString(p0);".to_owned(),
        // u64 / i128 / u128 arrive as BigInteger.
        "i128" | "u128" | "u64" => "return p0.toString();".to_owned(),
        _ => "return String.valueOf(p0);".to_owned(),
    }
}

fn int_arith_body(op: &str, kind: &str) -> String {
    // BigInteger widths: compute exactly, wrap to the role's width.
    if matches!(kind, "i128" | "u128" | "u64") {
        let signed = kind.starts_with('i');
        let bits = if kind == "u64" { 64 } else { 128 };
        let bigop = match op {
            "add" => "add(p1)".to_owned(),
            "sub" => "subtract(p1)".to_owned(),
            "mul" => "multiply(p1)".to_owned(),
            "div" => {
                return format!(
                    "return Driver.wrapInt(Driver.truncDiv(p0, p1), {bits}, {signed});"
                );
            }
            "mod" => {
                return format!(
                    "return Driver.wrapInt(Driver.truncMod(p0, p1), {bits}, {signed});"
                );
            }
            _ => "add(p1)".to_owned(),
        };
        return format!("return Driver.wrapInt(p0.{bigop}, {bits}, {signed});");
    }
    let sym = match op {
        "add" => "+",
        "sub" => "-",
        "mul" => "*",
        "div" => "/",
        "mod" => "%",
        _ => "+",
    };
    // Java's fixed-width int / long wrap natively and `/` `%` truncate;
    // the narrower widths re-narrow the widened result, and the
    // unsigned-in-wider-signed widths mask to the role's modulus.
    match kind {
        "i8" => format!("return (byte) (p0 {sym} p1);"),
        "i16" => format!("return (short) (p0 {sym} p1);"),
        "i32" => format!("return p0 {sym} p1;"),
        "i64" => format!("return p0 {sym} p1;"),
        "u8" => format!("return (short) ((p0 {sym} p1) & 0xFF);"),
        "u16" => format!("return (p0 {sym} p1) & 0xFFFF;"),
        "u32" => format!("return (p0 {sym} p1) & 0xFFFFFFFFL;"),
        _ => format!("return p0 {sym} p1;"),
    }
}

fn float_arith_body(op: &str) -> String {
    let sym = match op {
        "add" => "+",
        "sub" => "-",
        "mul" => "*",
        "div" => "/",
        _ => "+",
    };
    format!("return p0 {sym} p1;")
}

fn cmp_body(cmp: &str, kind: &str) -> String {
    if matches!(kind, "i128" | "u128" | "u64") {
        let pred = match cmp {
            "eq" => "== 0",
            "lt" => "< 0",
            "leq" | "le" => "<= 0",
            "gt" => "> 0",
            "geq" | "ge" => ">= 0",
            _ => "== 0",
        };
        return format!("return p0.compareTo(p1) {pred};");
    }
    if cmp == "eq" {
        let primitive_accessor = match kind {
            "i8" => Some("byteValue"),
            "i16" | "u8" => Some("shortValue"),
            "i32" | "u16" => Some("intValue"),
            "i64" | "u32" => Some("longValue"),
            "f32" => Some("floatValue"),
            "f64" => Some("doubleValue"),
            _ => None,
        };
        if let Some(accessor) = primitive_accessor {
            return format!("return p0.{accessor}() == p1.{accessor}();");
        }
    }
    let sym = match cmp {
        "eq" => "==",
        "lt" => "<",
        "leq" | "le" => "<=",
        "gt" => ">",
        "geq" | "ge" => ">=",
        _ => "==",
    };
    format!("return p0 {sym} p1;")
}

/// `loop`: drive the typed step callback until it returns the exit arm.
fn render_loop_body(m: &TraitMethod) -> String {
    let cbret = m
        .where_clause
        .strip_prefix("__cbret=")
        .unwrap_or(&m.ret_type)
        .to_owned();
    format!(
        "class LoopState {{\n      s state = p1;\n      r result;\n      boolean done;\n      void accept({cbret} next) {{\n        switch (next) {{\n          case Shapes.Left(var value) -> state = value;\n          case Shapes.Right(var value) -> {{ result = value; done = true; }}\n        }}\n      }}\n    }}\n    LoopState state = new LoopState();\n    while (!state.done) {{\n      state.accept(p0.apply(state.state));\n    }}\n    return state.result;"
    )
}

fn render_array_body(op: &ArrayOp, storage: &str) -> String {
    // The external host owns the concrete carrier. Its generated exact-QTN
    // marker stays public while this witness unwraps only its own carrier.
    let recv = format!(
        "KioRunnerArray<KioCallType_0> carrier = (KioRunnerArray<KioCallType_0>) {storage}.toNative(p0);\n    java.util.ArrayList<KioCallType_0> a = carrier.value();\n    "
    );
    match op {
        ArrayOp::MakeEmpty => format!(
            "return {storage}.fromNative(new KioRunnerArray<>(new java.util.ArrayList<>()));"
        ),
        ArrayOp::MakeFilled => format!(
            "if (p0 < 0) {{\n      throw new RuntimeException(\"array_make_filled: negative size \" + p0);\n    }}\n    java.util.ArrayList<KioCallType_0> a = new java.util.ArrayList<>();\n    for (int i = 0; i < p0; i++) {{\n      a.add(p1);\n    }}\n    return {storage}.fromNative(new KioRunnerArray<>(a));"
        ),
        ArrayOp::Len => format!("{recv}return a.size();"),
        ArrayOp::Get => format!(
            "{recv}if (p1 < 0 || p1 >= a.size()) {{\n      throw new RuntimeException(\"array_get: index \" + p1 + \" out of bounds (len \" + a.size() + \")\");\n    }}\n    return a.get(p1);"
        ),
        ArrayOp::Set => format!(
            "{recv}if (p1 < 0 || p1 >= a.size()) {{\n      throw new RuntimeException(\"array_set: index \" + p1 + \" out of bounds (len \" + a.size() + \")\");\n    }}\n    a.set(p1, p2);"
        ),
        ArrayOp::Push => format!("{recv}a.add(p1);"),
        ArrayOp::PopBack => {
            let (v0, v1) = sum_ctors();
            format!(
                "{recv}if (a.isEmpty()) {{\n      return new {v1}<>(new Shapes.Unit());\n    }}\n    return new {v0}<>(a.remove(a.size() - 1));"
            )
        }
        ArrayOp::Swap => format!(
            "{recv}if (p1 < 0 || p1 >= a.size() || p2 < 0 || p2 >= a.size()) {{\n      throw new RuntimeException(\"array_swap: index out of bounds (len \" + a.size() + \")\");\n    }}\n    KioCallType_0 tmp = a.get(p1);\n    a.set(p1, a.get(p2));\n    a.set(p2, tmp);"
        ),
        ArrayOp::Clear => format!("{recv}a.clear();"),
        ArrayOp::Clone => format!(
            "{recv}return {storage}.fromNative(new KioRunnerArray<>(new java.util.ArrayList<>(a)));"
        ),
    }
}

fn javac_command() -> &'static str {
    "javac"
}

fn java_command() -> Command {
    // The JVM can select ASCII for redirected streams even with UTF-8 file I/O.
    let mut command = Command::new("java");
    command.args(["-Dstdout.encoding=UTF-8", "-Dstderr.encoding=UTF-8"]);
    command
}

fn temp_dir(label: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = env::temp_dir().join(format!(
        "kio-test-runner-java-{label}-{}-{nanos}",
        process::id()
    ));
    fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_selects_the_java_source_root_even_for_a_package_named_src_main_java() {
        let root = temp_dir("source-root").unwrap();
        let identity = ArtifactIdentity {
            package_name: "library".into(),
            namespace: "src.main.java".into(),
        };
        let direct = root.join("src/main/java");
        let maven = direct.join("src/main/java");
        for dir in [&direct, &maven] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("Library.java"), "").unwrap();
            fs::write(dir.join("LibraryHost.java"), "").unwrap();
        }
        assert_eq!(emitted_package(&root, &identity).unwrap().ns_dir, direct);
        fs::write(root.join("pom.xml"), "<project/>").unwrap();
        assert_eq!(emitted_package(&root, &identity).unwrap().ns_dir, maven);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn java_driver_streams_use_utf8_independently_of_locale() {
        let command = java_command();
        for stream in ["stdout", "stderr"] {
            let option = format!("-D{stream}.encoding=UTF-8");
            assert!(
                command.get_args().any(|arg| arg == option.as_str()),
                "{option}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn native_input_admission_counts_copied_packages_and_driver() {
        use compiler_admission::{CompilerAdmission, NATIVE_INPUT_PRECAUTION_BYTES as LIMIT};
        for (bytes, expected) in [(4, "ordinary"), (LIMIT - 1, "native")] {
            for coexist in [false, true] {
                let root = temp_dir("native-input").unwrap();
                let identities = [
                    ArtifactIdentity {
                        package_name: "first".to_owned(),
                        namespace: "first".into(),
                    },
                    ArtifactIdentity {
                        package_name: "second".to_owned(),
                        namespace: "second".into(),
                    },
                ];
                let count = if coexist { 2 } else { 1 };
                for (index, identity) in identities[..count].iter().enumerate() {
                    let namespace = &identity.namespace;
                    let ns_dir = root.join(namespace);
                    fs::create_dir_all(&ns_dir).unwrap();
                    let package_bytes =
                        bytes / count as u64 + if index == 0 { bytes % count as u64 } else { 0 };
                    let handle = handle_name(&identity.package_name);
                    fs::write(
                        ns_dir.join(format!("{handle}.java")),
                        vec![b' '; package_bytes as usize - 1],
                    )
                    .unwrap();
                    fs::write(ns_dir.join(format!("{handle}Host.java")), b" ").unwrap();
                }
                let observer = compiler_observer::admission_probe(&root);
                let admission = CompilerAdmission::shared(root.join("schedule"), 4).unwrap();
                let compiler = class_cache::JavaCompiler::direct(admission, observer);
                let error = if coexist {
                    run_coexist(&root, &identities[0], &root, &identities[1], &compiler)
                        .unwrap_err()
                } else {
                    let runner = JavaRunner {
                        compiler,
                        protocol: RunnerProtocol::CompileOnly,
                        identity: identities[0].clone(),
                    };
                    runner
                        .execute_artifact(&root, &runner.host_api(), RunnerProtocol::CompileOnly)
                        .unwrap_err()
                };
                let classes = fs::read_to_string(root.join("admission-probe.classes")).unwrap();
                // Failed javac intentionally preserves its build dir for diagnostics.
                let build = PathBuf::from(
                    fs::read_to_string(root.join("admission-probe.dirs"))
                        .unwrap()
                        .trim(),
                );
                // The observer's PWD can resolve a symlink in the temporary root.
                assert_eq!(
                    build.canonicalize().unwrap().parent().unwrap(),
                    env::temp_dir().canonicalize().unwrap()
                );
                assert!(
                    build
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("kio-test-runner-java-")
                );
                fs::remove_dir_all(build).unwrap();
                fs::remove_dir_all(root).unwrap();
                assert!(error.contains("exit status: 94"), "{error}");
                assert_eq!(
                    classes.lines().collect::<Vec<_>>(),
                    [expected],
                    "coexist={coexist}"
                );
            }
        }
    }

    #[test]
    fn javac_uses_the_shared_outer_observer_shape() {
        let observer = CompilerObserver::for_test("observe");
        let command = javac_compile_command(&observer, &[]);
        assert_eq!(command.get_program(), "observe");
        assert_eq!(command.get_args().collect::<Vec<_>>(), [javac_command()]);
        let tuned = javac_compile_command(&observer, class_cache::SERIAL_GC);
        assert_eq!(
            tuned.get_args().collect::<Vec<_>>(),
            ["javac", "-J-XX:+UseSerialGC"]
        );
        assert!(
            !java_command()
                .get_args()
                .any(|arg| arg == "-J-XX:+UseSerialGC")
        );
    }

    #[test]
    fn main_call_uses_the_exact_declaring_module() {
        assert_eq!(java_main_call("main"), "    pkg.main.main();\n");
        assert_eq!(
            java_main_call("testapi/main"),
            "    pkg.testapi.main.main();\n"
        );
        assert_eq!(java_main_call("prog"), "    pkg.prog.main();\n");
        assert_eq!(java_main_call("api"), "    pkg.api.main();\n");
    }

    #[test]
    fn export_driver_uses_source_owned_facade_selectors() {
        let body = render_export_driver(
            ExportDriver::NewtypeVisibilityFacade,
            "pkg.testapi",
            true,
            &[],
        )
        .expect("driver");
        assert!(body.contains("pkg.testapi.types.makeA"));
        assert!(body.contains("new Shapes.Testapi.Types.ConstructorOnly("));
        assert_eq!(
            java_structural_type("Product", &["A", "B", "C"]),
            "Shapes.Product<A, Shapes.Product<B, C>>"
        );
        assert_eq!(
            java_sum_value(3, 2, "value"),
            "new Shapes.Right<>(new Shapes.Right<>(value))"
        );
        assert_eq!(
            java_sum_payload_match("value", 2),
            "switch (value) { case Shapes.Left(var item) -> item.toString(); case Shapes.Right(var item) -> item; }"
        );
        assert_eq!(java_product_field("value", 0, 3), "value.left()");
        assert_eq!(java_product_field("value", 1, 3), "value.right().left()");
        assert_eq!(java_product_field("value", 2, 3), "value.right().right()");
        assert_eq!(
            java_staged_product_values(3),
            "    Integer callbackArg2 = 2;\n    var callbackArg1 = new Shapes.Product<>(1, callbackArg2);\n    var callbackArg0 = new Shapes.Product<>(0, callbackArg1);\n"
        );
    }

    #[test]
    fn public_word_names_driver_pins_affixes_and_nested_selectors() {
        let body =
            render_export_driver(ExportDriver::PublicWordNames, "pkg", false, &[]).expect("driver");
        for literal in [
            "pkg.wordApi.readWord()",
            "pkg.wordApi._readWord()",
            "pkg.wordApi.readWord_()",
            "pkg.wordApi._readWord_()",
            "pkg.wordApi.readWord__()",
            "Shapes.WordApi.WordNodes._WordBox__.of(55)",
            "Shapes.WordApi.WordNodes._WordBox__.value(boxed)",
            "wordNodes.keepWord(66)",
            "wordApi.keepPair(",
            "value(pair.left())",
            "value(pair.right())",
        ] {
            assert!(body.contains(literal), "{body}");
        }
    }

    #[test]
    fn existential_newtype_driver_uses_exact_generic_sam_instances() {
        let contract = RunnerProtocol::NewtypeVisibilityFacade.contract();
        let body = render_export_driver(
            ExportDriver::NewtypeVisibilityFacade,
            "pkg.testapi",
            true,
            contract.host_types,
        )
        .expect("newtype visibility driver");
        let unit_opener = "Shapes.Callbacks.ExistentialUnitOpeningInput";
        let empty_opener = "Shapes.Callbacks.ExistentialEmptyOpeningInput";

        assert!(
            body.contains(&format!("new {unit_opener}<Object>()")),
            "{body}"
        );
        assert!(
            body.contains(
                "@Override public <U> Shapes.Fn1<U, Object> advance() { return value -> 89; }"
            ),
            "{body}"
        );
        assert!(
            body.contains(&format!(
                "new {empty_opener}<Shapes.Fn1<Shapes.Unit, Object>>()"
            )),
            "{body}"
        );
        assert!(
            body.contains("@Override public <U> Shapes.Fn1<Shapes.Unit, Object> advance() { return _unit -> 90; }"),
            "{body}"
        );
        assert!(!body.contains("var openUnit = value ->"), "{body}");
        assert!(!body.contains("var openEmpty = _unit ->"), "{body}");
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

        let method = java_canonical_method(&binding, &[]);
        assert_eq!(method.name, "notLoop");
    }

    #[test]
    fn nominal_paths_use_independent_readable_and_bounded_identities() {
        assert_eq!(java_module_selector("class", false), "class_");
        let owners = ["native", "native_", "clone"].map(str::to_owned).into();
        let names = java_owner_names(&owners, "App");
        assert_eq!(names["native"].0, "native__");
        assert_eq!(names["native_"].0, "native_");
        assert_eq!(names["clone"].0, "clone_");
        assert_eq!(java_module_selector("java", true), "java_");
        assert_eq!(java_module_selector("java", false), "java");
        assert_eq!(java_module_selector("testapi", true), "testapi");
        assert_eq!(
            java_nominal_type("api/types", "Pick_first", "Newtype"),
            "Shapes.Api.Types.PickFirst"
        );
        assert_eq!(
            java_nominal_type("api/api", "Storage", "Host"),
            "Shapes.Api.Api_.Storage"
        );
        assert_eq!(
            java_nominal_type("java/class", "Shapes", "Newtype"),
            "Shapes.Java.Class.Shapes_"
        );
        assert_eq!(
            java_nominal_type("foo_bar", "Foo_bar", "Newtype"),
            "Shapes.FooBar.FooBar_"
        );
        assert_eq!(
            java_nominal_type("api", "Kiomodule_types", "Newtype"),
            "Shapes.Api.KiomoduleTypes"
        );
        assert_eq!(
            java_nominal_type("contacts", "Contact_id", "Newtype"),
            "Shapes.Contacts.ContactId"
        );
        assert_eq!(
            java_nominal_type(&"a".repeat(231), "Box", "Host"),
            format!("Shapes.A{}.Bo", "a".repeat(230))
        );
    }

    #[test]
    fn higher_kinded_fixture_names_the_exact_nominal_constructor() {
        let contract = RunnerProtocol::HostFunctorDictRoundtrip.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::RoundFunctor))
            .expect("round-functor binding");
        let method = java_method(binding, contract.host_types);
        let expected =
            "Shapes.Apply1<Shapes.Testapi.Types.Functor<String>, Shapes.Testapi.Types.Box<String>>";

        assert_eq!(method.arg_types, [expected]);
        assert_eq!(method.ret_type, expected);
    }

    #[test]
    fn rank_n_fixture_pins_the_exact_generic_sam_api() {
        let contract = RunnerProtocol::HostRanknRoundtrip.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::ApplyPoly { .. }))
            .expect("apply-poly binding");
        let method = java_method(binding, contract.host_types);

        assert_eq!(method.arg_types, ["Shapes.Callbacks.ApplyPolyF"]);
        assert_eq!(method.ret_type, "String");
        assert!(!method.arg_types[0].contains("Object"));
    }

    #[test]
    fn returned_forall_fixture_uses_the_exact_generic_sam_wrapper() {
        let contract = RunnerProtocol::ReturnedForallCallByValue.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::ReturnedForallUnit))
            .expect("returned-forall binding");
        let method = java_method(binding, contract.host_types);
        let expected = "Shapes.Callbacks.ProduceResult<Shapes.Unit>";

        assert_eq!(method.ret_type, expected);
        let body = render_java_body_for_binding(
            binding,
            &canonical_kind(binding.body),
            &method,
            contract.host_types,
        );
        assert!(body.contains(&format!("return new {expected}()")), "{body}");
        assert!(
            body.contains("public <KioPolyType_0> Shapes.Unit advance()"),
            "{body}"
        );
        assert!(body.contains("return new Shapes.Unit();"), "{body}");
    }

    #[test]
    fn coexist_fixture_implements_both_exact_host_type_adapters() {
        let host = render_coexist_host(
            "HostA",
            "pkg_alpha",
            "PkgAlpha",
            "first: ",
            RunnerProtocol::Coexist.contract(),
        );

        assert!(
            host.contains("implements pkg_alpha.PkgAlphaHost<Integer, String>"),
            "{host}"
        );
        assert!(host.contains("i32FromKio"), "{host}");
        assert!(host.contains("stringToKio"), "{host}");
        assert!(host.contains("void print(String p0)"), "{host}");
    }

    #[test]
    fn facade_selector_protocol_allocates_colliding_owner_names() {
        let owners = java_callable_owners(RunnerProtocol::FacadeSelectorCollisions.contract());
        let names = java_owner_names(&owners, "FfiFacadeSelectorCollisions");
        assert_eq!(
            names["testapi/foo/bar"],
            ("testapiFooBar".into(), "TestapiFooBar".into())
        );
        assert_eq!(
            names["testapi/foo_bar"],
            ("testapiFooBar_".into(), "TestapiFooBar_".into())
        );
    }

    #[test]
    fn export_drivers_use_generic_curried_functions_and_grouped_products() {
        let nested_contract = RunnerProtocol::NestedCurriedRoundtrip.contract();
        let nested = render_export_driver(
            ExportDriver::NestedCurriedRoundtrip,
            "pkg.testapi",
            true,
            nested_contract.host_types,
        )
        .expect("nested-curried driver");
        assert!(
            nested.contains("Shapes.Fn1<String, Shapes.Fn1<String, String>> join"),
            "{nested}"
        );

        let alias_contract = RunnerProtocol::ModuleAliasScopeCollision.contract();
        let alias = render_export_driver(
            ExportDriver::ModuleAliasScopeCollision,
            "pkg.testapi",
            true,
            alias_contract.host_types,
        )
        .expect("module-alias driver");
        assert!(alias.contains("consume(aValue)"), "{alias}");
        assert!(alias.contains("consume(bValue)"), "{alias}");
    }

    #[test]
    fn string_code_at_boxes_the_integer_codepoint() {
        let protocol = RunnerProtocol::ALL
            .iter()
            .copied()
            .find(|protocol| {
                protocol
                    .contract()
                    .host_fns
                    .iter()
                    .any(|binding| matches!(binding.body, HostFnBodyKind::StringCodeAt { .. }))
            })
            .expect("a protocol with string-code-at");
        let contract = protocol.contract();
        let binding = contract
            .host_fns
            .iter()
            .find(|binding| matches!(binding.body, HostFnBodyKind::StringCodeAt { .. }))
            .expect("string-code-at binding");
        let method = java_method(binding, contract.host_types);
        let body = render_java_body_for_binding(
            binding,
            &canonical_kind(binding.body),
            &method,
            contract.host_types,
        );

        assert!(body.contains("<>((int) p0.charAt(p1))"), "{body}");
        assert!(!body.contains("<>(p0.charAt(p1))"), "{body}");
    }

    #[test]
    fn numeric_comparisons_use_primitive_value_semantics() {
        for (kind, accessor) in [
            ("i8", "byteValue"),
            ("i16", "shortValue"),
            ("i32", "intValue"),
            ("i64", "longValue"),
            ("u8", "shortValue"),
            ("u16", "intValue"),
            ("u32", "longValue"),
            ("f32", "floatValue"),
            ("f64", "doubleValue"),
        ] {
            assert_eq!(
                cmp_body("eq", kind),
                format!("return p0.{accessor}() == p1.{accessor}();"),
                "{kind} equality must compare the boxed role's primitive value"
            );
        }

        for kind in ["i128", "u64", "u128"] {
            assert_eq!(
                cmp_body("eq", kind),
                "return p0.compareTo(p1) == 0;",
                "{kind} equality must retain BigInteger value comparison"
            );
        }

        assert_eq!(cmp_body("lt", "i32"), "return p0 < p1;");
        assert_eq!(cmp_body("leq", "f64"), "return p0 <= p1;");
    }

    #[test]
    fn float_formatting_only_narrows_values_in_the_long_range() {
        let protocol = RunnerProtocol::TestApiFloatF32F64;
        let driver = build_driver_source(
            &java_host_api_for_protocol(protocol),
            protocol,
            &EmittedPackage {
                namespace: "float_fixture".to_owned(),
                handle: "FloatFixture".to_owned(),
                ns_dir: PathBuf::new(),
            },
        );
        assert!(
            driver.contains("value == Math.rint(value) && value >= -0x1.0p63 && value < 0x1.0p63"),
            "the integral rendering path must exclude saturating long casts"
        );
        assert!(driver.contains("return Double.toString(value);"));
        assert_eq!(
            numeric_to_string_body("f32"),
            "return Driver.floatToString((double) p0);"
        );
        assert_eq!(
            numeric_to_string_body("f64"),
            "return Driver.floatToString(p0);"
        );
        assert_eq!(numeric_to_string_body("i64"), "return String.valueOf(p0);");
    }
}
