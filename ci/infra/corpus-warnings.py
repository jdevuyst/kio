"""Check the exact diagnostics from one corpus compiler invocation."""
import json
import os
import shlex
import subprocess
import sys
from pathlib import Path


def report_path(value):
    if isinstance(value, str):
        return Path(value)
    if not isinstance(value, dict) or len(value) != 1:
        raise ValueError("expected a Unicode path or a tagged native path")
    (tag, units), = value.items()
    if os.name == "posix" and tag == "Unix":
        limit = 0xff
    elif os.name == "nt" and tag == "Windows":
        limit = 0xffff
    else:
        raise ValueError(f"unexpected native path encoding: {tag}")
    if not isinstance(units, list) or not all(
        type(unit) is int and 0 <= unit <= limit for unit in units
    ):
        raise ValueError(f"invalid units in {tag} path")
    if tag == "Unix":
        return Path(os.fsdecode(bytes(units)))
    raw = b"".join(unit.to_bytes(2, "little") for unit in units)
    return Path(raw.decode("utf-16-le", errors="surrogatepass"))


def invalid_root(marker):
    data = marker.read_bytes()
    if os.name == "nt" and data.endswith(b"\r\n"):
        data = data.removesuffix(b"\r\n")
    else:
        data = data.removesuffix(b"\n")
    return Path(os.fsdecode(data)).resolve()


def source_key(warning):
    span = warning["span"]
    key = [report_path(warning["path"]).as_posix(), warning["kind"], span["start"], span["end"]]
    if warning.get("declaration") is not None:
        key.append(warning["declaration"])
    return key


def load_expectations(case):
    path = case / "expected.warnings.json"
    if not path.exists():
        return {}
    expectations = json.loads(path.read_text(encoding="utf-8"))
    for package, selection in expectations.items():
        if "created_by_script" in selection and (
            selection["created_by_script"] is not True
            or not selection.get("source") or not (case / "run.sh").is_file()
        ):
            raise ValueError(f"{package}: created_by_script needs source warnings and a case script")
        if "prime_parse_error" in selection:
            manifest = case / (package + ".pkg.kio")
            if "/" not in package or not manifest.is_file() or not selection["prime_parse_error"].strip():
                raise ValueError(f"{package}: expected Prime parse error needs a scoped package and diagnostic")
        if not selection.get("reason", "").strip():
            raise ValueError(f"{package}: expected warnings need a reason")
        for command, outcome in selection.get("operations", {}).items():
            options = outcomes(outcome)
            if not options or not all(isinstance(item, dict) for item in options):
                raise ValueError(f"{package}: expected warning sets for {command}")
        if not selection.get("source") and not selection.get("operations"):
            raise ValueError(f"{package}: empty warning expectation")
    return expectations


def expectation_key(case, record, expectations):
    case = case.resolve()
    root = report_path(record["root"]).resolve()
    if root.is_relative_to(case):
        key = (root.relative_to(case) / record["package"]).as_posix()
        if key in expectations:
            return key
    return record["package"]


def operation_key(entry, command, record):
    arguments = record.get("arguments")
    if arguments:
        exact = shlex.join(arguments)
        if exact in entry.get("operations", {}):
            return exact
    return command


def outcomes(expectation):
    return expectation if isinstance(expectation, list) else [expectation]


def operational_warnings(record):
    return {key: value for key, value in record["operational"].items() if value}


def check_invocation(case, command, report):
    expected = load_expectations(case)
    success = True
    for line in report.read_text(encoding="utf-8").splitlines():
        record = json.loads(line)
        package = expectation_key(case, record, expected)
        entry = expected.get(package, {})
        wanted = actual = []
        if not report.name.startswith("emitted."):
            wanted = sorted(entry.get("source", []))
            actual = sorted(map(source_key, record["warnings"]))
        operation = entry.get("operations", {}).get(operation_key(entry, command, record), {})
        diagnostics = operational_warnings(record)
        if wanted != actual or diagnostics not in outcomes(operation):
            print(f"{command} {package}: warning set differs", file=sys.stderr)
            for label, source, op in (("expected", wanted, operation), ("actual", actual, diagnostics)):
                print(f"  {label} {json.dumps(source)} {json.dumps(op)}", file=sys.stderr)
            success = False
    return success


def records(directory):
    # Emitted artifacts have separate reports and cannot witness an authored input.
    for path in directory.glob("report.*"):
        command = path.name.split(".")[1]
        for line in path.read_text(encoding="utf-8").splitlines():
            yield command, json.loads(line)


def static_inputs(case):
    work = case / "workdir"
    roots = set()
    has_work_source = False
    for parent, directories, files in os.walk(case):
        parent = Path(parent)
        if ".kio-generated" in files or (parent != case and "expected.exit" in files):
            directories.clear()
            continue
        directories[:] = [
            d for d in directories if not d.startswith(".") and d not in {"out", "target"}
        ]
        for name in files:
            if name.endswith(".pkg.kio") and (parent / name).is_file():
                roots.add(parent)
            if name.endswith(".kio") and parent.is_relative_to(work):
                has_work_source = True
    if has_work_source and not any(root.is_relative_to(work) for root in roots):
        roots.add(work)
    return sorted(roots)


def check_unit(case, directory, compiler, cache_workdir=False, checks_only=False):
    # A sampled unit may only have formatter or artifact checks. Check each
    # tracked package that had no successful compilation of its actual root.
    expected = load_expectations(case)
    seen = {report_path(record["root"]).resolve() for _, record in records(directory)}
    invalid = {invalid_root(path) for path in directory.glob("invalid.*")}
    # A Prime case may load the signature of a dependency written in full
    # Kio. Its standalone sources have a distinct, explicit parse-error oracle.
    prime_errors = {
        (case / key).parent: (key, entry["prime_parse_error"])
        for key, entry in expected.items() if "prime_parse_error" in entry
    }
    if prime_errors:
        version = subprocess.run([compiler, "--version"], capture_output=True, check=True)
        if not version.stdout.startswith(b"kio-prime "):
            prime_errors = {}
    rejected_prime_inputs = set()
    for root in static_inputs(case):
        if root not in prime_errors and (root.resolve() in seen or root.resolve() in invalid):
            continue
        # A cache-enabled check can reuse validated package or module data.
        # The report still identifies this authored workdir.
        options = [] if cache_workdir and not expected and root == case / "workdir" else ["--no-cache"]
        command = subprocess.run([compiler, *options, "check"], cwd=root, capture_output=True)
        if root in prime_errors:
            key, diagnostic = prime_errors[root]
            if command.returncode != 11 or diagnostic.encode() not in command.stderr:
                print(f"{key}: expected a Prime parse error containing {diagnostic!r}", file=sys.stderr)
                sys.stderr.buffer.write(command.stderr)
                return False
            rejected_prime_inputs.add(key)
            continue
        if command.returncode not in {0, 10, 11, 12, 13, 14, 15, 16, 20, 30}:
            sys.stderr.buffer.write(command.stderr)
            return False
        if command.returncode == 0 and not any(
            report_path(record["root"]).resolve() == root.resolve() for _, record in records(directory)
        ):
            print(f"{root}: successful package check produced no warning report", file=sys.stderr)
            return False
        # Invalid-source cases have a separate error oracle and no lint set.
    seen_packages = set()
    observed = {}
    for command, record in records(directory):
        package = expectation_key(case, record, expected)
        if package in expected:
            seen_packages.add(package)
            entry = expected[package]
            key = operation_key(entry, command, record)
            if key in entry.get("operations", {}):
                observed.setdefault((package, key), []).append(operational_warnings(record))
    failures = sorted(directory.glob("failed.*"))
    for failure in failures:
        sys.stderr.write(failure.read_text(encoding="utf-8"))
    ok = not failures
    for package, selection in expected.items():
        if checks_only and (not selection.get("source") or selection.get("created_by_script")):
            continue
        if package not in seen_packages and package not in rejected_prime_inputs:
            print(f"{case.name}: unexercised warning expectation for {package}", file=sys.stderr)
            ok = False
        if checks_only:
            continue
        for key, expectation in selection.get("operations", {}).items():
            seen = observed.get((package, key), [])
            for outcome in outcomes(expectation):
                if outcome not in seen:
                    print(f"{case.name}: {package}: {key} never produced {json.dumps(outcome)}", file=sys.stderr)
                    ok = False
    return ok


if __name__ == "__main__":
    try:
        if sys.argv[1] == "unit":
            options = sys.argv[5:]
            if set(options) - {"--cache-workdir", "--checks-only"}:
                raise ValueError(f"unknown unit options: {options}")
            ok = check_unit(
                Path(sys.argv[2]), Path(sys.argv[3]), str(Path(sys.argv[4]).resolve()),
                cache_workdir="--cache-workdir" in options, checks_only="--checks-only" in options,
            )
        else:
            ok = check_invocation(Path(sys.argv[2]), sys.argv[1], Path(sys.argv[3]))
    except (OSError, KeyError, TypeError, ValueError) as error:
        print(f"invalid corpus warning result: {error}", file=sys.stderr)
        ok = False
    sys.exit(0 if ok else 1)
