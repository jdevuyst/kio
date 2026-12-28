//! `kio-test-runner-python` — imports the Python module emitted by
//! `kio build python`, synthesizes the selected protocol host object, and
//! runs the protocol's fixed export driver.
//!
//! The corpus harness supplies the package's artifact namespace
//! independently of emitted source. The runner uses it to address
//! `src/<namespace>/__init__.py` and the `create` factory per
//! `specs/backends/python.md` § Output layout; it does not scan the
//! output directory or inspect package source (`.kio` / `.pkg.kio`).
//! The host API it drives still comes entirely from the **protocol**
//! (`--protocol <name>`): one complete named host and execution contract,
//! rendered in Python.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};

#[path = "../shared/artifact_identity.rs"]
mod artifact_identity;
#[path = "../shared/host_api.rs"]
#[allow(dead_code)]
mod host_api;
#[path = "../shared/protocol.rs"]
#[allow(dead_code)]
mod protocol;
#[path = "../shared/runner.rs"]
mod runner;

use artifact_identity::{ArtifactIdentity, ArtifactIdentityArgs};
use host_api::HostApi;
use protocol::{
    ExportDriver, HostFnBinding, HostFnBodyKind, HostTypeBinding, HostTypeFixture,
    NUMERIC_LITERAL_SAMPLES, NumericLiteralExpected, ProtocolExecution, RunnerProtocol,
    WIDE_CALLABLE_SLOT_COUNT,
};
use runner::{EXIT_RUNTIME_FAILURE, EXIT_USAGE, TestRunner};

fn callable_name(source: &str) -> String {
    let mut name = source.to_owned();
    const KEYWORDS: &[&str] = &[
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
        "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
        "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
        "try", "while", "with", "yield",
    ];
    if KEYWORDS.contains(&name.trim_end_matches('_')) {
        name.push('_');
    }
    name
}

fn return_selector(source: &str) -> String {
    if !source.ends_with('_') && callable_name(source) != source {
        format!("{source}_")
    } else {
        source.to_owned()
    }
}

fn facade_module_selector(source: &str, _root: bool) -> String {
    return_selector(source)
}

fn facade_type_selector(source: &str) -> String {
    return_selector(&host_api::host_name_core(source))
}

// Build the fixed protocol's own host tree without consulting generated output.
fn host_paths(host: &HostApi) -> std::collections::BTreeMap<(String, String), (String, String)> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut scopes: BTreeMap<String, BTreeSet<(bool, String, String)>> = BTreeMap::new();
    for function in &host.functions {
        let mut parent = String::new();
        for segment in function
            .identity
            .module
            .split('/')
            .filter(|part| !part.is_empty())
        {
            let owner = if parent.is_empty() {
                segment.to_owned()
            } else {
                format!("{parent}/{segment}")
            };
            scopes.entry(parent.clone()).or_default().insert((
                true,
                owner.clone(),
                segment.to_owned(),
            ));
            parent = owner;
        }
        scopes.entry(parent.clone()).or_default().insert((
            false,
            format!("{}:{}", parent, function.identity.leaf),
            function.identity.leaf.clone(),
        ));
    }
    let mut names = BTreeMap::new();
    for (_, members) in scopes {
        let preferred: BTreeSet<_> = members
            .iter()
            .map(|(_, _, leaf)| return_selector(leaf))
            .collect();
        let mut used = BTreeSet::new();
        let mut ordered = members.into_iter().collect::<Vec<_>>();
        ordered.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut deferred = Vec::new();
        for (module, id, leaf) in ordered {
            let name = return_selector(&leaf);
            if used.insert(name.clone()) {
                names.insert((module, id), name);
            } else {
                deferred.push((module, id, name));
            }
        }
        for (module, id, base) in deferred {
            let mut name = format!("{base}_");
            while preferred.contains(&name) || used.contains(&name) {
                name.push('_');
            }
            used.insert(name.clone());
            names.insert((module, id), name);
        }
    }
    host.functions
        .iter()
        .map(|function| {
            let identity = &function.identity;
            let mut owner = String::new();
            let mut path = Vec::new();
            for segment in identity.module.split('/').filter(|part| !part.is_empty()) {
                if !owner.is_empty() {
                    owner.push('/');
                }
                owner.push_str(segment);
                path.push(names[&(true, owner.clone())].clone());
            }
            let leaf = names[&(false, format!("{}:{}", identity.module, identity.leaf))].clone();
            (
                (identity.module.clone(), identity.leaf.clone()),
                (path.join("."), leaf),
            )
        })
        .collect()
}

const USAGE: &str = "\
Usage: kio-test-runner-python --package-name <name> [options] <output-dir>
       kio-test-runner-python --protocol coexist --package-name <first>
           --package-name <second> [options] <first-dir> <second-dir>

Import and run the Python module emitted by `kio build python`.

Arguments:
  <output-dir>   Directory containing the Python package module
                 (`src/<ns>/__init__.py`) emitted by `kio build python`.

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
  -h, --help      Show this help and exit.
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

    let expected_packages = if protocol == RunnerProtocol::Coexist {
        2
    } else {
        1
    };
    let identities = match identity_args.resolve("python", expected_packages) {
        Ok(identities) => identities,
        Err(e) => {
            eprintln!("error: {e}");
            return EXIT_USAGE;
        }
    };

    // The coexist protocol is the one two-artifact protocol: exactly two
    // positional output dirs; every other protocol takes exactly one.
    if protocol == RunnerProtocol::Coexist {
        let (a, b) = match positional.as_slice() {
            [a, b] => (Path::new(*a), Path::new(*b)),
            _ => {
                eprintln!("error: --protocol coexist takes exactly two <output-dir> arguments");
                return EXIT_USAGE;
            }
        };
        return match run_coexist(a, &identities[0], b, &identities[1]) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("error: executing coexist artifacts: {e}");
                EXIT_RUNTIME_FAILURE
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

    PythonRunner {
        protocol,
        identity: identities.into_iter().next().unwrap(),
    }
    .run(dir, protocol)
}

/// The `coexist` protocol's two-artifact execution: one Python process
/// imports both emitted modules and interleaves calls through
/// per-package prefixing hosts (`shared/protocol.rs` § The coexist
/// protocol).
fn run_coexist(
    dir_a: &Path,
    identity_a: &ArtifactIdentity,
    dir_b: &Path,
    identity_b: &ArtifactIdentity,
) -> Result<i32, String> {
    let module_a = package_py_module(dir_a, &identity_a.namespace)?;
    let module_b = package_py_module(dir_b, &identity_b.namespace)?;
    let (stem_a, stem_b) = (&identity_a.namespace, &identity_b.namespace);
    if stem_a == stem_b {
        return Err(format!(
            "coexist requires two distinct package namespaces; both artifacts are `{stem_a}`"
        ));
    }
    let script = format!(
        r#"import importlib.util
import sys
import types

def _load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    spec.loader.exec_module(mod)

_load({path_a}, "kio_coexist_first")
_load({path_b}, "kio_coexist_second")
from kio_coexist_first import create as create_first
from kio_coexist_second import create as create_second

def _host(prefix):
    def _print(s):
        sys.stdout.write(prefix + s)
        return None
    host = types.SimpleNamespace(greeter=types.SimpleNamespace(print=_print))
    host.string_to_kio = host.string_from_kio = lambda value: value
    host.i32_to_kio = host.i32_from_kio = lambda value: value
    return host

def _pair(pkg, label):
    q = getattr(pkg.greeter, {main_selector}).pair()
    sys.stdout.write(label + " pair: " + str(q["left"]) + " " + str(q["right"]) + "\n")

_pa = create_first(_host("first: "))
_pb = create_second(_host("second: "))
getattr(_pa.greeter, {main_selector}).main()
getattr(_pb.greeter, {main_selector}).main()
getattr(_pa.greeter, {main_selector}).main()
_pair(_pa, "first")
_pair(_pb, "second")
_pair(_pa, "first")
"#,
        path_a = python_string_literal(&module_a.display().to_string()),
        path_b = python_string_literal(&module_b.display().to_string()),
        main_selector = python_string_literal(&facade_module_selector("main", false)),
    );
    run_driver(&script)
}

fn driver_command(script: &str) -> Command {
    let mut command = Command::new(python_command());
    command
        .env("PYTHONIOENCODING", "utf-8")
        .arg("-c")
        .arg(script);
    command
}

fn run_driver(script: &str) -> Result<i32, String> {
    let mut child = driver_command(script)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("spawning {}: {e}", python_command()))?;
    let status = child
        .wait()
        .map_err(|e| format!("waiting for {}: {e}", python_command()))?;
    Ok(status.code().unwrap_or(EXIT_RUNTIME_FAILURE))
}

struct PythonRunner {
    protocol: RunnerProtocol,
    identity: ArtifactIdentity,
}

impl TestRunner for PythonRunner {
    fn host_api(&self) -> HostApi {
        host_api::dynamic_host_api(self.protocol.contract())
    }

    fn execute_artifact(
        &self,
        output_dir: &Path,
        host_api: &HostApi,
        protocol: RunnerProtocol,
    ) -> Result<i32, String> {
        let package_module = package_py_module(output_dir, &self.identity.namespace)?;
        let script = build_driver_script_with_host(&package_module, host_api, protocol);
        run_driver(&script)
    }
}

#[cfg(test)]
fn build_driver_script(package_module: &Path, protocol: RunnerProtocol) -> String {
    let host_api = host_api::dynamic_host_api(protocol.contract());
    build_driver_script_with_host(package_module, &host_api, protocol)
}

fn build_driver_script_with_host(
    package_module: &Path,
    host_api: &HostApi,
    protocol: RunnerProtocol,
) -> String {
    let host_items = host_items_literal(host_api, protocol);
    if protocol == RunnerProtocol::RustCallbackAliases {
        return "raise RuntimeError('rust-callback-aliases tests the Rust public naming contract only')\n".to_owned();
    }
    let host_types = host_types_literal(protocol.contract().host_types, host_api);
    let driver = python_driver(protocol);
    let mut numeric_literal_checks = String::new();
    if protocol == RunnerProtocol::NumericLiteralValues {
        for (leaf, expected) in NUMERIC_LITERAL_SAMPLES {
            let member = callable_name(leaf);
            let call = format!("main.{member}()");
            let check = match expected {
                NumericLiteralExpected::Integer(_, value) => {
                    format!("type(value) is int and value == {value}")
                }
                NumericLiteralExpected::F32(bits) => {
                    let widened = f64::from(f32::from_bits(*bits)).to_bits();
                    format!(
                        "type(value) is float and struct.pack('>d', value).hex() == '{widened:016x}'"
                    )
                }
                NumericLiteralExpected::F64(bits) => format!(
                    "type(value) is float and struct.pack('>d', value).hex() == '{bits:016x}'"
                ),
            };
            numeric_literal_checks.push_str(&format!(
                "    value = {call}\n    if not ({check}):\n        raise RuntimeError('{leaf}')\n"
            ));
        }
    }
    let export_root = match protocol.export_root() {
        Some(root) => python_string_literal(&root),
        None => "None".to_owned(),
    };
    let has_export_root = protocol.export_root().is_some();
    let module_selectors = [
        "main",
        "api",
        "utils",
        "types",
        "left",
        "right",
        "a",
        "b",
        "child",
        "foo",
        "bar",
        "foo_bar",
        "i",
        "host",
        "mod_api_value",
    ]
    .into_iter()
    .map(|source| {
        format!(
            "{}: {}",
            python_string_literal(source),
            python_string_literal(&facade_module_selector(source, !has_export_root))
        )
    })
    .collect::<Vec<_>>()
    .join(", ");
    let module_selectors = format!("{{{module_selectors}}}");
    let main_module_source = match protocol.main_module() {
        Some(module) => python_string_literal(module),
        None => "None".to_owned(),
    };
    let main_module_selectors = match protocol.main_module() {
        Some(module) => {
            let selectors = module
                .split('/')
                .enumerate()
                .map(|(index, source)| {
                    python_string_literal(&facade_module_selector(source, index == 0))
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{selectors}]")
        }
        None => "None".to_owned(),
    };
    let type_selectors = [
        "A",
        "B",
        "Wrap",
        "Wrapped",
        "Const",
        "Outer",
        "Inner",
        "Choice",
        "Visible_cycle_outer",
        "Visible_comptime_outer",
        "Pair",
        "Box",
        "Functor",
        "Monad",
        "Constructor_only",
        "Projector_only",
        "Both_public",
        "Shared",
        "Constructor_pair",
        "Projector_pair",
        "Constructor_generic",
        "Projector_generic",
        "Packed_function",
        "Packed",
        "Existential_unit",
        "Existential_empty",
        "Recursive_both",
        "Recursive_constructor",
        "Recursive_projector",
        "Constructor_spread",
        "Projector_spread",
        "Existential_spread",
        "Recursive_existential_function",
        "Root",
        "Child",
    ]
    .into_iter()
    .map(|source| {
        format!(
            "{}: {}",
            python_string_literal(source),
            python_string_literal(&facade_type_selector(source))
        )
    })
    .collect::<Vec<_>>()
    .join(", ");
    let type_selectors = format!("{{{type_selectors}}}");
    format!(
        r#"
import importlib.util
import re
import sys
import types

MODULE_PATH = {module_path}
PROTOCOL = {protocol_name}
EXPORT_ROOT = {export_root}
MODULE_SELECTORS = {module_selectors}
MAIN_MODULE = {main_module_source}
MAIN_MODULE_SELECTORS = {main_module_selectors}
TYPE_SELECTORS = {type_selectors}
HOST_ITEMS = {host_items}
HOST_TYPES = {host_types}

def _product(values):
    tail = values[-1]
    for value in reversed(values[:-1]):
        tail = {{"left": value, "right": tail}}
    return tail

def _product_field(value, index, arity):
    for _ in range(index):
        value = value["right"]
    return value if index == arity - 1 else value["left"]

def _sum(arm, value, arity=2):
    result = value if arm == arity - 1 else {{"tag": "left", "value": value}}
    for _ in range(arm):
        result = {{"tag": "right", "value": result}}
    return result

def _sum_view(value, arity):
    for arm in range(arity - 1):
        if type(value) is not dict or set(value) != {{"tag", "value"}}:
            raise RuntimeError("sum has invalid public fields")
        if value["tag"] == "left":
            return arm, value["value"]
        if value["tag"] != "right":
            raise RuntimeError("sum has invalid public tag")
        value = value["value"]
    return arity - 1, value

def _stage(advance):
    return module.kio_lift_stage(types.SimpleNamespace(advance=advance))

def _load_package(path):
    spec = importlib.util.spec_from_file_location("kio_emitted_package", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod

def _ensure_ns(root, ns):
    current = root
    for part in ns.split("."):
        child = getattr(current, part, None)
        if child is None:
            child = types.SimpleNamespace()
            setattr(current, part, child)
        current = child
    return current

def _set_host(ns, leaf, fn, root=None):
    if root is None:
        root = HOST
    if ns is None:
        setattr(root, leaf, fn)
    else:
        setattr(_ensure_ns(root, ns), leaf, fn)

def _print(s):
    sys.stdout.write(str(s))
    sys.stdout.flush()

def _eprint(s):
    sys.stderr.write(str(s))
    sys.stderr.flush()

def _wrap_int(value, bits, signed):
    mask = (1 << bits) - 1
    value = int(value) & mask
    if signed and value >= (1 << (bits - 1)):
        value -= 1 << bits
    return value

def _trunc_div(a, b):
    a = int(a)
    b = int(b)
    q = abs(a) // abs(b)
    return -q if (a < 0) != (b < 0) else q

def _trunc_mod(a, b):
    return int(a) - _trunc_div(a, b) * int(b)

def _int_kind(name):
    widths = {{
        "i8": (8, True), "i16": (16, True), "i32": (32, True),
        "i64": (64, True), "i128": (128, True),
        "u8": (8, False), "u16": (16, False), "u32": (32, False),
        "u64": (64, False), "u128": (128, False),
    }}
    return widths.get(name)

def _arith(op, kind, a, b):
    if kind in ("f32", "f64"):
        if op == "add": return a + b
        if op == "sub": return a - b
        if op == "mul": return a * b
        if op == "div": return a / b
    bits, signed = _int_kind(kind)
    if op == "add": value = int(a) + int(b)
    elif op == "sub": value = int(a) - int(b)
    elif op == "mul": value = int(a) * int(b)
    elif op == "div": value = _trunc_div(a, b)
    elif op == "mod": value = _trunc_mod(a, b)
    else: raise RuntimeError("unknown arithmetic op " + op)
    return _wrap_int(value, bits, signed)

def _cmp(op, a, b):
    if op == "eq": return a == b
    if op == "lt": return a < b
    if op in ("leq", "le"): return a <= b
    if op == "gt": return a > b
    if op in ("geq", "ge"): return a >= b
    raise RuntimeError("unknown comparison op " + op)

def _float_to_string(value):
    value = float(value)
    return str(int(value)) if value.is_integer() else str(value)

def _host_fn(tag, operation, kind, carrier):
    if tag == "observe-packed":
        return lambda value: observe_packed(value)
    if tag == "supply-packed":
        return lambda: supply_packed()
    if tag == "nested-curried-roundtrip":
        def nested_curried_roundtrip(callback):
            _print("round host probe: " + callback("host-left")("host-right") + "\n")
            return callback
        return nested_curried_roundtrip
    if tag == "invoke-substituted-unit-callback":
        return lambda callback: "host/" + callback(None)
    if tag == "returned-forall-unit":
        produced = False
        def returned_forall_unit():
            nonlocal produced
            if produced:
                _print("throw\n")
                raise RuntimeError("produce failed")
            produced = True
            _print("produce\n")
            return _stage(lambda: None)
        return returned_forall_unit
    if tag == "trace-unit":
        return lambda: _print(operation + "\n")
    if tag == "forall-stage-effects":
        def forall_stage_effects():
            _print("create\n")
            def advance():
                _print("apply\n")
            return _stage(advance)
        return forall_stage_effects
    if tag == "staged-unit-call":
        return lambda _value: _print("staged Unit host call\n")
    if tag == "call-step":
        return lambda step, seed: step(_product([seed, "compound-callback", True]))
    if tag == "direct-sum-forall-echo":
        def direct_sum_forall_echo(value):
            _print("echo\n")
            return value
        return direct_sum_forall_echo
    if tag == "make-pair-callback":
        return lambda build, seed: build(seed)["left"]
    if tag == "make-step":
        return lambda delta: lambda n: _wrap_int(int(n) + int(delta), 32, True)
    if tag == "box-make":
        return lambda v: _carrier_out(carrier, v)
    if tag == "choose-right":
        def choose_right(left, right):
            _print("choose\n")
            return right
        return choose_right
    if tag == "box-get":
        return lambda box: _carrier_in(carrier, box)
    if tag == "apply-poly":
        return lambda f: f.advance()("rank-n\n")
    if tag == "make-pair-structural":
        return lambda n, s: {{ "left": n, "right": s }}
    if tag == "produce-pair":
        def produce_pair():
            _print("direct\n")
            return {{"left": 7, "right": "direct-value"}}
        return produce_pair
    if tag == "sum-to-string":
        return lambda v: str(_sum_view(v, 2)[1])
    if tag == "make-token":
        return lambda n: {{ "value": n }}
    if tag == "token-value":
        return lambda token: token["value"]
    if tag == "round-dictionary":
        return lambda d: d
    if tag == "round-picker":
        return lambda picker: picker
    if tag == "round-poly-thunk":
        return lambda thunk: thunk
    if tag == "round-poly-unit-slot":
        return lambda step: step
    if tag == "staged-second":
        return lambda _first, second: second
    if tag == "unreachable-i32-print":
        return lambda _n: (_ for _ in ()).throw(RuntimeError("unreachable host function"))
    if tag == "print":
        return lambda s: _print(s)
    if tag == "eprint":
        return lambda s: _eprint(s)
    if tag == "exit":
        return lambda n: sys.exit(max(0, min(125, int(n))))
    if tag == "read-ascii-line":
        def read_line():
            line = sys.stdin.buffer.readline()
            if not line:
                return _sum(1, None)
            if line.endswith(b"\n"):
                line = line[:-1].removesuffix(b"\r")
            if not line.isascii():
                print("read_ascii_line: non-ASCII input", file=sys.stderr)
                sys.exit(1)
            return _sum(0, line.decode("ascii"))
        return read_line
    if tag == "loop":
        def loop(step, state):
            while True:
                out = step(state)
                arm, value = _sum_view(out, 2)
                if arm == 0:
                    state = value
                    continue
                return value
        return loop
    if tag == "loop-reentry":
        def loop_reentry(step, initial):
            def run(state):
                while True:
                    arm, value = _sum_view(step(_product((reenter, state))), 2)
                    if arm == 0:
                        state = value
                        continue
                    return value
            reenter = run
            return run(initial)
        return loop_reentry
    if tag == "numeric-to-string":
        if kind in ("f32", "f64"):
            return lambda n: _float_to_string(n)
        return lambda n: str(n)
    if tag == "bool-to-string":
        return lambda value: str(value).lower()
    if tag == "instance-mark":
        return lambda n: _print("first: " + str(n) + "\n")
    if tag == "print-i32":
        return lambda n: _print(str(n))
    if tag == "string-to-int":
        def string_to_int(s):
            if not re.match(r"^[+-]?\d+$", s):
                return _sum(1, None)
            n = int(s)
            if n < -2147483648 or n > 2147483647:
                return _sum(1, None)
            return _sum(0, n)
        return string_to_int
    if tag == "string-concat":
        return lambda a, b: a + b
    if tag == "string-eq":
        return lambda a, b: a == b
    if tag == "string-len":
        return lambda s: len(s)
    if tag == "string-slice":
        def string_slice(s, start, end):
            if start < 0 or start > end or end > len(s):
                raise RuntimeError(f"string_slice: invalid range [{{start}}, {{end}}) for len {{len(s)}}")
            return s[start:end]
        return string_slice
    if tag == "string-code-at":
        return lambda s, index: _sum(1, None) if index < 0 or index >= len(s) else _sum(0, ord(s[index]))
    if tag == "array":
        if operation == "make-empty":
            return lambda: _carrier_out(carrier, [])
        if operation == "make-filled":
            def array_make_filled(n, fill):
                if n < 0:
                    raise RuntimeError(f"array_make_filled: negative size {{n}}")
                return _carrier_out(carrier, [fill for _ in range(n)])
            return array_make_filled
        if operation == "len":
            return lambda a: len(_carrier_in(carrier, a))
        if operation == "get":
            def array_get(a, i):
                a = _carrier_in(carrier, a)
                if i < 0 or i >= len(a):
                    raise RuntimeError(f"array_get: index {{i}} out of bounds (len {{len(a)}})")
                return a[i]
            return array_get
        if operation == "set":
            def array_set(a, i, v):
                a = _carrier_in(carrier, a)
                if i < 0 or i >= len(a):
                    raise RuntimeError(f"array_set: index {{i}} out of bounds (len {{len(a)}})")
                a[i] = v
                return None
            return array_set
        if operation == "push":
            return lambda a, v: (_carrier_in(carrier, a).append(v), None)[1]
        if operation == "pop-back":
            def array_pop_back(a):
                a = _carrier_in(carrier, a)
                return _sum(1, None) if len(a) == 0 else _sum(0, a.pop())
            return array_pop_back
        if operation == "swap":
            def array_swap(a, i, j):
                a = _carrier_in(carrier, a)
                if i < 0 or i >= len(a):
                    raise RuntimeError(f"array_swap: index {{i}} out of bounds (len {{len(a)}})")
                if j < 0 or j >= len(a):
                    raise RuntimeError(f"array_swap: index {{j}} out of bounds (len {{len(a)}})")
                a[i], a[j] = a[j], a[i]
                return None
            return array_swap
        if operation == "clear":
            return lambda a: (_carrier_in(carrier, a).clear(), None)[1]
        if operation == "clone":
            return lambda a: _carrier_out(carrier, list(_carrier_in(carrier, a)))
        raise RuntimeError("unknown array operation " + str(operation))
    if tag == "make-scalar":
        def make_scalar(text, representation):
            if representation in ("I32", "Int"): return {{ "k": "i32", "v": int(text) }}
            if representation in ("F64", "F32"): return {{ "k": "f64", "v": float(text) }}
            if representation in ("String", "Str"): return {{ "k": "str", "v": text }}
            if representation == "Bool": return {{ "k": "bool", "v": text == "t" }}
            raise RuntimeError("make_scalar: unknown representation key " + representation)
        return make_scalar
    if tag == "scalar-of":
        return lambda value: {{ "k": kind, "v": value }}
    if tag == "scalar-as":
        return lambda scalar: _sum(1, scalar["v"]) if scalar["k"] == kind else _sum(0, None)
    if tag == "scalar-is-true":
        return lambda scalar: scalar["v"] is True
    if tag in ("arithmetic", "float-arithmetic"):
        return lambda a, b: _arith(operation, kind, a, b)
    if tag == "compare":
        return lambda a, b: _cmp(operation, a, b)
    raise RuntimeError("kio-test-runner-python: unknown host-body tag " + tag)

module = _load_package(MODULE_PATH)
HOST = types.SimpleNamespace()
HOST_ROLE_FRAMES = {{}}
HOST_ROLE_ADAPTERS = {{}}
HOST_TYPE_FIXTURES = {{}}
HOST_STORAGE_NAMES = {{}}

def _selected_role_type(label):
    class SelectedRole:
        __slots__ = ("value",)
        def __init__(self, value):
            self.value = value
        def __repr__(self):
            return "<" + label + ">"
    SelectedRole.__name__ = "KioRunnerSelected_" + label
    return SelectedRole

for source_module, leaf, frame, fixture, adapters in HOST_TYPES:
    HOST_TYPE_FIXTURES[frame] = fixture
    if fixture in ("array", "box"):
        HOST_STORAGE_NAMES[frame] = leaf + "Storage"
    if fixture not in ("role", "selected-role"):
        continue
    HOST_ROLE_FRAMES[(source_module, leaf)] = frame
    HOST_ROLE_ADAPTERS[frame] = adapters
    if fixture == "selected-role":
        selected = _selected_role_type(frame)
        def host_in(value, selected=selected, frame=frame):
            if type(value) is not selected:
                raise TypeError("expected exact host value " + frame)
            return value.value
        def host_out(value, selected=selected):
            return selected(value)
    else:
        host_in = lambda value: value
        host_out = lambda value: value
    setattr(HOST, adapters[0], host_in)
    setattr(HOST, adapters[1], host_out)

def _role_in(frame, value):
    return getattr(HOST, HOST_ROLE_ADAPTERS[frame][0])(value)

def _role_out(frame, value):
    return getattr(HOST, HOST_ROLE_ADAPTERS[frame][1])(value)

def _public_role(source_module, leaf, value):
    return _role_out(HOST_ROLE_FRAMES[(source_module, leaf)], value)

def _native_role(source_module, leaf, value):
    return _role_in(HOST_ROLE_FRAMES[(source_module, leaf)], value)

if PROTOCOL == "host-type-roundtrip":
    _role_probe = _public_role("testapi", "I32", 37)
    if _native_role("testapi", "I32", _role_probe) != 37:
        raise RuntimeError("readable role adapter did not round-trip")

def _carrier_in(frame, value):
    expected = getattr(module, HOST_STORAGE_NAMES[frame])[object]
    if type(value) is not expected:
        raise TypeError("expected exact host carrier " + frame)
    return expected.to_native(value)

def _carrier_out(frame, value):
    return getattr(module, HOST_STORAGE_NAMES[frame])[object].from_native(value)

def _adapt_host_fn(fn, tag, roles):
    if not any(HOST_TYPE_FIXTURES[frame] == "selected-role" for frame in roles):
        return fn
    if tag in ("print", "eprint", "print-i32", "instance-mark", "unreachable-i32-print", "exit"):
        return lambda value: fn(_role_in(roles[0], value))
    if tag in ("arithmetic", "float-arithmetic"):
        return lambda a, b: _role_out(
            roles[0], fn(_role_in(roles[0], a), _role_in(roles[0], b)))
    if tag == "numeric-to-string":
        return lambda value: _role_out(roles[1], fn(_role_in(roles[0], value)))
    if tag == "make-token":
        return lambda value: fn(_role_in(roles[0], value))
    if tag == "token-value":
        return lambda token: _role_out(roles[0], fn(token))
    raise RuntimeError("selected role has no Python runner body adapter: " + tag)

for ns, leaf, body_tag, operation, kind, roles, carrier in HOST_ITEMS:
    raw = _host_fn(body_tag, operation, kind, carrier)
    _set_host(ns, leaf, _adapt_host_fn(raw, body_tag, roles))

if PROTOCOL == "__compile_only__":
    sys.exit(0)
if PROTOCOL == "facade-selector-collisions":
    flat_host = types.SimpleNamespace(read=lambda _left, _right: -1)
    try:
        module.create(flat_host)
    except RuntimeError as error:
        prefix = "missing host item: "
        message = str(error)
        if not message.startswith(prefix):
            raise
        missing = set(message[len(prefix):].split(", "))
        expected = {{
            (ns + "." + leaf) if ns is not None else leaf
            for ns, leaf, _tag, _operation, _kind, _roles, _carrier in HOST_ITEMS
        }}
        for adapters in HOST_ROLE_ADAPTERS.values():
            expected.update(adapters)
        if missing != expected:
            raise RuntimeError("unexpected flat-host rejection: " + message)
    else:
        raise RuntimeError("flat host functions satisfied namespaced host items")
pkg = module.create(HOST)

def _base(leaf, instance=pkg):
    selector = MODULE_SELECTORS[leaf]
    if EXPORT_ROOT is None:
        return getattr(instance, selector)
    return getattr(getattr(instance, EXPORT_ROOT), selector)

def _root_base():
    if EXPORT_ROOT is None:
        return pkg
    return getattr(pkg, EXPORT_ROOT)

def _type(base, source):
    return getattr(base, TYPE_SELECTORS[source])

def _main():
    current = pkg
    for selector in MAIN_MODULE_SELECTORS:
        if not hasattr(current, selector):
            raise RuntimeError("missing main module `" + MAIN_MODULE + "`")
        current = getattr(current, selector)
    main = getattr(current, "main", None)
    if not callable(main):
        raise RuntimeError("main export `" + MAIN_MODULE + "/main` is missing or not callable")
    main()

if PROTOCOL in ("__construct_only__", "__compile_only__"):
    pass
elif PROTOCOL == "__main__":
    _main()
elif PROTOCOL == "export-namespace-roundtrip":
    main_ns = _base("main")
    utils_ns = _base("utils")
    _print(str(main_ns.answer()) + "\n")
    _print(str(utils_ns.echo("namespace-utils")) + "\n")
elif PROTOCOL == "export-callback-roundtrip":
    main = _base("main")
    _print(str(main.apply_twice(lambda n: n + 3, 10)) + "\n")
    _print(str(main.make_step(4)(5)) + "\n")
elif PROTOCOL == "export-module-roundtrip":
    api = _base("api")
    _print(str(api.tag()) + "\n")
    _print(str(api.value()) + "\n")
    _print(str(api.echo("module-echo")) + "\n")
elif PROTOCOL == "export-multi-label-roundtrip":
    main = _base("main")
    a = getattr(main, TYPE_SELECTORS["A"])
    b = _type(main, "B")
    main.say({{"left": a.mk(42), "right": b.mk("shown\n")}})
    row = main.echo_pair({{"left": a.mk(88), "right": b.mk("99")}})
    row_a = a.get(row["left"])
    row_b = b.get(row["right"])
    out_a = a.get(main.echo_a(a.mk(111)))
    if type(row_a) is not int or type(row_b) is not str or type(out_a) is not int:
        raise RuntimeError("labels facade did not preserve the selected host representations")
    _print(str(row_a) + "\n")
    _print(row_b + "\n")
    _print(str(out_a) + "\n")
elif PROTOCOL == "same-artifact-exchange":
    import copy
    second_host = copy.deepcopy(HOST)
    for ns, leaf, body_tag, operation, kind, roles, carrier in HOST_ITEMS:
        if body_tag == "instance-mark":
            _set_host(ns, leaf, lambda n: _print("second: " + str(n) + "\n"), second_host)
    second_pkg = module.create(second_host)
    first_api, second_api = _base("api"), _base("api", second_pkg)
    for origin, recipient, value in ((first_api, second_api, 17), (second_api, first_api, 29)):
        result = recipient.read_hidden(origin.make_hidden(value))
        if result != value:
            raise RuntimeError("exchange payload changed")
        _print("direct: " + str(result) + "\n")
    for origin, recipient, value in ((first_api, second_api, 17), (second_api, first_api, 29)):
        result = recipient.read_box(origin.boxed(origin.make_hidden(value)))
        if result != value:
            raise RuntimeError("exchange payload changed")
        _print("box: " + str(result) + "\n")
    for origin, recipient, value in ((first_api, second_api, 23), (second_api, first_api, 31)):
        result = recipient.read_packed(origin.make_packed(value))
        if result != value:
            raise RuntimeError("exchange payload changed")
        _print("packed: " + str(result) + "\n")
    for origin, recipient, value in ((first_api, second_api, 17), (second_api, first_api, 29)):
        result = recipient.run_box(origin.boxed_later(origin.make_hidden(value)))
        if result != value:
            raise RuntimeError("exchange payload changed")
        _print("callback: " + str(result) + "\n")
elif PROTOCOL == "export-type-only-roundtrip":
    main = _base("main")
    _print("ready\n")
    direct = main.direct()
    _print("specialized\n")
    value = direct("direct-string")
    if type(value) is not str:
        raise RuntimeError("type-only identity did not retain its string result")
    _print(value + "\n")
    integer = main.direct()
    _print("specialized-again\n")
    value = integer(42)
    if type(value) is not int:
        raise RuntimeError("type-only identity did not retain its integer result")
    _print(str(value) + "\n")
    delayed = main.delayed()
    _print("unit-called\n")
    _print(delayed("unit-string") + "\n")
    _print(main.ordinary("ordinary-string") + "\n")
    main.phantom()
    _print("phantom-called\n")
    main.phantom_unit()
    _print("phantom-unit-called\n")
    poly = main.poly()
    _print("poly-returned\n")
    value = poly.advance()("poly-string")
    if type(value) is not str:
        raise RuntimeError("returned polymorphic identity did not retain its string result")
    _print(value + "\n")
    value = poly.advance()(73)
    if type(value) is not int:
        raise RuntimeError("returned polymorphic identity did not retain its integer result")
    _print(str(value) + "\n")
elif PROTOCOL == "export-poly-roundtrip":
    root = _root_base()
    _print(str(root.poly_echo("poly-string")) + "\n")
    _print(str(root.poly_echo(42)) + "\n")
    _print(str(root.keep_left("left", 99)) + "\n")
elif PROTOCOL == "export-poly-callback-roundtrip":
    main = _base("main")
    _print(main.apply_via(lambda s: "via: " + s, "apply") + "\n")
    _print(str(main.apply_via(lambda n: n + 8, 7)) + "\n")
elif PROTOCOL == "incoming-callable-stages":
    api = _base("main")
    seal, other = api.make_seal(5), api.make_other(5)
    for name in ["type_only_result", "cps_result"]:
        for value in [seal]:
            trace = []
            class Stage:
                def advance(self):
                    trace.append("advance")
                    if name == "type_only_result":
                        return value
                    def invoke(_hidden):
                        trace.append("invoke")
                        return value
                    return invoke
            getattr(api, name)(api.stash(module.kio_lift_stage(Stage())),
                lambda _unit: trace.append("consume"))
            expected = ["advance", "consume"] if name == "type_only_result" else ["advance", "invoke", "consume"]
            if trace != expected:
                raise RuntimeError("concrete stage result effect order")
        thrown = RuntimeError("host stage exception")
        effects = []
        class FailingStage:
            def advance(self):
                if name == "type_only_result":
                    raise thrown
                def invoke(_hidden):
                    raise thrown
                return invoke
        caught = None
        try:
            getattr(api, name)(api.stash(module.kio_lift_stage(FailingStage())),
                lambda _unit: effects.append("consume"))
        except RuntimeError as error:
            caught = error
        if caught is not thrown or effects:
            raise RuntimeError("stage exception identity")
    effects = []
    consume = lambda _unit: effects.append("consume")
    api.type_only_result(api.local_stage(seal), consume)
    api.cps_result(api.local_continuation(seal), consume)
    if len(effects) != 2:
        raise RuntimeError("Kio-origin stages")
    observer = api.release(api.specialized_observer(consume))
    observer(seal)
    if len(effects) != 3:
        raise RuntimeError("escaping Kio specialization")
    if api.read_seal(seal) != 5:
        raise RuntimeError("local nominal payload access")
    for value in [other, object()]:
        try:
            api.read_seal(value)
        except TypeError:
            pass
        else:
            raise RuntimeError("opaque payload access requires its exact storage owner")
    _print("incoming callable stages ok\n")
elif PROTOCOL == "incoming-callable-views":
    api = _base("main")
    seal, other = api.make_seal(5), api.make_other(5)
    effects = []
    consume = lambda _unit: effects.append("consume")
    def rejects(action):
        effects.clear()
        try:
            action()
        except TypeError:
            pass
        else:
            raise RuntimeError("opaque payload access requires its exact storage owner")
        if effects:
            raise RuntimeError("nominal payload access invoked an unrelated consumer")
    for invoke in [api.host_result, api.host_value_result]:
        effects.clear()
        invoke(_carrier_out({box_frame}, seal), consume)
        if effects != ["consume"]:
            raise RuntimeError("valid host result")
    for invoke in [api.receive, api.receive_computed]:
        effects.clear()
        invoke(api.stash(lambda _unit: seal), consume)
        if effects != ["consume"]:
            raise RuntimeError("valid callback result")
        effects.clear()
        invoke(api.local_callback(seal), consume)
        if effects != ["consume"]:
            raise RuntimeError("Kio-origin callback")
    specialized = api.release(api.specialized_observer(consume))
    effects.clear()
    specialized(seal)
    if effects != ["consume"]:
        raise RuntimeError("valid escaping specialization")
    if api.read_seal(seal) != 5:
        raise RuntimeError("local nominal payload access")
    for value in [other, object()]:
        rejects(lambda: api.read_seal(value))
    _print("incoming callable views ok\n")
elif PROTOCOL == "direct-sum-forall-boundary":
    api = _base("api")
    def unit_call(_unit):
        _print("unit call\n")
        return 17
    def poly_call(value):
        _print("poly call\n")
        return value
    def callback(value):
        _print("callback\n")
        return value
    unit = _sum(0, unit_call)
    poly = _sum(1, _stage(lambda: poly_call))
    for transport in [api.relay, lambda value: api.through_callback(value, callback)]:
        left = transport(unit)
        _print("unit ready\n")
        arm, step = _sum_view(left, 2)
        if arm != 0:
            raise RuntimeError("Unit arm changed")
        number = step(None)
        if type(number) is not int or number != 17:
            raise RuntimeError("Unit callback result changed")
        _print(str(number) + "\n")
        right = transport(poly)
        _print("poly ready\n")
        arm, identity = _sum_view(right, 2)
        if arm != 1:
            raise RuntimeError("polymorphic arm changed")
        for supplied in [23, "identity"]:
            actual = identity.advance()(supplied)
            if type(actual) is not type(supplied) or actual != supplied:
                raise RuntimeError("polymorphic result changed")
            _print(str(actual) + "\n")
elif PROTOCOL == "export-callable-slots-roundtrip":
    main = _base("main")
    def check(actual, expected):
        if type(actual) is not type(expected) or actual != expected:
            raise RuntimeError("callable slot payload changed")
    calls = [0, 0]
    def product_step(value):
        calls[0] += 1
        return value + 5
    def sum_step(value):
        calls[1] += 1
        return value + 7
    check(main.apply_product({{"left": product_step, "right": 11}}), 16)
    echoed_product = main.echo_product({{"left": product_step, "right": 17}})
    check(echoed_product["right"], 17)
    check(echoed_product["left"](echoed_product["right"]), 22)
    made_product = main.make_product(23)
    check(made_product["right"], 23)
    check(made_product["left"](29), 29)
    check(main.apply_sum(_sum(0, sum_step), 31), 38)
    echoed_sum = main.echo_sum(_sum(0, sum_step))
    arm, step = _sum_view(echoed_sum, 2)
    check(arm, 0)
    check(step(37), 44)
    made_sum = main.make_callable_sum()
    arm, step = _sum_view(made_sum, 2)
    check(arm, 0)
    check(step(41), 41)
    scalar = main.make_scalar_sum(97)
    arm, value = _sum_view(scalar, 2)
    check(arm, 1)
    check(value, 97)
    check(main.apply_sum(scalar, 43), 97)
    echoed_scalar = main.echo_sum(scalar)
    arm, value = _sum_view(echoed_scalar, 2)
    check(arm, 1)
    check(value, 97)
    check(calls, [2, 2])
    _print("callable slots ok\n")
elif PROTOCOL == "numeric-literal-values":
    import struct
    main = _base("main")
{numeric_literal_checks}
    _print("numeric literals ok\n")
elif PROTOCOL == "export-scalar-roundtrip":
    main = _base("main")
    samples = [
        (main.echo_i128, -1208925819614629174706299),
        (main.echo_u128, 2417851639229258349412391),
        (main.echo_f32, 1.5), (main.echo_f32, -2.25),
        (main.echo_f64, 1.0000000000000002), (main.echo_f64, -3.125),
    ]
    for echo, value in samples:
        returned = echo(value)
        if type(returned) is not type(value) or returned != value:
            raise RuntimeError("scalar payload changed")
    _print("scalar payloads ok\n")
elif PROTOCOL == "export-host-owned-roundtrip":
    main = _base("main")
    for value in (7, 19):
        returned = main.echo_token({{"value": value}})
        if type(returned["value"]) is not int or returned["value"] != value:
            raise RuntimeError("token payload changed")
    for value in (42, "box-value"):
        returned = _carrier_in({box_frame}, main.echo_box(_carrier_out({box_frame}, value)))
        if type(returned) is not type(value) or returned != value:
            raise RuntimeError("box payload changed")
    _print("host-owned payloads ok\n")
elif PROTOCOL == "opaque-product-roundtrip":
    main = _base("main")
    host = _carrier_out({box_frame}, {{"left": 11, "right": 17}})
    def print_pair(value):
        _print(str(value["left"]) + " " + str(value["right"]) + "\n")
    print_pair(main.direct(host))
    print_pair(main.relayed(host))
    kio = main.make()
    print_pair(main.direct(kio))
    print_pair(main.relayed(kio))
    print_pair(main.direct(main.choose(host, kio)))
    print_pair(main.choose_box(kio, host))
elif PROTOCOL == "generic-nominal-opaque-roundtrip":
    main = _base("main")
    def print_number(value):
        _print(str(_native_role("testapi", "I32", value)) + "\n")
    nominal = _type(main, "Wrapped").mk(_public_role("testapi", "I32", 37))
    print_number(main.read(_carrier_out({box_frame}, nominal)))
    kio = main.make(_public_role("testapi", "I32", 61))
    print_number(main.read(kio))
    print_number(main.unwrap(_carrier_in({box_frame}, kio)))
elif PROTOCOL == "opaque-compound-roundtrip":
    main = _base("main")
    i32 = lambda value: _public_role("testapi", "I32", value)
    native_i32 = lambda value: _native_role("testapi", "I32", value)
    def box(value):
        return _carrier_out({box_frame}, value)
    def print_number(value):
        _print(str(native_i32(value)) + "\n")
    print_number(main.read_sum(box(_sum(0, i32(19)))))
    print_number(main.read_sum(box(_sum(1, None))))
    print_number(main.read_sum(main.make_sum()))
    print_number(main.read_sum(main.make_empty()))
    calls = [0]
    def step(value):
        calls[0] += 1
        _print("call\n")
        return i32(native_i32(value) + 1)
    host = box(step)
    if calls != [0]:
        raise RuntimeError("opaque callback called during construction")
    print_number(main.call(host, i32(31)))
    print_number(main.call(host, i32(43)))
    if calls != [2]:
        raise RuntimeError("opaque callback count changed")
    print_number(main.call(main.make_callable(), i32(47)))
    nominal = _type(main, "Wrapped").mk({{"left": i32(41), "right": i32(43)}})
    for value in (main.read_nominal(box(nominal)), main.read_nominal(main.make_nominal())):
        _print(str(native_i32(value["left"])) + " " + str(native_i32(value["right"])) + "\n")
elif PROTOCOL == "export-structural-roundtrip":
    main = _base("main")
    q = main.pair_swap({{ "left": 42, "right": "hello" }})
    _print(str(q["left"]) + " " + str(q["right"]) + "\n")
    _print(str(main.dispatch_left(_sum(0, 7))) + "\n")
    _print(str(main.dispatch_left(_sum(1, "from-sum"))) + "\n")
    wide = main.rotate(_product(list(range(1, 13))))
    _print(str(_product_field(wide, 0, 12)) + " " + str(_product_field(wide, 1, 12)) + " " + str(_product_field(wide, 11, 12)) + "\n")
    _print(str(main.classify(_sum(0, 1, 10))) + "\n")
    _print(str(main.classify(_sum(4, 5, 10))) + "\n")
    _print(str(main.classify(_sum(9, "ten", 10))) + "\n")
    _print(str(main.classify(main.choose_first())) + "\n")
    _print(str(main.classify(main.choose_middle())) + "\n")
    _print(str(main.classify(main.choose_last())) + "\n")
    samples = [
        (0, -101), (1, -12345), (2, -123456789), (3, -9007199254740993),
        (4, 201), (5, 54321), (6, 3456789012), (7, 18014398509481987),
        (8, False), (8, True), (9, "sum-value"),
    ]
    for arm, value in samples:
        returned = main.echo_sum(_sum(arm, value, 10))
        returned_arm, returned_value = _sum_view(returned, 10)
        if returned_arm != arm or type(returned_value) is not type(value) or returned_value != value:
            raise RuntimeError("export-structural-roundtrip: sum payload changed at arm " + str(arm))
        payload = str(returned_value).lower() if type(value) is bool else str(returned_value)
        _print(str(main.classify(returned)) + " " + payload + "\n")
elif PROTOCOL == "export-positional-product-roundtrip":
    q = _base("main").make_pair(7, "hello")
    _print(str(q["left"]) + " " + str(q["right"]) + "\n")
elif PROTOCOL == "host-existential-roundtrip":
    counts = [0, 0]
    def observe_packed(value):
        counts[0] += 1
        def open_payload(payload):
            counts[1] += 1
            return payload["right"](payload["left"])
        return _type(_base("types"), "Packed").get(value).advance()(
            _stage(lambda: open_payload))
    result = _base("main").exercise()
    if type(result["left"]) is not int or type(result["right"]) is not int or result["left"] != 37 or result["right"] != 83 or counts != [2, 2]:
        raise RuntimeError("existential host observations changed")
    _print("existential host opening ok\n")
    supply_counts = [0, 0]
    seed = object()
    def supply_packed():
        supply_counts[0] += 1
        def reader(value):
            supply_counts[1] += 1
            if value is not seed:
                raise RuntimeError("existential reader received a different seed")
            return 97
        return _type(_base("types"), "Packed").mk({{"left": seed, "right": reader}})
    supplied = _base("main").read_supplied()
    if type(supplied) is not int or supplied != 97 or supply_counts != [1, 1]:
        raise RuntimeError("existential package opening changed")
    _print("existential package opening ok\n")
elif PROTOCOL == "export-functor-dict-roundtrip":
    main = _base("main")
    box = _type(_base("types"), "Box")
    functor = _type(_base("types"), "Functor")
    integers, texts = [], []
    def to_text(value):
        integers.append(value)
        return "v:" + str(value)
    def to_integer(value):
        texts.append(value)
        return len(value)
    def wrap(value):
        return box.mk({{"left": value, "right": None}})
    def unwrap(value):
        row = box.get(value)
        if row["right"] is not None:
            raise RuntimeError("functor box Unit changed")
        return row["left"]
    def check(actual, expected):
        if type(actual) is not type(expected) or actual != expected:
            raise RuntimeError("functor payload changed")
    dictionary = main.echo_functor(main.box_functor())
    check(unwrap(main.apply_functor(dictionary, to_text, wrap(42))), "v:42")
    check(unwrap(main.apply_functor(dictionary, to_integer, wrap("apple"))), 5)
    mapping = functor.get(dictionary)
    check(unwrap(mapping.advance().advance()({{"left": to_text, "right": wrap(7)}})), "v:7")
    check(unwrap(mapping.advance().advance()({{"left": to_integer, "right": wrap("pear")}})), 4)
    check(integers, [42, 7])
    check(texts, ["apple", "pear"])
    stages = []
    def apply_supplied(row):
        stages.append("map")
        return wrap(row["left"](unwrap(row["right"])))
    def advance_second():
        stages.append("second")
        return apply_supplied
    def advance_first():
        stages.append("first")
        return _stage(advance_second)
    supplied = functor.mk(_stage(advance_first))
    check(stages, [])
    check(unwrap(main.apply_functor(supplied, to_text, wrap(19))), "v:19")
    check(stages, ["first", "second", "map"])
    check(integers, [42, 7, 19])
    bound = []
    def bind(value):
        bound.append(value)
        return wrap("m:" + str(value))
    native_binds = []
    def host_bind(row):
        value = unwrap(row["left"])
        native_binds.append(value)
        return row["right"](value)
    monad = _type(_base("types"), "Monad")
    host_monad = monad.mk(_stage(lambda: _stage(lambda: host_bind)))
    for index, dictionary in enumerate((main.box_monad(), host_monad)):
        check(unwrap(main.apply_monad(dictionary, wrap(23), bind)), "m:23")
        check(native_binds, [23] * index)
    check(bound, [23, 23])
    _print("functor dictionary ok\n")
elif PROTOCOL == "export-type-roundtrip":
    pair = _type(_base("types"), "Pair")
    payload = pair.get(pair.mk({{ "left": "export-type-left", "right": "export-type-right" }}))
    _print(str(payload["left"]) + "\n")
    _print(str(payload["right"]) + "\n")
elif PROTOCOL == "export-newtype-sum-roundtrip":
    main = _base("main")
    _print(str(main.first_or(0, main.pack(7, "hi"))) + "\n")
elif PROTOCOL == "export-newtype-scalar-roundtrip":
    main = _base("main")
    wrap = _type(main, "Wrap")
    out = main.bump(wrap.mk(7))
    _print(str(wrap.get(out)) + "\n")
elif PROTOCOL == "newtype-visibility-facade":
    facade = _base("types")
    left = _base("left")
    right = _base("right")
    i32 = lambda value: _public_role("testapi", "I32", value)
    native_i32 = lambda value: _native_role("testapi", "I32", value)
    a = facade.make_a(i32(11))
    b = facade.make_b(i32(22))
    c = _type(facade, "Constructor_only").mk(i32(33))
    p = facade.make_projector_only_value(i32(44))
    d = _type(facade, "Both_public").mk(i32(55))
    l = left.make(i32(66))
    r = right.make(i32(77))
    out_a = facade.read_a(a)
    out_b = facade.read_b(b)
    out_c = facade.read_constructor_only_value(c)
    out_p = _type(facade, "Projector_only").get(p)
    out_d = _type(facade, "Both_public").get(d)
    out_l = _type(left, "Shared").get(_type(left, "Shared").mk(left.read(l)))
    out_r = _type(right, "Shared").get(_type(right, "Shared").mk(right.read(r)))
    constructor_pair = _type(facade, "Constructor_pair").mk(
        {{ "left": i32(81), "right": i32(82) }})
    constructor_pair_out = facade.read_constructor_pair_value(constructor_pair)
    projector_pair = facade.make_projector_pair_value(constructor_pair_out)
    projector_pair_out = _type(facade, "Projector_pair").get(projector_pair)
    constructor_generic_out = facade.read_constructor_generic_value(
        _type(facade, "Constructor_generic").mk(i32(85)))
    projector_generic_out = _type(facade, "Projector_generic").get(
        facade.make_projector_generic_value(i32(86)))
    packed = _type(facade, "Packed_function").mk(
        lambda value: i32(native_i32(value["left"]) + native_i32(value["right"])))
    unpacked = _type(facade, "Packed_function").get(packed)
    packed_out = unpacked(constructor_pair_out)
    existential_out = _type(facade, "Existential_unit").get(
        facade.make_existential_unit_value()).advance()(_stage(lambda: lambda _value: i32(89)))
    existential_empty_out = _type(facade, "Existential_empty").get(
        facade.make_existential_empty_value()).advance()(_stage(lambda: lambda _unit: i32(90)))
    recursive_both = _type(facade, "Recursive_both").mk(
        facade.recursive_both_base_payload())
    recursive_both_out = facade.recursive_both_payload_is_base(
        _type(facade, "Recursive_both").get(recursive_both))
    recursive_constructor = _type(facade, "Recursive_constructor").mk(
        facade.recursive_constructor_base_payload())
    recursive_constructor_out = facade.recursive_constructor_payload_is_base(
        facade.read_recursive_constructor_value(recursive_constructor))
    recursive_projector_out = facade.recursive_projector_payload_is_base(
        _type(facade, "Recursive_projector").get(
            facade.make_recursive_projector_base()))
    constructor_inputs = []
    def constructor_step(value):
        seed = native_i32(value["left"])
        constructor_inputs.append(seed)
        return i32(seed + 3)
    constructed = _type(facade, "Constructor_spread").mk(_stage(lambda: constructor_step))
    if native_i32(facade.invoke_constructor_spread_i32(constructed, i32(101))) != 104 or native_i32(facade.invoke_constructor_spread_unit(constructed, i32(102))) != 105 or constructor_inputs != [101, 102]:
        raise RuntimeError("constructor-only polymorphic callback changed")
    projected = _type(facade, "Projector_spread").get(facade.make_projector_spread_value())
    if native_i32(projected.advance()({{"left": i32(111), "right": i32(1)}})) != 111 or native_i32(projected.advance()({{"left": i32(112), "right": None}})) != 112:
        raise RuntimeError("projector-only polymorphic callback changed")
    spread_payloads = []
    recursive_payloads = []
    def open_spread(value):
        if not callable(getattr(value, "advance", None)):
            raise RuntimeError("existential payload is not callable")
        spread_payloads.append(value)
        return i32(91)
    def open_recursive(value):
        if not callable(value):
            raise RuntimeError("existential payload is not callable")
        recursive_payloads.append(value)
        return i32(92)
    opened_spread = _type(facade, "Existential_spread").get(facade.make_existential_spread_value()).advance()(_stage(lambda: open_spread))
    opened_recursive = _type(facade, "Recursive_existential_function").get(facade.make_recursive_existential_function_value()).advance()(_stage(lambda: open_recursive))
    if native_i32(opened_spread) != 91 or native_i32(opened_recursive) != 92 or len(spread_payloads) != 1 or len(recursive_payloads) != 1:
        raise RuntimeError("existential continuation count changed")
    cycle_outer = facade.make_visible_cycle_outer_base()
    cycle = _type(facade, "Visible_cycle_outer")
    cycle_inner = cycle.get(cycle_outer)
    if type(cycle.get(cycle.mk(cycle_inner))) is not type(cycle_inner):
        raise RuntimeError("hidden carrier did not cut the visible outer recursion")
    comptime_outer = facade.make_visible_comptime_outer_base()
    comptime = _type(facade, "Visible_comptime_outer")
    comptime_inner = comptime.get(comptime_outer)
    if type(comptime.get(comptime.mk(comptime_inner))) is not type(comptime_inner):
        raise RuntimeError("hidden compile-time payload changed the visible outer boundary")
    for reader, wrong in [(facade.read_a, b), (facade.read_b, a)]:
        try:
            reader(wrong)
        except TypeError:
            pass
        else:
            raise RuntimeError("private payload access accepted a different nominal declaration")
    scalar_outputs = [
        ("a", out_a), ("b", out_b), ("constructor-only", out_c),
        ("projector-only", out_p), ("both-public", out_d),
        ("left-shared", out_l), ("right-shared", out_r),
        ("constructor-generic", constructor_generic_out),
        ("projector-generic", projector_generic_out),
        ("packed-function", packed_out),
        ("existential-unit", existential_out),
        ("existential-empty", existential_empty_out),
        ("recursive-both", recursive_both_out),
        ("recursive-constructor", recursive_constructor_out),
        ("recursive-projector", recursive_projector_out),
    ]
    for label, value in scalar_outputs:
        try:
            native = native_i32(value)
        except TypeError as error:
            raise RuntimeError(
                "facade did not preserve the selected testapi.I32 representation for "
                + label
                + ": "
                + repr(value)
            ) from error
        if type(native) is not int:
            raise RuntimeError(
                "facade did not preserve the selected testapi.I32 representation for " + label
            )
    pair_outputs = [constructor_pair_out, projector_pair_out]
    if any(
        type(value) is not dict
        or type(native_i32(value.get("left"))) is not int
        or type(native_i32(value.get("right"))) is not int
        for value in pair_outputs
    ):
        raise RuntimeError("facade did not preserve the compound product representation")
    _print(str(native_i32(out_a)) + "\n")
    _print(str(native_i32(out_b)) + "\n")
    _print(str(native_i32(out_c)) + "\n")
    _print(str(native_i32(out_p)) + "\n")
    _print(str(native_i32(out_d)) + "\n")
    _print(str(native_i32(out_l)) + "\n")
    _print(str(native_i32(out_r)) + "\n")
    _print(str(native_i32(constructor_pair_out["left"])) + " " + str(native_i32(constructor_pair_out["right"])) + "\n")
    _print(str(native_i32(projector_pair_out["left"])) + " " + str(native_i32(projector_pair_out["right"])) + "\n")
    _print(str(native_i32(constructor_generic_out)) + "\n")
    _print(str(native_i32(projector_generic_out)) + "\n")
    _print(str(native_i32(packed_out)) + "\n")
    _print(str(native_i32(existential_out)) + "\n")
    _print(str(native_i32(existential_empty_out)) + "\n")
    _print(str(native_i32(recursive_both_out)) + "\n")
    _print(str(native_i32(recursive_constructor_out)) + "\n")
    _print(str(native_i32(recursive_projector_out)) + "\n")
elif PROTOCOL == "export-nested-product-roundtrip":
    main = _base("main")
    out = _type(main, "Outer").get(main.make("nest", 7, 9))
    inner = _type(main, "Inner").get(out["right"])
    _print(str(out["left"]) + "\n")
    _print(str(inner["left"]) + "\n")
    _print(str(inner["right"]) + "\n")
elif PROTOCOL == "public-word-names":
    word_api = _root_base().word_api
    _print(str(word_api.read_word()) + "\n")
    _print(str(word_api._read_word()) + "\n")
    _print(str(word_api.read_word_()) + "\n")
    _print(str(word_api._read_word_()) + "\n")
    _print(str(word_api.read_word__()) + "\n")
    word_nodes = word_api.word_nodes
    boxed = word_nodes._WordBox__.mk(55)
    if word_nodes._WordBox__.get(boxed) != 55:
        raise RuntimeError("incorrect public nominal wrapper payload")
    _print(str(word_nodes._WordBox__.get(boxed)) + "\n")
    _print(str(word_nodes.keep_word(66)) + "\n")
    other_nodes = word_api.other_nodes
    pair = word_api.keep_pair({{"left": word_nodes._WordBox__.mk(77), "right": other_nodes._WordBox__.mk(88)}})
    _print(str(word_nodes._WordBox__.get(pair["left"])) + "\n")
    _print(str(other_nodes._WordBox__.get(pair["right"])) + "\n")
    try:
        other_nodes._WordBox__.get(pair["left"])
    except TypeError:
        pass
    else:
        raise RuntimeError("public same-leaf nominal identities collapsed")
elif PROTOCOL == "export-compound-input-once":
    api = _base("main")
    def line(value):
        _print(str(value) + "\n")
    direct = api.direct()
    line(direct["left"])
    line(direct["right"])
    callback_calls = 0
    def callback(_unit):
        global callback_calls
        callback_calls += 1
        line("callback")
        return {{"left": 9, "right": "callback-value"}}
    returned = api.callback(callback)
    if callback_calls != 1:
        raise RuntimeError("compound-input-once: callback count " + str(callback_calls))
    line(returned["left"])
    line(returned["right"])
    inner_type = _type(api, "Inner")
    outer_type = _type(api, "Outer")
    choice_type = _type(api, "Choice")
    inner = inner_type.mk({{"left": 11, "right": 13}})
    outer = outer_type.mk({{"left": "nest", "right": inner}})
    nested = outer_type.get(api.echo_outer(outer))
    nested_inner = inner_type.get(nested["right"])
    line(nested["left"])
    line(nested_inner["left"])
    line(nested_inner["right"])
    for index, choice in enumerate([api.first(17), api.middle(19, 23), api.last("choice", 29, 31)]):
        payload = choice_type.get(choice)
        rebuilt = choice_type.mk(payload)
        returned = choice_type.get(api.echo_choice(rebuilt))
        arm, value = _sum_view(returned, 3)
        if arm != index:
            raise RuntimeError("compound-input-once: selected arm changed")
        if arm == 0:
            line(value)
        elif arm == 1:
            inner = inner_type.get(value)
            line(inner["left"])
            line(inner["right"])
        else:
            outer = outer_type.get(value)
            inner = inner_type.get(outer["right"])
            line(outer["left"])
            line(inner["left"])
            line(inner["right"])
    line(api.echo_text("atomic"))
elif PROTOCOL == "export-curried-facade":
    _print(_base("main").pick("ku", "rz") + "\n")
    _print(str(_base("main").last(1, 2, 3)) + "\n")
elif PROTOCOL == "nested-curried-roundtrip":
    api = _base("api")
    join = lambda left: lambda right: left + "/" + right
    via_host = api.via_host(join)
    _print("via host: " + via_host("env-left")("env-right") + "\n")
    round_export = api.round_export(join)
    _print("round export: " + round_export("export-left")("export-right") + "\n")
elif PROTOCOL == "host-substituted-unit-callback":
    _print(_base("api").via_host(lambda _unit: "callback") + "\n")
elif PROTOCOL == "returned-forall-call-by-value":
    _base("main").main()
elif PROTOCOL == "returned-forall-host-failure":
    run = _base("main").main
    run()
    try:
        run()
    except RuntimeError as error:
        if str(error) != "produce failed":
            raise
        _print("caught\n")
    else:
        raise RuntimeError("produce did not fail")
elif PROTOCOL == "export-newtype-ignored-argument-roundtrip":
    main = _base("main")
    wrapped = main.from_i32(7)
    constant = _type(main, "Wrap").get(wrapped)
    scalar = _type(main, "Const").get(constant)
    if type(scalar) is not int or scalar != 7:
        raise RuntimeError("ignored type argument changed the public newtype carrier")
    try:
        _type(main, "Wrap").get({{"Wrap": {{"Const": 7}}}})
    except TypeError:
        pass
    else:
        raise RuntimeError("raw dictionary forged an opaque newtype")
    _print(str(main.to_i32(wrapped)) + "\n")
elif PROTOCOL == "recursive-newtype-boundary":
    main = _base("main")
    root_type = _type(main, "Root")
    payload = main.base_payload()
    root = root_type.mk(payload)
    kept = main.keep(root)
    projected = root_type.get(kept)
    _print(str(main.accept_payload(projected)) + "\n")
elif PROTOCOL == "facade-selector-collisions":
    api = _base("api")
    api.pkg()
    api.value()
    _base("host").value()
    _base("mod_api_value").value()
    foo = _base("foo")
    _print(str(getattr(foo, MODULE_SELECTORS["bar"]).value(9, 1)) + "\n")
    _print(str(_base("foo_bar").value(10, 2)) + "\n")
    _print(str(_base("i").value(41, 1)) + "\n")
    api.child_()
    _print("api.child function\n")
    getattr(api, MODULE_SELECTORS["child"]).value()
    _print("api/child module\n")
    child_type = _type(api, "Child")
    child = child_type.mk(30)
    child_type.get(child)
    _print("api.Child type\n")
elif PROTOCOL == "module-alias-scope-collision":
    a = _base("a")
    b = _base("b")
    a.consume(a.make())
    b.consume(b.make())
elif PROTOCOL == "export-wide-callable":
    main = _base("main")
    values = range({wide_callable_slot_count})
    out = main.select(*values)
    _print(str(out["left"]) + "\n")
    _print(str(out["right"]["left"]) + "\n")
    _print(str(out["right"]["right"]) + "\n")
    callback_args = _product(list(values))
    callback_out = main.make_select()(callback_args)
    _print(str(callback_out["left"]) + "\n")
    _print(str(callback_out["right"]["left"]) + "\n")
    _print(str(callback_out["right"]["right"]) + "\n")
else:
    raise RuntimeError("unhandled protocol " + PROTOCOL)
"#,
        module_path = python_string_literal(&package_module.display().to_string()),
        protocol_name = python_string_literal(driver),
        export_root = export_root,
        host_items = host_items,
        host_types = host_types,
        wide_callable_slot_count = WIDE_CALLABLE_SLOT_COUNT,
        box_frame = python_string_literal(&exact_host_type_frame("testapi", "Box")),
    )
}

fn host_items_literal(host_api: &HostApi, protocol: RunnerProtocol) -> String {
    let contract = protocol.contract();
    host_api::assert_host_api(contract, host_api);
    let paths = host_paths(host_api);
    let entries = host_api
        .functions
        .iter()
        .zip(contract.host_fns)
        .map(|(entry, binding)| {
            assert_eq!(entry.rendered.name, entry.identity.leaf);
            host_item_literal(
                &paths[&(entry.identity.module.clone(), entry.identity.leaf.clone())],
                binding,
                contract.host_types,
            )
        })
        .collect::<Vec<_>>();
    format!("[{}]", entries.join(", "))
}

fn host_types_literal(bindings: &[HostTypeBinding], host: &HostApi) -> String {
    // This oracle knows the fixed protocol, including the root namespaces its functions require.
    let mut occupied: std::collections::BTreeSet<String> = host_paths(host)
        .into_values()
        .filter_map(|(module, _)| {
            module
                .split('.')
                .next()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
        })
        .collect();
    let mut roles = bindings
        .iter()
        .filter(|binding| {
            matches!(
                binding.fixture,
                HostTypeFixture::Role(_) | HostTypeFixture::SelectedRole(_)
            )
        })
        .collect::<Vec<_>>();
    roles.sort_by_key(|binding| (binding.module, binding.leaf));
    let mut adapters = std::collections::BTreeMap::new();
    for role in roles {
        let mut allocate = |direction| {
            let mut name = format!("{}_{direction}", role.leaf.to_ascii_lowercase());
            while !occupied.insert(name.clone()) {
                name.push('_');
            }
            python_string_literal(&name)
        };
        adapters.insert(
            (role.module, role.leaf),
            format!("({}, {})", allocate("to_kio"), allocate("from_kio")),
        );
    }
    let entries = bindings
        .iter()
        .map(|binding| {
            let fixture = match binding.fixture {
                HostTypeFixture::Role(_) => "role",
                HostTypeFixture::SelectedRole(_) => "selected-role",
                HostTypeFixture::Array => "array",
                HostTypeFixture::Box => "box",
                HostTypeFixture::Token => "token",
                HostTypeFixture::Scalar => "scalar",
            };
            format!(
                "({}, {}, {}, {}, {})",
                python_string_literal(binding.module),
                python_string_literal(binding.leaf),
                python_string_literal(&exact_host_type_frame(binding.module, binding.leaf)),
                python_string_literal(fixture),
                adapters
                    .get(&(binding.module, binding.leaf))
                    .map_or("None", String::as_str),
            )
        })
        .collect::<Vec<_>>();
    format!("[{}]", entries.join(", "))
}

fn host_item_literal(
    path: &(String, String),
    binding: &HostFnBinding,
    host_types: &[HostTypeBinding],
) -> String {
    for role in binding.body.role_refs().into_iter().flatten() {
        role.resolve(host_types);
    }
    let roles = binding
        .body
        .role_refs()
        .into_iter()
        .flatten()
        .map(|role| {
            python_string_literal(&exact_host_type_frame(
                role.identity.module,
                role.identity.leaf,
            ))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let referenced_host_type = match binding.body {
        HostFnBodyKind::Array { array, .. } => Some(array),
        HostFnBodyKind::MakeScalar { scalar, .. }
        | HostFnBodyKind::ScalarOf { scalar, .. }
        | HostFnBodyKind::ScalarAs { scalar, .. }
        | HostFnBodyKind::ScalarIsTrue { scalar, .. } => Some(scalar),
        HostFnBodyKind::MakeToken { token, .. } | HostFnBodyKind::TokenValue { token, .. } => {
            Some(token)
        }
        HostFnBodyKind::BoxGet { box_type } | HostFnBodyKind::BoxMake { box_type } => {
            Some(box_type)
        }
        _ => None,
    };
    let carrier = referenced_host_type
        .map(|identity| {
            python_string_literal(&exact_host_type_frame(identity.module, identity.leaf))
        })
        .unwrap_or_else(|| "None".to_owned());
    let module = (!path.0.is_empty()).then_some(&path.0);
    let (tag, operation, kind) = python_host_body_descriptor(binding.body);
    format!(
        "({}, {}, {}, {}, {}, [{}], {})",
        module
            .as_ref()
            .map(|s| python_string_literal(s))
            .unwrap_or_else(|| "None".to_owned()),
        python_string_literal(&path.1),
        python_string_literal(tag),
        operation
            .map(python_string_literal)
            .unwrap_or_else(|| "None".to_owned()),
        kind.map(python_string_literal)
            .unwrap_or_else(|| "None".to_owned()),
        roles,
        carrier,
    )
}

fn exact_host_type_frame(module: &str, leaf: &str) -> String {
    let segments = if module.is_empty() {
        Vec::new()
    } else {
        module.split('/').collect::<Vec<_>>()
    };
    let mut out = format!("M{}_", segments.len());
    for segment in segments {
        let segment = host_api::host_name_core(segment);
        out.push_str(&format!("C{}_{segment}", segment.len()));
    }
    let leaf = host_api::host_name_core(leaf);
    out.push_str(&format!("N{}_{}", leaf.len(), leaf));
    out
}

fn python_host_body_descriptor(
    body: HostFnBodyKind,
) -> (&'static str, Option<&'static str>, Option<&'static str>) {
    match body {
        HostFnBodyKind::Print { .. } => ("print", None, None),
        HostFnBodyKind::Eprint { .. } => ("eprint", None, None),
        HostFnBodyKind::Exit { .. } => ("exit", None, None),
        HostFnBodyKind::ReadAsciiLine { .. } => ("read-ascii-line", None, None),
        HostFnBodyKind::StringConcat { .. } => ("string-concat", None, None),
        HostFnBodyKind::StringEq { .. } => ("string-eq", None, None),
        HostFnBodyKind::StringLen { .. } => ("string-len", None, None),
        HostFnBodyKind::StringSlice { .. } => ("string-slice", None, None),
        HostFnBodyKind::StringCodeAt { .. } => ("string-code-at", None, None),
        HostFnBodyKind::Loop => ("loop", None, None),
        HostFnBodyKind::LoopReentry => ("loop-reentry", None, None),
        HostFnBodyKind::NumericToString { value, .. } => {
            ("numeric-to-string", None, Some(value.fixture.role()))
        }
        HostFnBodyKind::BoolToString { .. } => ("bool-to-string", None, None),
        HostFnBodyKind::InstanceMark { .. } => ("instance-mark", None, None),
        HostFnBodyKind::PrintI32 { .. } => ("print-i32", None, None),
        HostFnBodyKind::StringToInt { .. } => ("string-to-int", None, None),
        HostFnBodyKind::Arithmetic { operation, number } => {
            ("arithmetic", Some(operation), Some(number.fixture.role()))
        }
        HostFnBodyKind::FloatArithmetic { operation, number } => (
            "float-arithmetic",
            Some(operation),
            Some(number.fixture.role()),
        ),
        HostFnBodyKind::Compare {
            operation, number, ..
        } => ("compare", Some(operation), Some(number.fixture.role())),
        HostFnBodyKind::Array { operation, .. } => ("array", Some(operation), None),
        HostFnBodyKind::MakeScalar { .. } => ("make-scalar", None, None),
        HostFnBodyKind::ScalarOf { value, .. } => ("scalar-of", None, Some(value.fixture.role())),
        HostFnBodyKind::ScalarAs { value, .. } => ("scalar-as", None, Some(value.fixture.role())),
        HostFnBodyKind::ScalarIsTrue { .. } => ("scalar-is-true", None, None),
        HostFnBodyKind::MakeToken { .. } => ("make-token", None, None),
        HostFnBodyKind::TokenValue { .. } => ("token-value", None, None),
        HostFnBodyKind::ChooseRight { .. } => ("choose-right", None, None),
        HostFnBodyKind::BoxGet { .. } => ("box-get", None, None),
        HostFnBodyKind::BoxMake { .. } => ("box-make", None, None),
        HostFnBodyKind::CallStep { .. } => ("call-step", None, None),
        HostFnBodyKind::DirectSumForallEcho { .. } => ("direct-sum-forall-echo", None, None),
        HostFnBodyKind::MakePairCallback { .. } => ("make-pair-callback", None, None),
        HostFnBodyKind::MakeStep { .. } => ("make-step", None, None),
        HostFnBodyKind::ApplyPoly { .. } => ("apply-poly", None, None),
        HostFnBodyKind::MakePairStructural { .. } => ("make-pair-structural", None, None),
        HostFnBodyKind::ProducePair { .. } => ("produce-pair", None, None),
        HostFnBodyKind::SumToString { .. } => ("sum-to-string", None, None),
        HostFnBodyKind::RoundFunctor | HostFnBodyKind::RoundMonad => {
            ("round-dictionary", None, None)
        }
        HostFnBodyKind::RoundPicker => ("round-picker", None, None),
        HostFnBodyKind::RoundPolyThunk => ("round-poly-thunk", None, None),
        HostFnBodyKind::RoundPolyUnitSlot => ("round-poly-unit-slot", None, None),
        HostFnBodyKind::StagedSecond { .. } => ("staged-second", None, None),
        HostFnBodyKind::NestedCurriedRoundtrip { .. } => ("nested-curried-roundtrip", None, None),
        HostFnBodyKind::InvokeSubstitutedUnitCallback { .. } => {
            ("invoke-substituted-unit-callback", None, None)
        }
        HostFnBodyKind::ReturnedForallUnit => ("returned-forall-unit", None, None),
        HostFnBodyKind::ForallStageEffects => ("forall-stage-effects", None, None),
        HostFnBodyKind::ObservePacked { .. } => ("observe-packed", None, None),
        HostFnBodyKind::SupplyPacked => ("supply-packed", None, None),
        HostFnBodyKind::TraceUnit { text } => ("trace-unit", Some(text), None),
        HostFnBodyKind::StagedUnitCall => ("staged-unit-call", None, None),
        HostFnBodyKind::UnreachableI32Print { .. } => ("unreachable-i32-print", None, None),
    }
}

fn python_command() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

fn python_driver(protocol: RunnerProtocol) -> &'static str {
    match protocol.contract().execution {
        ProtocolExecution::CompileOnly => "__compile_only__",
        ProtocolExecution::ConstructOnly => "__construct_only__",
        ProtocolExecution::Invoke(ExportDriver::Main { .. }) => "__main__",
        ProtocolExecution::Invoke(ExportDriver::NamespaceRoundtrip) => "export-namespace-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::CallbackRoundtrip) => "export-callback-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::ModuleRoundtrip) => "export-module-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::MultilabelRoundtrip) => {
            "export-multi-label-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::PolyRoundtrip) => "export-poly-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::PolyCallbackRoundtrip) => {
            "export-poly-callback-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::StructuralRoundtrip) => {
            "export-structural-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::ScalarRoundtrip) => "export-scalar-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::NumericLiteralValues) => "numeric-literal-values",
        ProtocolExecution::Invoke(ExportDriver::SameArtifactExchange) => "same-artifact-exchange",
        ProtocolExecution::Invoke(ExportDriver::DirectSumForallBoundary) => {
            "direct-sum-forall-boundary"
        }
        ProtocolExecution::Invoke(ExportDriver::HostOwnedRoundtrip) => {
            "export-host-owned-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::OpaqueProductRoundtrip) => {
            "opaque-product-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::OpaqueCompoundRoundtrip) => {
            "opaque-compound-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::GenericNominalOpaqueRoundtrip) => {
            "generic-nominal-opaque-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::CallableSlotsRoundtrip) => {
            "export-callable-slots-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::IncomingCallableViews) => "incoming-callable-views",
        ProtocolExecution::Invoke(ExportDriver::IncomingCallableStages) => {
            "incoming-callable-stages"
        }
        ProtocolExecution::Invoke(ExportDriver::RustCallbackAliases) => "rust-callback-aliases",
        ProtocolExecution::Invoke(ExportDriver::FunctorDictRoundtrip) => {
            "export-functor-dict-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::HostExistentialRoundtrip) => {
            "host-existential-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::PositionalProductRoundtrip) => {
            "export-positional-product-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::TypeRoundtrip) => "export-type-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::TypeOnlyRoundtrip) => "export-type-only-roundtrip",
        ProtocolExecution::Invoke(ExportDriver::NewtypeSumRoundtrip) => {
            "export-newtype-sum-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::NewtypeScalarRoundtrip) => {
            "export-newtype-scalar-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::NewtypeIgnoredArgumentRoundtrip) => {
            "export-newtype-ignored-argument-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::RecursiveNewtypeBoundary) => {
            "recursive-newtype-boundary"
        }
        ProtocolExecution::Invoke(ExportDriver::NewtypeVisibilityFacade) => {
            "newtype-visibility-facade"
        }
        ProtocolExecution::Invoke(ExportDriver::PublicWordNames) => "public-word-names",
        ProtocolExecution::Invoke(ExportDriver::NestedProductRoundtrip) => {
            "export-nested-product-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::CompoundInputOnce) => "export-compound-input-once",
        ProtocolExecution::Invoke(ExportDriver::CurriedFacade) => "export-curried-facade",
        ProtocolExecution::Invoke(ExportDriver::NestedCurriedRoundtrip) => {
            "nested-curried-roundtrip"
        }
        ProtocolExecution::Invoke(ExportDriver::HostSubstitutedUnitCallback) => {
            "host-substituted-unit-callback"
        }
        ProtocolExecution::Invoke(ExportDriver::ReturnedForallCallByValue) => {
            "returned-forall-call-by-value"
        }
        ProtocolExecution::Invoke(ExportDriver::ReturnedForallHostFailure) => {
            "returned-forall-host-failure"
        }
        ProtocolExecution::Invoke(ExportDriver::FacadeSelectorCollisions) => {
            "facade-selector-collisions"
        }
        ProtocolExecution::Invoke(ExportDriver::ModuleAliasScopeCollision) => {
            "module-alias-scope-collision"
        }
        ProtocolExecution::Invoke(ExportDriver::WideCallable) => "export-wide-callable",
        ProtocolExecution::Invoke(ExportDriver::Coexist) => {
            unreachable!("coexist uses the dedicated two-artifact path")
        }
    }
}

fn python_string_literal(s: &str) -> String {
    let mut out = String::from("'");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn package_py_module(dir: &Path, namespace: &str) -> Result<PathBuf, String> {
    let path = dir.join("src").join(namespace).join("__init__.py");
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "expected Python package module `{}` for artifact namespace `{namespace}`",
            path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn host_paths_distinguish_modules_functions_and_keyword_fallbacks() {
        let mut host =
            host_api::dynamic_host_api(RunnerProtocol::FacadeSelectorCollisions.contract());
        let template = host
            .functions
            .first()
            .expect("protocol has a host function")
            .clone();
        host.functions.clear();
        for (module, leaf) in [
            ("api", "users"),
            ("api/users", "echo"),
            ("api", "from"),
            ("api", "from_"),
            ("foo/bar", "echo"),
            ("foo_bar", "echo"),
        ] {
            let mut item = template.clone();
            item.identity = host_api::HostItemIdentity::new(module, leaf);
            host.functions.push(item);
        }
        let paths = host_paths(&host);
        assert_eq!(
            paths[&("foo/bar".into(), "echo".into())],
            ("foo.bar".into(), "echo".into())
        );
        assert_eq!(
            paths[&("foo_bar".into(), "echo".into())],
            ("foo_bar".into(), "echo".into())
        );
        assert_eq!(
            paths[&("api".into(), "users".into())],
            ("api".into(), "users_".into())
        );
        assert_eq!(
            paths[&("api/users".into(), "echo".into())],
            ("api.users".into(), "echo".into())
        );
        assert_eq!(
            paths[&("api".into(), "from".into())],
            ("api".into(), "from_".into())
        );
        assert_eq!(
            paths[&("api".into(), "from_".into())],
            ("api".into(), "from__".into())
        );
    }

    fn temp_dir(label: &str) -> PathBuf {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "kio-test-runner-python-{label}-{}-{n}",
            process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn all_protocols() -> &'static [RunnerProtocol] {
        RunnerProtocol::ALL
    }

    fn run_fixture_driver(module_source: &str, protocol: RunnerProtocol) -> process::Output {
        let dir = temp_dir("main-contract");
        let module_path = dir.join("fixture.py");
        fs::write(&module_path, module_source).expect("write fake package");
        let output = driver_command(&build_driver_script(&module_path, protocol))
            .output()
            .expect("run python driver");
        let _ = fs::remove_dir_all(&dir);
        output
    }

    #[test]
    fn unicode_driver_output_is_independent_of_the_locale() {
        let output = driver_command(r#"print("\u2014", end="")"#)
            .env("LC_ALL", "C")
            .env("PYTHONCOERCECLOCALE", "0")
            .env("PYTHONUTF8", "0")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, "—".as_bytes());
    }

    #[test]
    fn keyword_callable_names_keep_affixes_distinct() {
        assert_eq!(callable_name("return"), "return_");
        assert_eq!(callable_name("return_"), "return__");
        assert_eq!(callable_name("return__"), "return___");
        assert_eq!(callable_name("_return"), "_return");
        assert_eq!(callable_name("match"), "match");
        assert_eq!(facade_module_selector("class", false), "class_");
        assert_eq!(facade_module_selector("class_", false), "class_");
        assert_eq!(facade_type_selector("_Foo_bar_"), "_FooBar_");
        assert_eq!(facade_type_selector("True"), "True_");
    }

    #[test]
    fn exact_api_main_is_required_and_invoked() {
        let output = run_fixture_driver(
            "import types\ndef create(host):\n    return types.SimpleNamespace(api=types.SimpleNamespace(main=lambda: None))\n",
            RunnerProtocol::EmptyApiMain,
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn generated_driver_uses_native_facade_selectors() {
        let script = build_driver_script(
            Path::new("fixture.py"),
            RunnerProtocol::NewtypeVisibilityFacade,
        );
        assert!(script.contains("'types': 'types'"));
        assert!(script.contains("'Constructor_only': 'ConstructorOnly'"));
    }

    #[test]
    fn public_word_names_driver_pins_affixes_and_nested_selectors() {
        let script = build_driver_script(Path::new("fixture.py"), RunnerProtocol::PublicWordNames);
        for literal in [
            "word_api.read_word()",
            "word_api._read_word()",
            "word_api.read_word_()",
            "word_api._read_word_()",
            "word_api.read_word__()",
            "word_nodes = word_api.word_nodes",
            "word_nodes._WordBox__.mk(55)",
            "word_nodes._WordBox__.get(boxed)",
            "word_nodes.keep_word(66)",
            "other_nodes = word_api.other_nodes",
            "pair = word_api.keep_pair({\"left\": word_nodes._WordBox__.mk(77), \"right\": other_nodes._WordBox__.mk(88)})",
            "word_nodes._WordBox__.get(pair[\"left\"])",
            "other_nodes._WordBox__.get(pair[\"right\"])",
            "try:\n        other_nodes._WordBox__.get(pair[\"left\"])\n    except TypeError:\n        pass\n    else:\n        raise RuntimeError(\"public same-leaf nominal identities collapsed\")",
        ] {
            assert!(script.contains(literal), "{script}");
        }
    }

    #[test]
    fn selector_collision_oracle_checks_each_role_adapter() {
        let script = build_driver_script(
            Path::new("fixture.py"),
            RunnerProtocol::FacadeSelectorCollisions,
        );
        assert!(
            script
                .contains("for ns, leaf, _tag, _operation, _kind, _roles, _carrier in HOST_ITEMS")
        );
        assert!(script.contains("expected.update(adapters)"));
        assert!(script.contains("('i32_to_kio___', 'i32_from_kio___')"));
    }

    #[test]
    fn multilabel_driver_uses_the_exact_type_selector() {
        let script = build_driver_script(
            Path::new("fixture.py"),
            RunnerProtocol::ExportMultilabelRoundtrip,
        );
        assert!(script.contains("'A': 'A'"));
        assert!(script.contains("a = getattr(main, TYPE_SELECTORS[\"A\"])"));
        assert!(!script.contains("main.A"));
    }

    #[test]
    fn missing_or_non_callable_exact_main_is_an_error() {
        let missing = run_fixture_driver(
            "import types\ndef create(host):\n    return types.SimpleNamespace(main=types.SimpleNamespace(main=lambda: None))\n",
            RunnerProtocol::EmptyApiMain,
        );
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr).contains("missing main module `api`"));

        let non_callable = run_fixture_driver(
            "import types\ndef create(host):\n    return types.SimpleNamespace(api=types.SimpleNamespace(main=1))\n",
            RunnerProtocol::EmptyApiMain,
        );
        assert!(!non_callable.status.success());
        assert!(
            String::from_utf8_lossy(&non_callable.stderr)
                .contains("main export `api/main` is missing or not callable")
        );
    }

    #[test]
    fn generated_host_constructs_applicable_protocol_bodies_and_rejects_rust_only() {
        let dir = temp_dir("all-host-bodies");
        let module_path = dir.join("fake_pkg.py");
        fs::write(&module_path, "def create(host):\n    return object()\n")
            .expect("write fake package");

        for protocol in all_protocols() {
            if protocol.contract().execution == ProtocolExecution::Invoke(ExportDriver::Coexist) {
                continue;
            }
            let script = build_driver_script(&module_path, *protocol).replace(
                "\nmodule = _load_package(MODULE_PATH)",
                "\nsys.exit(0)\nmodule = _load_package(MODULE_PATH)",
            );
            let output = driver_command(&script).output().expect("run python3");

            if *protocol == RunnerProtocol::RustCallbackAliases {
                assert!(!output.status.success(), "Rust-only protocol was accepted");
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains(
                        "rust-callback-aliases tests the Rust public naming contract only"
                    ),
                    "unexpected rejection: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                continue;
            }

            assert!(
                output.status.success(),
                "python driver failed while constructing host for {}:\nstdout:\n{}\nstderr:\n{}",
                protocol.name(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_type_frames_keep_disjoint_source_paths() {
        assert_eq!(exact_host_type_frame("api", "Box"), "M1_C3_apiN3_Box");
        assert_ne!(
            exact_host_type_frame("a/b", "Box"),
            exact_host_type_frame("a_b", "Box")
        );
    }

    #[test]
    fn host_body_descriptors_do_not_depend_on_function_leaf() {
        let string = protocol::HostRoleRef::new("testapi", "String", protocol::RoleFixture::String);
        let i64 = protocol::HostRoleRef::new("testapi", "I64", protocol::RoleFixture::I64);
        let host_types = [
            HostTypeBinding::role("testapi", "String", protocol::RoleFixture::String),
            HostTypeBinding::role("testapi", "I64", protocol::RoleFixture::I64),
        ];
        let string_concat = HostFnBinding {
            module: "odd/module",
            leaf: "add_i128",
            body: HostFnBodyKind::StringConcat { string },
        };
        assert_eq!(
            host_item_literal(
                &("odd.module".into(), "add_i128".into()),
                &string_concat,
                &host_types
            ),
            "('odd.module', 'add_i128', 'string-concat', None, None, ['M1_C7_testapiN6_String'], None)"
        );

        let arithmetic = HostFnBinding {
            module: "",
            leaf: "print",
            body: HostFnBodyKind::Arithmetic {
                operation: "mul",
                number: i64,
            },
        };
        assert_eq!(
            host_item_literal(&("".into(), "print".into()), &arithmetic, &host_types),
            "(None, 'print', 'arithmetic', 'mul', 'i64', ['M1_C7_testapiN3_I64'], None)"
        );
    }

    #[test]
    fn selected_role_host_types_get_distinct_exact_type_frames() {
        let contract = RunnerProtocol::HostTypeRoundtrip.contract();
        let literal =
            host_types_literal(contract.host_types, &host_api::dynamic_host_api(contract));
        assert!(literal.contains("'M1_C7_testapiN5_Count', 'selected-role'"));
        assert!(literal.contains("'M1_C7_testapiN3_I32', 'selected-role'"));
        assert!(literal.contains("'M1_C7_testapiN6_String', 'selected-role'"));
        assert_ne!(
            exact_host_type_frame("testapi", "Count"),
            exact_host_type_frame("testapi", "I32")
        );
    }

    #[test]
    fn selected_role_driver_keeps_equal_primitive_roles_distinct() {
        let module = r#"import types
def create(host):
    def main():
        count = host.count_from_kio(40)
        two = host.count_from_kio(2)
        exact_i32 = host.i32_from_kio(37)
        if type(count) is type(exact_i32):
            raise RuntimeError("Count and I32 aliases collapsed")
        total = host.testapi.arith.add_count(count, two)
        if host.count_to_kio(total) != 42:
            raise RuntimeError("Count adapter lost the host result")
        rendered = host.testapi.fmt.count_to_string(total)
        if host.string_to_kio(rendered) != "42":
            raise RuntimeError("String adapter lost the formatter result")
        host.testapi.io.print(rendered)
    return types.SimpleNamespace(
        testapi=types.SimpleNamespace(main=types.SimpleNamespace(main=main)))
"#;
        let output = run_fixture_driver(module, RunnerProtocol::HostTypeRoundtrip);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), "42");
    }

    #[test]
    fn parameterized_host_fixture_uses_the_emitted_declaration_carrier() {
        let module = r#"import types
class BoxStorage:
    def __init__(self, value): self.value = value
    def __class_getitem__(cls, _args): return cls
    @classmethod
    def from_native(cls, value): return cls(value)
    @classmethod
    def to_native(cls, value): return value.value
def create(host):
    def main():
        box = host.testapi.arith.box_make(42)
        if type(box) is not BoxStorage:
            raise RuntimeError("Box did not use the emitted carrier")
        if host.testapi.arith.box_get(box) != 42:
            raise RuntimeError("Box carrier did not round-trip")
    return types.SimpleNamespace(
        testapi=types.SimpleNamespace(main=types.SimpleNamespace(main=main)))
"#;
        let output = run_fixture_driver(module, RunnerProtocol::HostGenericTypeRoundtrip);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
