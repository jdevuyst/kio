//! Exercise the checker limits behind Python stub sharding independently
//! of the emitter. The compiler's unit tests own the partition itself.
use super::{Stubs, checker};
use crate::{
    checks::Verdict,
    exec::schedule_root,
    scratch::Scratch,
    toolchain::{
        CATALOG, Environment, Installation,
        local::Search,
        store,
        verified::{self, Helper},
    },
};
use kio_ci_scheduler::Work;
use std::{fmt::Write, fs, io, path::Path, process::Command};

fn example(root: &Path) -> io::Result<()> {
    let src = root.join("out/src");
    for name in ["alpha", "beta"] {
        let package = src.join(name);
        fs::create_dir_all(&package)?;
        fs::write(
            package.join("__init__.py"),
            format!("def make(): return '{name}'\n"),
        )?;
    }
    let alpha = src.join("alpha");
    fs::write(
        alpha.join("__init__.pyi"),
        "from ._kio_stub_0000 import *\nfrom ._kio_stub_0001 import *\n",
    )?;
    // Fill the first shard up to its last two declarations. Each shard
    // needs the other one to type the recursive pair.
    let mut left = String::from(
        "from __future__ import annotations\nimport typing\nfrom . import _kio_stub_0001 as peer  # pyright: ignore[reportPrivateUsage]\n",
    );
    for i in 0..254 {
        writeln!(left, "Filler{i} = typing.TypeVar('Filler{i}')").unwrap();
    }
    left.push_str(
        r#"
class Left(typing.TypedDict, typing.Generic[peer.RightVar], total=False):
    value: peer.RightVar
    other: peer.Right[peer.RightVar]

_PrivateLeft: typing.TypeAlias = Left
"#,
    );
    let declarations = left
        .lines()
        .filter(|s| {
            !s.is_empty()
                && !s.starts_with([' ', '#'])
                && !s.starts_with("from ")
                && !s.starts_with("import ")
        })
        .count();
    if declarations != 256 {
        return Err(io::Error::other(format!(
            "expected 256 declarations before the shard boundary, got {declarations}"
        )));
    }
    fs::write(alpha.join("_kio_stub_0000.pyi"), left)?;
    fs::write(
        alpha.join("_kio_stub_0001.pyi"),
        r#"from __future__ import annotations
import typing
from . import _kio_stub_0000 as peer  # pyright: ignore[reportPrivateUsage]

RightVar = typing.TypeVar('RightVar')
PrivateBridge: typing.TypeAlias = peer._PrivateLeft  # pyright: ignore[reportPrivateUsage]

class Right(typing.TypedDict, typing.Generic[RightVar], total=False):
    other: peer.Left[RightVar]

def make() -> peer.Left[int]: ...
"#,
    )?;
    fs::write(
        src.join("beta/__init__.pyi"),
        "from ._kio_stub_0000 import *\n",
    )?;
    fs::write(
        src.join("beta/_kio_stub_0000.pyi"),
        "import typing\nclass Marker(typing.TypedDict):\n    value: int\ndef make() -> Marker: ...\n",
    )?;
    fs::write(
        root.join("consumer.py"),
        r#"import alpha
import beta

left: alpha.Left[int] = alpha.make()
bridge: alpha.PrivateBridge = left
right: alpha.Right[int] = {"other": left}
left["other"] = right
marker: beta.Marker = beta.make()
"#,
    )?;
    fs::write(
        root.join("wrong.py"),
        "import alpha\nwrong: alpha.Left[str] = alpha.make()\n",
    )?;
    fs::write(
        root.join("runtime.py"),
        "import alpha, beta\nif (alpha.make(), beta.make()) != ('alpha', 'beta'): raise RuntimeError('wrong runtime')\n",
    )?;

    // A single declaration may contain more members than the checker's
    // module-level limit. Both shapes must remain usable without splitting.
    let mut wide = String::from("import typing\nclass Wide(typing.Protocol):\n");
    for i in 0..800 {
        writeln!(wide, "    def method_{i}(self) -> int: ...").unwrap();
    }
    wide.push_str("class Record(typing.TypedDict):\n");
    for i in 0..800 {
        writeln!(wide, "    field_{i}: int").unwrap();
    }
    fs::write(root.join("wide.pyi"), wide)
}

fn invoke(
    work: &Work,
    dir: &Path,
    mut cmd: Command,
    expected: Option<&str>,
) -> Result<String, String> {
    cmd.current_dir(dir)
        .env("MYPYPATH", dir.join("out/src"))
        .env("PYTHONPATH", dir.join("out/src"));
    let program = cmd.get_program().to_string_lossy().into_owned();
    let out = work.compiler_output(cmd)?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    match expected {
        None if out.status.success() => Ok(text),
        Some(code)
            if out.status.code() == Some(1) && text.contains(code) && text.contains("wrong.py") =>
        {
            Ok(text)
        }
        _ => Err(format!(
            "{program}: expected {} but got {}:\n{text}",
            expected.unwrap_or("success"),
            out.status
        )),
    }
}

fn exercise(
    work: &Work,
    dir: &Path,
    env: &Environment,
    version: &str,
    pin: &str,
    stubs: &Stubs,
) -> Result<(), String> {
    let mypy = || -> Result<Command, String> {
        let mut cmd = Command::new(env.companion("mypy")?);
        env.apply(&mut cmd);
        Ok(cmd)
    };
    let mut probe = mypy()?;
    probe.arg("--version");
    let actual = invoke(work, dir, probe, None)?;
    if actual.split_whitespace().take(2).ne(["mypy", pin]) {
        return Err(format!("expected mypy {pin}, found {actual}"));
    }
    for (source, negative) in [("consumer.py", false), ("wrong.py", true)] {
        let mut py = checker(env)?;
        py.arg("--project").arg(&stubs.config).arg(source);
        if !negative {
            py.arg("wide.pyi");
        }
        invoke(work, dir, py, negative.then_some("reportAssignmentType"))?;
        let mut types = mypy()?;
        types.args([
            "--strict",
            "--python-version",
            version,
            "--no-incremental",
            "--cache-dir",
            "cache",
            source,
        ]);
        invoke(work, dir, types, negative.then_some("[assignment]"))?;
    }
    let mut runtime = env.command();
    runtime.arg("runtime.py");
    invoke(work, dir, runtime, None)?;
    Ok(())
}

pub(in crate::checks) struct Setup {
    tool: Installation,
    pin: String,
    floor: &'static [u32],
}

pub(in crate::checks) fn prepare(root: &Path) -> Result<Setup, String> {
    let host = CATALOG.get("python").ok_or("missing Python target")?;
    let support = host
        .baselines
        .iter()
        .find(|b| b.name == "v3_10")
        .ok_or("missing Python v3_10 baseline for stub layout")?
        .execution
        .host_tool();
    let pin = verified::mypy_version(root)?;
    let local = Search::from_system(&store::resolve(root)?)
        .python_stubs(&pin)?
        .into_iter()
        .filter(|t| support.accepts(&t.version))
        .max_by(|a, b| a.version.cmp(&b.version));
    let tool = match local {
        Some(tool) => tool,
        None => verified::Pin::for_check(root, host, support, Some(Helper::Mypy))?,
    };
    Ok(Setup {
        tool,
        pin,
        floor: support.floor.line,
    })
}

pub(in crate::checks) fn check(root: &Path, setup: &Setup) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let scratch = Scratch::create(root)?;
    let dir = scratch.work();
    let Setup { tool, pin, floor } = setup;
    example(&dir).map_err(|e| format!("creating Python layout: {e}"))?;
    let stubs = Stubs::prepare(&dir, &dir.join("out/src/alpha"), floor)?;
    let [major, minor, ..] = *floor else {
        return Err("missing Python version".into());
    };
    exercise(
        &work,
        &dir,
        tool.environment(),
        &format!("{major}.{minor}"),
        pin,
        &stubs,
    )?;
    Ok(format!(
        "Python {}, Pyright and mypy {pin} verified cross-shard types and runtime imports",
        tool.version
    ))
}
