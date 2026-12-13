"""Discover installed runtimes and prepare their POSIX worker environments."""

import hashlib
import itertools
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
from typing import NamedTuple


class Tool(NamedTuple):
    command: str
    flag: str
    prefix: str
    # Siblings belong to the same installation. Helpers can come from PATH
    # or another store, and must work with this particular compiler.
    siblings: tuple[str, ...] = ()
    helpers: tuple[str, ...] = ()

    def reported_version(self, env):
        output = probe(self.command, self.flag, env)
        match = re.search(self.prefix + r"(\d+(?:\.\d+)*)(?=\s|$)", output, re.M)
        return match[1] if match else None


TOOLS = {
    "js": Tool("node", "--version", r"^v"),
    "ts": Tool("tsc", "--version", r"^Version ", helpers=("node",)),
    "python": Tool("python" if os.name == "nt" else "python3", "--version", r"^Python ",
                   helpers=("node", "pyright")),
    "rust": Tool("rustc", "--version", r"^rustc ", siblings=("cargo",)),
    "go": Tool("go", "version", r"^go version go"),
    "java": Tool("javac", "-version", r"^javac ", siblings=("java", "jar"), helpers=("mvn",)),
    "swift": Tool("swiftc", "--version", r"Swift version ", siblings=("swift", "swift-package")),
    "haskell": Tool("ghc", "--numeric-version", r"^", siblings=("ghc-pkg",), helpers=("cabal",)),
}


def settings(language, directory):
    """Use the same overrides to probe a candidate and run its cases."""
    changes = dict(MISE_AUTO_INSTALL="0", MISE_EXEC_AUTO_INSTALL="0", MISE_OFFLINE="1",
                   RUSTUP_AUTO_INSTALL="0")
    if language == "java":
        changes["JAVA_HOME"] = os.path.dirname(directory)
    elif language == "go":
        changes.update(GOROOT=None, GOENV="off", GOTOOLCHAIN="local")
    elif language == "python":
        changes["PYTHONHOME"] = None
    elif language == "rust":
        changes.update(RUSTC=None, RUSTDOC=None, RUSTUP_TOOLCHAIN=None)
    return changes


def directories():
    """PATH takes precedence over additional installations of the same version."""
    for entry in os.get_exec_path():
        if os.path.isabs(entry):
            yield Path(entry)
    home = Path.home()
    data = Path(os.environ.get("XDG_DATA_HOME", home / ".local/share"))
    root = Path(os.environ.get("KIO_TOOLCHAINS_ROOT", Path(__file__).resolve().parents[2] / ".toolchains"))
    stores = (Path(os.environ.get("MISE_DATA_DIR", data / "mise")),
              Path(os.environ.get("KIO_GENERAL_MISE_DATA_DIR", data / "mise")),
              root / "mise/data")
    for store in dict.fromkeys(stores):
        for pattern in ("*/*/bin", "npm-*/*/node_modules/.bin", "maven/*/apache-maven-*/bin"):
            yield from sorted((store / "installs").glob(pattern))
    for rustup in (root / "rustup", Path(os.environ.get("RUSTUP_HOME", home / ".rustup"))):
        yield from sorted(rustup.glob("toolchains/*/bin"))
    yield from sorted((root / "ghcup").glob("cabal/*"))
    ghcup = "ghcup" if os.name == "nt" else ".ghcup"
    for base in (root / "ghcup", Path(os.environ.get("GHCUP_INSTALL_BASE_PREFIX", home))):
        yield from sorted((base / ghcup).glob("ghc/*/bin"))
        yield base / ghcup / "bin"


def safe_path(path):
    return not any(c in str(path) for c in ("\t", "\r", "\n", os.pathsep))


def executable_dirs():
    seen = set()
    for path in directories():
        if not path.is_absolute() or not path.is_dir() or path.name == "shims":
            continue
        try:
            real = path.resolve()
        except (OSError, RuntimeError):
            continue
        if not safe_path(real):
            continue
        if real not in seen:
            seen.add(real)
            yield str(real)


def probe(command, flag, env):
    program = shutil.which(command, path=env["PATH"])
    if not program:
        return ""
    try:
        return subprocess.check_output(
            [program, flag], env=env, timeout=8, stdin=subprocess.DEVNULL,
            stderr=subprocess.STDOUT, text=True, errors="replace",
        )
    except (OSError, subprocess.SubprocessError):
        return ""


def version(line):
    return tuple(map(int, line.split(".")))


def installations(tool, dirs):
    seen = set()
    for directory in dirs:
        program = shutil.which(tool.command, path=directory)
        if not program:
            continue
        if tool.command == "javac":
            # Resolve system alternatives to the JDK that owns the compiler.
            try:
                kit_bin = Path(program).resolve(strict=True).parent
            except (OSError, RuntimeError):
                continue
            kit = kit_bin.parent
            if (kit_bin.name != "bin" or not (kit / "release").is_file()
                    or not (kit / "lib/modules").is_file() or not safe_path(kit_bin)):
                continue
            directory = str(kit_bin)
        if directory in seen:
            continue
        seen.add(directory)
        if all(shutil.which(name, path=directory) for name in (tool.command, *tool.siblings)):
            yield directory


def search_paths(tool, directory, helpers):
    # Try a helper before the compiler only if necessary. A directory may
    # contain both, so check which executable each PATH would actually use.
    required = (tool.command, *tool.siblings)
    for extra in itertools.product(*helpers):
        selected = {name: directory for name in required}
        selected.update(zip(tool.helpers, extra))
        # At most three directories. Only run probes after resolving every
        # executable to the intended installation.
        for order in itertools.permutations(dict.fromkeys(selected.values())):
            path = os.pathsep.join(order)
            if all(shutil.which(name, path=path) == shutil.which(name, path=owner)
                   for name, owner in selected.items()):
                yield path
                break


def usable_companion(name, env):
    # Node also runs the TypeScript and Python checkers. Use the same
    # executable test whether it is selected directly or as a helper.
    if name == "node":
        return TOOLS["js"].reported_version(env) is not None
    return bool(probe(name, "--version", env))


def candidates(language, dirs):
    tool = TOOLS[language]
    helpers = [[d for d in dirs if shutil.which(name, path=d)] for name in tool.helpers]
    versions = {}
    for directory in installations(tool, dirs):
        env = {**os.environ, **settings(language, directory)}
        env = {k: v for k, v in env.items() if v is not None}
        for search in search_paths(tool, directory, helpers):
            env["PATH"] = search + os.pathsep + os.environ["PATH"]
            number = tool.reported_version(env)
            if not number:
                continue
            if version(number) in versions:
                break
            if not all(usable_companion(name, env) for name in (*tool.siblings, *tool.helpers)):
                continue
            if os.name == "nt":
                search = subprocess.check_output(["cygpath", "-up", search], text=True).strip()
            digest = hashlib.sha256(search.encode()).hexdigest()[:16]
            versions[version(number)] = (f"local-{number}-{digest}", search, directory)
            break
    return versions


def activate(language, identity):
    """Render one selected environment. Inventory fields are data, never code."""
    for line in sys.stdin:
        fields = line.rstrip("\n").split("\t")
        if len(fields) != 7 or fields[:4] != [language, identity, "local", "ready"]:
            continue
        _, _, _, _, _, search, directory = fields
        changes = settings(language, directory)
        changes.update(KIO_TOOLCHAIN_ENVIRONMENT=identity, KIO_TOOLCHAIN_IDENTITY=identity)
        if language == "swift" and sys.platform == "darwin":
            changes["SDKROOT"] = os.environ.get("SDKROOT") or subprocess.check_output(
                ["xcrun", "--sdk", "macosx", "--show-sdk-path"], text=True,
            ).strip()
        # Only fixed names from settings are written as shell syntax.
        print(f'export PATH={shlex.quote(search)}:"$PATH"')
        for key, value in changes.items():
            if value is None:
                print(f"unset {key}")
            else:
                print(f"export {key}={shlex.quote(value)}")
        return
    sys.exit(f"error: no verified local tools for {language}/{identity}")


def main():
    # TSV is consumed by POSIX tools, including Git Bash on Windows.
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    if sys.argv[1] == "activate":
        activate(sys.argv[2], sys.argv[3])
        return
    requested = set(sys.argv[1].split(","))
    dirs = list(executable_dirs())
    tools = {}
    for row in sys.stdin:
        language, baseline, _, _, _, floor, ceiling = row.split()
        if language not in requested:
            continue
        if language not in tools:
            tools[language] = candidates(language, dirs)
        lo = version(floor)
        hi = None if ceiling == "-" else version(ceiling)
        found = False
        for v, (identity, path, directory) in sorted(tools[language].items()):
            if v < lo or (hi and v[:len(hi)] > hi):
                continue
            found = True
            print(language, identity, "local", "ready", baseline, path, directory, sep="\t")
            print(f"available: {language}/{baseline} {identity} {path}", file=sys.stderr)
        if not found:
            print(language, baseline, "local", "missing", sep="\t")
            constraint = f"{floor} and newer" if not hi else f"{floor} through {ceiling}"
            print(f"unavailable: {language}/{baseline} ({constraint})", file=sys.stderr)
    if requested != tools.keys():
        sys.exit("error: unknown target in local tool discovery")


if __name__ == "__main__":
    main()
