//! End-to-end test for `kio init`.
//!
//! Runs the real `kio` binary to scaffold a package in a temp
//! directory, then runs `kio check` in that same directory and
//! asserts it exits 0. This guards the init template against drifting
//! out of sync with the language: a freshly-init'd package must use
//! the host/bridge model (`host type` / `host fn` in a module, a
//! package `bridge { … }` glob list) and check clean.
//!
//! Gated on `feature = "surface"` — the `kio` binary
//! (`CARGO_BIN_EXE_kio`) only exists in builds that include it.

#![cfg(feature = "surface")]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use support::test_binary;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A uniquely-named temp directory that drops itself.
struct TempPkg(PathBuf);

impl TempPkg {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("kio-init-check-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp package dir");
        TempPkg(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPkg {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run `kio <args...>` in `dir`. Returns `(exit_code, stdout, stderr)`.
fn kio(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(test_binary!("kio"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("run `kio {}`: {e}", args.join(" ")));
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (code, stdout, stderr)
}

fn success(dir: &Path, args: &[&str]) -> String {
    let (code, stdout, stderr) = kio(dir, args);
    assert_eq!(code, 0, "{args:?}: {stdout} {stderr}");
    assert!(!stdout.contains('\x1b'));
    stdout
}

const SKILL: &str = ".agents/skills/kio/SKILL.md";

#[test]
fn init_previews_a_package_local_readme_and_setup_does_not_create_one() {
    let dir = TempPkg::new();
    let root = dir.path();
    let preview = success(root, &["init", "greeter", "--dry-run"]);
    assert!(preview.contains("README.md"), "{preview}");
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    let output = success(root, &["init", "greeter", "--no-git", "--no-skill"]);
    assert!(output.contains("README.md"), "{output}");
    let readme = root.join("README.md");
    let text = fs::read_to_string(&readme).unwrap();
    assert!(text.starts_with("# greeter\n"));
    assert!(text.contains("`greeter.pkg.kio`"));
    assert!(!text.contains("{package}"));
    fs::remove_file(&readme).unwrap();
    success(root, &["setup", "--defaults", "--no-git"]);
    assert!(!readme.exists());
    assert_eq!(kio(root, &["setup", "--no-readme"]).0, 2);
}

#[test]
fn init_preserves_readmes_with_any_capitalization_or_extension() {
    for name in ["README", "ReadMe.md", "readme.rst", "README.en.txt"] {
        let dir = TempPkg::new();
        let root = dir.path();
        let path = root.join(name);
        fs::write(&path, b"local instructions").unwrap();
        let preview = success(root, &["init", "example", "--dry-run"]);
        assert!(preview.contains("Existing README"), "{preview}");
        success(root, &["init", "example", "--no-git", "--no-skill"]);
        assert_eq!(fs::read(&path).unwrap(), b"local instructions");
        assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    }
}

#[test]
fn init_can_skip_the_readme_in_both_preview_and_creation() {
    let dir = TempPkg::new();
    for extra in [vec!["--dry-run"], vec![]] {
        let mut args = vec!["init", "sample", "--no-git", "--no-skill", "--no-readme"];
        args.extend(extra);
        assert!(!success(dir.path(), &args).contains("README"));
        assert!(!dir.path().join("README.md").exists());
    }
}

#[test]
fn invalid_setup_inputs_cannot_style_the_error_message() {
    let dir = TempPkg::new();
    for args in [
        &["init", "bad\x1b[92m"][..],
        &["init", "sample", "--target", "bad\x1b[92m"],
        &["setup", "--bad\x1b[92m"],
    ] {
        let (code, stdout, stderr) = kio(dir.path(), args);
        assert_eq!(code, 2, "{args:?}");
        assert!(stdout.is_empty());
        assert!(stderr.contains("bad\\u{1b}[92m"), "{stderr:?}");
        assert!(!stderr.contains('\x1b'));
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn report_paths_escape_terminal_controls_but_cache_path_preserves_them() {
    let dir = TempPkg::new();
    let root = dir.path().join("project\x1b[92m");
    fs::create_dir(&root).unwrap();
    success(&root, &["init", "example", "--no-git", "--no-skill"]);
    success(&root, &["build"]);
    let extra = "extra\x1b[92m.txt";
    fs::write(root.join("out/js").join(extra), "user file").unwrap();
    let (code, differences, stderr) = kio(&root, &["build", "--check"]);
    assert_eq!(code, 41, "{stderr}");
    let (code, path, stderr) = kio(&root, &["cache", "path", "pkg"]);
    assert_eq!(code, 0, "{stderr}");
    let cache = Path::new(path.strip_suffix('\n').unwrap());
    assert!(cache.ends_with("project\x1b[92m/out/.kio-cache"));
    fs::write(root.join("out/.kio-cache").join(extra), "user file").unwrap();
    let status = success(&root, &["setup"]);
    let info = success(&root, &["cache", "info", "pkg"]);
    for (report, label) in [
        (&status, "project"),
        (&info, "project"),
        (&info, "extra"),
        (&differences, "extra"),
    ] {
        assert!(
            report.contains(&format!("{label}\\u{{1b}}[92m")),
            "{report:?}"
        );
        assert!(!report.contains('\x1b'));
    }
}

#[test]
fn preview_and_conflicts_leave_the_directory_empty() {
    let dir = TempPkg::new();
    let root = dir.path();
    let preview = success(root, &["init", "demo", "--agents-md", "--dry-run"]);
    assert!(preview.contains("demo.pkg.kio") && preview.contains(SKILL));
    assert!(!preview.contains("to see what’s installed"));
    for flags in [
        &["init", "demo", "--target", "rust", "--no-targets"][..],
        &["init", "demo", "--no-targets", "--target=rust"],
        &["init", "demo", "--skill", "--no-skill"],
        &["setup", "--no-skill", "--skill"],
        &["setup", "--target=rust"],
        &["setup", "--remove", "--git"],
        &["setup", "--remove", "--defaults", "--skill"],
        &["setup", "--remove"],
        &["setup", "-i"],
    ] {
        assert_eq!(kio(root, flags).0, 2, "{flags:?}");
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn agent_installation_is_repeatable_and_removal_keeps_other_instructions() {
    let dir = TempPkg::new();
    let root = dir.path();
    let instructions = root.join("AGENTS.md");
    let skill = root.join(SKILL);
    let original = "Existing instructions\r\nwith no final newline.";
    fs::write(&instructions, original).unwrap();
    success(root, &["init", "demo", "--agents-md", "--no-git"]);
    assert!(!root.join(".git").exists());
    let installed = fs::read_to_string(&instructions).unwrap();
    assert!(installed.starts_with(original));
    assert_eq!(
        installed
            .matches("kio manual cat KIO-FOR-AGENTS.md")
            .count(),
        1
    );
    let manual = success(root, &["manual", "skill"]);
    assert_eq!(fs::read_to_string(&skill).unwrap(), manual);
    success(root, &["setup", "--agents-md", "--skill"]);
    assert_eq!(fs::read_to_string(&instructions).unwrap(), installed);
    let preview = success(
        root,
        &["setup", "--remove", "--agents-md", "--skill", "--dry-run"],
    );
    assert!(preview.contains("Kio section in AGENTS.md"), "{preview}");
    assert_eq!(fs::read_to_string(&instructions).unwrap(), installed);
    assert!(skill.exists());
    fs::write(&instructions, installed.replace("## Kio", "## My Kio")).unwrap();
    assert_eq!(
        kio(root, &["setup", "--remove", "--skill", "--agents-md"]).0,
        2
    );
    assert!(skill.exists());
    fs::write(&instructions, &installed).unwrap();
    fs::write(&skill, "edited").unwrap();
    assert_eq!(
        kio(root, &["setup", "--remove", "--skill", "--agents-md"]).0,
        2
    );
    assert_eq!(fs::read_to_string(&instructions).unwrap(), installed);
    assert_eq!(fs::read_to_string(&skill).unwrap(), "edited");
    fs::write(&skill, manual).unwrap();
    success(root, &["setup", "--remove", "--skill", "--agents-md"]);
    success(root, &["setup", "--remove", "--skill", "--agents-md"]);
    assert_eq!(fs::read_to_string(instructions).unwrap(), original);
    assert!(!skill.exists());
}

#[test]
fn removing_a_section_between_two_user_edits_preserves_the_line_break() {
    let dir = TempPkg::new();
    let root = dir.path();
    let instructions = root.join("AGENTS.md");
    for prefix in ["First line.", "First line.\n", "First line.\r\n"] {
        fs::write(&instructions, prefix).unwrap();
        success(root, &["setup", "--agents-md"]);
        let mut text = fs::read_to_string(&instructions).unwrap();
        text.push_str("## More instructions\n");
        fs::write(&instructions, text).unwrap();
        success(root, &["setup", "--remove", "--agents-md"]);
        let newline = if prefix.ends_with('\n') { "" } else { "\n" };
        assert_eq!(
            fs::read_to_string(&instructions).unwrap(),
            format!("{prefix}{newline}## More instructions\n")
        );
    }
}

#[test]
fn existing_repo_and_package_share_the_init_defaults_without_nested_git() {
    let dir = TempPkg::new();
    let root = dir.path();
    assert!(
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    let project = root.join("nested");
    fs::create_dir(&project).unwrap();
    success(&project, &["init", "--no-skill", "--no-targets"]);
    let readme = fs::read_to_string(project.join("README.md")).unwrap();
    assert!(readme.contains("`nested.pkg.kio`"));
    assert!(!root.join("README.md").exists());
    assert!(!project.join(SKILL).exists());
    let package = fs::read_to_string(project.join("nested.pkg.kio")).unwrap();
    assert!(
        package.contains("cache ") && !package.contains("target "),
        "{package}"
    );
    success(&project, &["check"]);
    success(&project, &["setup", "--defaults", "--dry-run"]);
    assert!(!project.join(SKILL).exists());
    success(&project, &["setup", "--defaults"]);
    assert!(project.join(SKILL).is_file());
    assert!(!project.join(".git").exists());
    assert!(!project.join(".gitignore").exists());
}

#[test]
fn first_signature_describes_the_empty_baseline_and_keeps_the_statuses() {
    let dir = TempPkg::new();
    let root = dir.path();
    success(root, &["init", "sample", "--no-git", "--no-skill"]);
    for (args, status) in [
        (&["sig"][..], 80),
        (&["sig", "status"], 80),
        (&["sig", "stage"], 40),
    ] {
        let (code, _, stderr) = kio(root, args);
        assert_eq!(code, status);
        assert!(
            stderr.contains("empty") && stderr.contains("stage --force"),
            "{stderr}"
        );
        assert!(!stderr.contains("last sealed contract"), "{stderr}");
        assert!(!root.join("sample.sig.kio").exists());
    }
    success(root, &["sig", "stage", "--force"]);
    assert_eq!(kio(root, &["sig", "status"]).0, 82);
    success(root, &["sig", "commit"]);
    success(root, &["sig", "status"]);
}

#[test]
fn selected_targets_are_canonical_and_buildable() {
    let dir = TempPkg::new();
    let root = dir.path();
    let targets = [
        "js",
        "ts",
        "python",
        "go",
        "java",
        "haskell",
        "rust",
        "swift",
        "kio-prime",
    ];
    let mut args = vec!["init", "sample", "--no-git", "--no-skill", "--target=rust"];
    for target in targets {
        args.extend(["--target", target]);
    }
    success(root, &args);
    success(root, &["fmt", "--check"]);
    success(root, &["build"]);
    success(root, &["build", "--check"]);
    success(root, &["sig", "stage", "--force"]);
    success(root, &["sig", "commit"]);
    success(root, &["build"]);
    success(root, &["build", "--check"]);
    for target in targets {
        assert!(root.join("out").join(target).is_dir());
    }
}

#[test]
fn starter_deps_use_the_release_tag_and_the_same_checked_plan() {
    let root = TempPkg::new();
    let repo = root.path().join("origin");
    let work = root.path().join("project");
    let cache = root.path().join("shared");
    let package = repo.join("test-data/poc/macros/workdir");
    let config = root.path().join("gitconfig");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::create_dir(&work).unwrap();
    fs::write(
        package.join("macros.pkg.kio"),
        "pkg macros;\nbridge { example; }\n",
    )
    .unwrap();
    fs::write(
        package.join("src/example.kio"),
        "mod example;\npub fn sample() { () }\n",
    )
    .unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["add", "test-data"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "library",
    ]);
    git(&[
        "config",
        "--file",
        config.to_str().unwrap(),
        &format!(
            "url.{}.insteadOf",
            repo.to_str().unwrap().replace('\\', "/")
        ),
        "https://github.com/jdevuyst/kio/",
    ]);
    let invoke = |args: &[&str], code| {
        let output = Command::new(test_binary!("kio"))
            .current_dir(&work)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("KIO_CACHE_HOME", &cache)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{args:?}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let preview = ["init", "sample", "--starter-deps", "--no-git", "--dry-run"];
    invoke(&["setup", "--starter-deps"], 2);
    invoke(&preview, 30);
    assert!(!cache.exists());
    assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    let tag = format!("releases/v{}", env!("CARGO_PKG_VERSION"));
    git(&["tag", &tag]);
    fs::write(package.join("src/example.kio"), "unreleased").unwrap();
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qam",
        "later",
    ]);
    for name in [
        "src/macros",
        "src/macros.kio",
        "deps/orig/macros",
        "deps/remapped/macros",
        "macros.dep.kio",
        "macros.lock.kio",
    ] {
        let parent = work.join(name);
        let parent = parent.parent().unwrap();
        fs::create_dir_all(parent).unwrap();
        fs::write(work.join(name), "owned").unwrap();
        invoke(&preview, 2);
        assert_eq!(fs::read(work.join(name)).unwrap(), b"owned");
        fs::remove_file(work.join(name)).unwrap();
        for dir in parent.ancestors().take_while(|dir| *dir != work) {
            fs::remove_dir(dir).unwrap();
        }
    }
    let plan = invoke(&preview, 0);
    assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    assert!(!cache.exists());
    let written = invoke(&preview[..4], 0);
    for file in [
        "macros.dep.kio",
        "macros.lock.kio",
        "deps/orig/macros/example.kio",
        "deps/remapped/macros/example.kio",
    ] {
        for output in [&plan, &written] {
            assert!(output.replace('\\', "/").contains(file), "{output}");
        }
        assert!(work.join(file).is_file());
    }
    assert!(
        fs::read_to_string(work.join("macros.dep.kio"))
            .unwrap()
            .contains(&tag)
    );
    invoke(&["fmt", "--check"], 0);
    fs::write(
        work.join("src/main.kio"),
        "mod main;\nimport macros/example {fn sample}\npub fn main() { sample() }\n",
    )
    .unwrap();
    invoke(&["check"], 0);
    invoke(&["dep", "fetch"], 0);
}

#[test]
fn catalog_and_project_lifetimes_are_independent() {
    let root = TempPkg::new();
    let repo = root.path().join("origin");
    let work = root.path().join("package");
    let cache = root.path().join("cache");
    let config = root.path().join("gitconfig");
    fs::create_dir_all(repo.join("_licenses")).unwrap();
    fs::create_dir(&work).unwrap();
    fs::write(repo.join("_licenses/test.txt"),
        "---\nspdx-id: TEST\ntitle: Example license\nhidden: false\n---\n\nCopyright [year] [fullname]\n").unwrap();
    let url = "https://github.com/github/choosealicense.com.git";
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["add", "_licenses"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "catalog",
    ]);
    git(&[
        "config",
        "--file",
        config.to_str().unwrap(),
        &format!(
            "url.{}.insteadOf",
            repo.to_str().unwrap().replace('\\', "/")
        ),
        url,
    ]);
    let invoke = |args: &[&str], status| {
        let output = Command::new(test_binary!("kio"))
            .current_dir(&work)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("KIO_CACHE_HOME", &cache)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(status),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(invoke(&["setup"], 0).contains("kio setup -i --license"));
    invoke(&["init", "--license", "--skill"], 2);
    invoke(
        &[
            "init",
            "--license=TEST",
            "--copyright-holder",
            "Example",
            "--dry-run",
        ],
        0,
    );
    assert!(!cache.exists());
    let output = invoke(&["init", "--license"], 0);
    assert!(output.find("kio setup -i --license").unwrap() < output.find("TEST").unwrap());
    let id = output
        .split('`')
        .find_map(|s| s.strip_prefix("kio cache clear "))
        .unwrap();
    let mirror = PathBuf::from(invoke(&["cache", "path", id], 0).trim());
    assert!(mirror.starts_with(&cache) && mirror.is_dir());
    fs::rename(&repo, root.path().join("offline")).unwrap();
    invoke(&["init", "--license=TEST"], 2);
    invoke(&["setup", "--license=invalid"], 2);
    assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    invoke(
        &["init", "--license=TEST", "--copyright-holder", "Example"],
        0,
    );
    let license = fs::read_to_string(work.join("LICENSE")).unwrap();
    assert!(license.starts_with("Copyright ") && license.ends_with(" Example\n"));
    assert!(!license.contains('['));
    assert!(!work.join(".gitignore").exists());
    invoke(
        &["setup", "--license=TEST", "--copyright-holder", "Changed"],
        2,
    );
    assert_eq!(fs::read_to_string(work.join("LICENSE")).unwrap(), license);
    invoke(&["cache", "clear", id], 0);
    assert!(!mirror.exists());
    invoke(&["setup", "--license"], 1);
}

#[test]
fn init_points_to_setup_only_after_success() {
    let pkg = TempPkg::new();
    let (code, stdout, stderr) = kio(pkg.path(), &["init", "demo"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.lines().last().unwrap().contains("kio setup -i"),
        "{stdout}"
    );
    let (code, stdout, stderr) = kio(pkg.path(), &["init", "demo"]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert!(stderr.contains("kio setup"), "{stderr}");
    let (code, stdout, stderr) = kio(pkg.path(), &["setup"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains(".agents/skills/kio/SKILL.md"));
    assert!(stdout.contains("--remove"));
}

#[cfg(unix)]
#[test]
fn init_keeps_dangling_links_and_leaves_no_partial_package() {
    let pkg = TempPkg::new();
    fs::create_dir(pkg.path().join("src")).unwrap();
    let path = pkg.path().join("src/main.kio");
    std::os::unix::fs::symlink("absent/subdir/module.kio", &path).unwrap();
    let (code, _, stderr) = kio(pkg.path(), &["init", "hello"]);
    assert!(!pkg.path().join("hello.pkg.kio").exists(), "{stderr}");
    assert_eq!(code, 2);
    assert!(path.is_symlink());
    assert_eq!(fs::read_dir(pkg.path()).unwrap().count(), 1);
}

/// `kio init` scaffolds a package whose generated files check clean.
/// Package scaffolding and the parser must agree on the package format.
#[test]
fn init_scaffolds_a_package_that_checks_clean() {
    let pkg = TempPkg::new();

    let (code, stdout, stderr) = kio(pkg.path(), &["init", "demo"]);
    assert_eq!(
        code, 0,
        "`kio init` failed: stdout={stdout} stderr={stderr}"
    );
    assert!(
        pkg.path().join("demo.pkg.kio").is_file(),
        "expected demo.pkg.kio to be written"
    );
    assert!(
        pkg.path().join("src/main.kio").is_file(),
        "expected src/main.kio to be written"
    );

    let (code, stdout, stderr) = kio(pkg.path(), &["check"]);
    assert_eq!(
        code, 0,
        "`kio check` on a freshly-init'd package must exit 0: stdout={stdout} stderr={stderr}"
    );
}

/// The generated source is already canonically formatted: `kio fmt
/// --check` passes without reformatting. Guards the template against
/// drifting away from the formatter's output shape.
#[test]
fn init_output_is_canonically_formatted() {
    let pkg = TempPkg::new();

    let (code, stdout, stderr) = kio(pkg.path(), &["init", "demo"]);
    assert_eq!(
        code, 0,
        "`kio init` failed: stdout={stdout} stderr={stderr}"
    );

    let (code, stdout, stderr) = kio(pkg.path(), &["fmt", "--check"]);
    assert_eq!(
        code, 0,
        "`kio fmt --check` on freshly-init'd source must exit 0: stdout={stdout} stderr={stderr}"
    );
}
