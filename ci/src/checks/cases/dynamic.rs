//! One immutable JavaScript driver per compiler and assembled source tree.
//! Only dynamic cases need it. A build failure must not prevent other checks.
use super::Run;
use crate::{
    checks::{artifact::Stage, source},
    digest::Key,
    scratch,
};
use kio_ci_scheduler::Work;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(in crate::checks) const RUNNER: &str = "dyn-load-prime";
use crate::cache::DRIVER;

impl Run {
    pub(in crate::checks) fn driver(&self, work: &Work) -> Result<&Path, String> {
        self.driver
            .get_or_init(|| {
                let repo = self.fixtures.parent().expect("checkout test-data");
                prepare(repo, &self.compiler, |directory| {
                    let mut command = source::command(&self.compiler, directory);
                    command.args(["build", "js"]);
                    let out = work.compiler_output(command)?;
                    if !out.status.success() {
                        return Err(format!(
                            "driver build failed ({})\n{}{}",
                            out.status,
                            String::from_utf8_lossy(&out.stdout),
                            String::from_utf8_lossy(&out.stderr)
                        ));
                    }
                    Ok(())
                })
            })
            .as_deref()
            .map_err(Clone::clone)
    }
}

// Build the checked-in loader with the protocol driver in place of the
// example application. Neither the example's output nor the guest's source
// belongs to this host program.
fn assemble(repo: &Path, stage: &Path) -> Result<Stage, String> {
    let fixtures = repo.join("test-data");
    let libraries = crate::poc::Libraries::read(repo)?;
    let assembly = Stage::create(
        &fixtures,
        &repo.join(libraries.loader).join("workdir"),
        stage,
        "source",
        0,
    )?;
    for file in ["dyn_load_prime.pkg.kio", "src/testapi/main.kio"] {
        fs::remove_file(assembly.0.join(file)).map_err(|e| format!("driver input {file}: {e}"))?;
    }
    let driver = repo.join("ci/infra/kio-test-runner-rs/dyn-load-prime-driver");
    for file in ["src/driver.kio", "dyn_load_prime_driver.pkg.kio"] {
        fs::copy(driver.join(file), assembly.0.join(file))
            .map_err(|e| format!("driver input {file}: {e}"))?;
    }
    Ok(assembly)
}

fn prepare(
    repo: &Path,
    compiler: &Path,
    build: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let store = repo.join(crate::cache::DRIVER_STORE);
    fs::create_dir_all(&store).map_err(|e| format!("{}: {e}", store.display()))?;
    let stage = Stage(scratch::new_directory(&store, ".stage-")?);
    let assembly = assemble(repo, &stage.0)?;
    let mut key = Key::default();
    key.add("builder", include_bytes!("dynamic.rs"));
    key.add(
        "compiler",
        &fs::read(compiler).map_err(|e| format!("{}: {e}", compiler.display()))?,
    );
    key.directory(&assembly.0, ".", true, |_| true)?;
    let published = store.join("artifacts").join(key.finish());
    let target = published.join(DRIVER);
    if present(&target)? {
        return Ok(target);
    }

    build(&assembly.0)?;
    let js = assembly.0.join("out/js").join(DRIVER);
    if !present(&js)? {
        return Err(format!("driver build omitted {}", js.display()));
    }
    fs::create_dir_all(&published).map_err(|e| format!("{}: {e}", published.display()))?;
    // Staging shares the publication filesystem. Only a complete closed
    // file becomes visible, and concurrent producers never replace a winner.
    match fs::hard_link(&js, &target) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && present(&target)? => (),
        Err(e) => return Err(format!("publishing {}: {e}", target.display())),
    }
    Ok(target)
}

fn present(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() > 0 => Ok(true),
        Ok(_) => Err(format!("invalid driver at {}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_reuse_tracks_the_snapshot_and_never_publishes_a_failed_build() {
        let dir = Stage(scratch::new_directory(&std::env::temp_dir(), "kio-driver-").unwrap());
        let repo = &dir.0;
        fs::create_dir_all(repo.join("test-data/meta")).unwrap();
        fs::write(
            repo.join("test-data/meta/poc.tsv"),
            "macro-library\tlib\ndynamic-loader\tinterpreter\n",
        )
        .unwrap();
        let app = repo.join("test-data/poc/interpreter/workdir");
        let host = repo.join("ci/infra/kio-test-runner-rs/dyn-load-prime-driver");
        fs::create_dir_all(app.join("src/testapi")).unwrap();
        fs::create_dir_all(app.join("out/js")).unwrap();
        fs::create_dir_all(host.join("src")).unwrap();
        let compiler = repo.join("kio");
        for file in [
            compiler.clone(),
            app.join("dyn_load_prime.pkg.kio"),
            app.join("src/testapi/main.kio"),
            app.join("out/js").join(DRIVER),
            app.join("src/loader.kio"),
            host.join("src/driver.kio"),
            host.join("dyn_load_prime_driver.pkg.kio"),
        ] {
            fs::write(file, "initial").unwrap();
        }
        let emit = |dir: &Path| {
            assert!(!dir.join("out").exists());
            assert!(!dir.join("src/testapi/main.kio").exists());
            assert!(dir.join("src/driver.kio").is_file());
            assert!(dir.join("src/loader.kio").is_file());
            fs::create_dir_all(dir.join("out/js")).unwrap();
            fs::write(dir.join("out/js").join(DRIVER), "complete").unwrap();
            Ok(())
        };
        assert!(prepare(repo, &compiler, |_| Ok(())).is_err());
        assert!(
            prepare(repo, &compiler, |s| {
                emit(s)?;
                Err("interrupted".into())
            })
            .is_err()
        );
        // Both producers pass the miss check before either can publish.
        let barrier = std::sync::Barrier::new(2);
        let race = || {
            prepare(repo, &compiler, |s| {
                barrier.wait();
                emit(s)
            })
            .unwrap()
        };
        let first = std::thread::scope(|scope| {
            let competing = scope.spawn(race);
            let first = race();
            assert_eq!(competing.join().unwrap(), first);
            first
        });
        fs::write(app.join("src/testapi/main.kio"), "new demo").unwrap();
        assert_eq!(
            prepare(repo, &compiler, |_| panic!("expected hit")).unwrap(),
            first
        );
        let mut previous = first.clone();
        for file in [
            app.join("src/loader.kio"),
            host.join("src/driver.kio"),
            compiler.clone(),
        ] {
            fs::write(file, "changed").unwrap();
            let next = prepare(repo, &compiler, emit).unwrap();
            assert_ne!(previous, next);
            previous = next;
        }
        assert_eq!(fs::read_to_string(first).unwrap(), "complete");
    }
}
