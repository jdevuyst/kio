//! Interpret the whole script in its own shell. Only external programs
//! leave this process. Never change the worker's directory or environment.
mod child;
use brush_builtins::{BuiltinSet, ShellBuilderExt};
use brush_core::{
    ProfileLoadBehavior, RcLoadBehavior, Shell, ShellVariable,
    extensions::{DefaultErrorFormatter, ShellExtensionsImpl},
    openfiles::{self, OpenFile},
};
use child::Launcher;
use kio_ci_scheduler::Work;
use std::{collections::BTreeMap, env, fs, io, path::Path, process::Command};

pub(crate) fn validate(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let options = brush_parser::ParserOptions {
        posix_mode: true,
        sh_mode: true,
        enable_extended_globbing: false,
        ..Default::default()
    };
    brush_parser::Parser::new(bytes.as_slice(), &options)
        .parse_program()
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) struct Captured {
    pub status: u8,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    last_failure: Option<String>,
}

impl Captured {
    pub fn explain(&self, error: String) -> String {
        match &self.last_failure {
            Some(note) if self.status != 0 => format!("{error}\n{note}"),
            _ => error,
        }
    }
}

type Extensions = ShellExtensionsImpl<DefaultErrorFormatter, Launcher>;

/// Each interpreter owns its task runtime. Dropping it cancels outstanding
/// tasks for this script without cancelling other workers' children.
pub(crate) fn run(
    work: &Work,
    script: &Path,
    config: &Command,
    logs: &Path,
    retained: &mut bool,
) -> Result<Captured, String> {
    let stdout = logs.join("stdout");
    let stderr = logs.join("stderr");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("starting Brush: {e}"))?;
    let launcher = Launcher::new(work);
    let result = runtime.block_on(interpret(
        script,
        config,
        &stdout,
        &stderr,
        launcher.clone(),
    ));
    drop(runtime);
    if let Err(reason) = launcher.drain() {
        *retained = true;
        return Err(format!("{reason}\nRetained case: {}", logs.display()));
    }
    let status = result.map_err(|e| format!("{}: {e}", script.display()))?;
    Ok(Captured {
        status,
        last_failure: launcher.take_failure(),
        stdout: fs::read(stdout).map_err(|e| format!("reading script stdout: {e}"))?,
        stderr: fs::read(stderr).map_err(|e| format!("reading script stderr: {e}"))?,
    })
}

async fn interpret(
    script: &Path,
    config: &Command,
    stdout: &Path,
    stderr: &Path,
    launcher: Launcher,
) -> Result<u8, Box<dyn std::error::Error>> {
    let dir = config.get_current_dir().ok_or("missing script directory")?;
    let fds = [
        (0, openfiles::null()?),
        (1, OpenFile::from(fs::File::create_new(stdout)?)),
        (2, OpenFile::from(fs::File::create_new(stderr)?)),
    ]
    .into_iter()
    .collect();
    let mut builder = Shell::builder_with_extensions::<Extensions>()
        .profile(ProfileLoadBehavior::Skip)
        .rc(RcLoadBehavior::Skip)
        .interactive(false)
        .posix(true)
        .sh_mode(true)
        .working_dir(dir.to_owned())
        .process_launcher(launcher)
        .kill_external_commands_on_drop(true)
        .do_not_inherit_env(true)
        .fds(fds)
        .default_builtins(BuiltinSet::ShMode);
    let mut variables = env::vars_os().collect::<BTreeMap<_, _>>();
    for (key, value) in config.get_envs() {
        #[cfg(windows)]
        variables.retain(|k, _| !k.eq_ignore_ascii_case(key));
        match value {
            Some(value) => {
                variables.insert(key.to_owned(), value.to_owned());
            }
            None => {
                variables.remove(key);
            }
        }
    }
    variables.insert("PWD".into(), dir.as_os_str().to_owned());
    for (key, value) in variables {
        let name = key
            .to_str()
            .ok_or("non-Unicode environment variable name")?;
        let value = value.to_str().ok_or_else(|| {
            io::Error::other(format!("non-Unicode value for environment variable {name}"))
        })?;
        let mut var = ShellVariable::new(value);
        var.export();
        builder = builder.var(name, var);
    }
    let mut shell = builder.build().await?;
    let _ = shell
        .run_script(script, std::iter::empty::<String>())
        .await?;
    Ok(shell.last_exit_status())
}
