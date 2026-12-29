//! End-to-end smoke tests for the `kio repl` subcommand.
//!
//! Each test spawns the real `kio` binary as a subprocess with its
//! cwd set to a temp package directory, feeds it a REPL transcript
//! over stdin, and asserts on the captured stdout — the same path a
//! user driving the prompt exercises.
//!
//! The REPL is line-oriented: one meta-command per input line, one
//! or more output lines per command. A test either feeds a complete
//! transcript up front (the common case) or holds stdin open and
//! interleaves filesystem edits (the auto-reload test).
//!
//! Gated on `feature = "repl"` — the `kio` binary
//! (`CARGO_BIN_EXE_kio`) only exists in a build that includes the
//! full pipeline, and the `repl` subcommand requires the `repl`
//! feature (which itself implies `full`).

#![cfg(feature = "repl")]

#[path = "fixtures/macro_rejection.rs"]
mod macro_rejection;
mod support;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use support::test_binary;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A uniquely-named temp directory, removed on drop.
struct TempPackage(PathBuf);

impl TempPackage {
    /// Create an empty temp directory tagged `tag`.
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("kio-repl-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        TempPackage(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Write `content` to `rel` within the package, creating parent
    /// directories as needed.
    fn write(&self, rel: &str, content: &str) {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&p, content).expect("write file");
    }

    fn write_demo_package(&self) {
        self.write(
            "src/demo.kio",
            "mod demo;\n\n\
             host type Str role(str);\n\n\
             host fn print(p0: Str) -> .;\n",
        );
        self.write(
            "demo.pkg.kio",
            "pkg demo;\n\n\
             bridge {\n\
               demo;\n\
               demo/**;\n\
             }\n",
        );
    }
}

impl Drop for TempPackage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn repl_macro_rejection_identifies_the_author_of_the_message() {
    use macro_rejection::{APP, CALL, REPORT, TOOLS};

    let package = TempPackage::new("macro-rejection");
    package.write("app.pkg.kio", "pkg app;\n");
    package.write("src/tools.kio", TOOLS);
    package.write("src/app.kio", APP);
    let output = run_repl(package.path(), &[":enter app", CALL, ":quit"]);
    let expected = format!("error[macro-rejected]  {REPORT}");
    assert!(output.lines().any(|line| line == expected), "{output}");
}

#[test]
fn repl_literal_inference_keeps_categories_and_ordinary_default_names() {
    let package = TempPackage::new("literal-inference");
    for (path, source) in [
        (
            "app.pkg.kio",
            include_str!("fixtures/literal-inference/app.pkg.kio"),
        ),
        (
            "src/app.kio",
            include_str!("fixtures/literal-inference/src/app.kio"),
        ),
        (
            "src/provider.kio",
            include_str!("fixtures/literal-inference/src/provider.kio"),
        ),
    ] {
        package.write(path, source);
    }
    for line in ["same(1, 2)", ":type same[_](1, 2)"] {
        let output = run_repl(package.path(), &[":enter app", line, ":quit"]);
        assert!(
            output.contains("cannot infer type argument `A` for `same`"),
            "{output}"
        );
        assert_eq!(
            output
                .matches("fn same[A](left: A, _right: A) -> A")
                .count(),
            1,
            "{output}"
        );
    }
    let queries = [
        "42[Int]",
        "42.0e0[Float]",
        "42.0E+3[Float]",
        "42.0[Float]",
        "42.0e-3[Float]",
        ".t[Bool]",
        "default()",
        "same(42, default())",
        "same(42.0, floating())",
        "choose(.t)",
    ];
    let mut transcript = vec![":enter app".to_owned()];
    transcript.extend(queries.map(|query| format!(":type {query}")));
    transcript.extend([
        ":normalize same(42, default())".to_owned(),
        ":normalize same(42.0, floating())".to_owned(),
        ":sig default".to_owned(),
        ":quit".to_owned(),
    ]);
    let output = run_repl(
        package.path(),
        &transcript.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    assert!(output.contains("entered app"), "{output}");
    assert!(
        !output.contains("error[") && !output.contains("does not type-check"),
        "{output}"
    );
    for query in queries {
        assert!(
            output
                .lines()
                .any(|line| line.starts_with(&format!("{query} : "))),
            "{query}: {output}"
        );
    }
    assert!(output.lines().any(|line| line == "42[Int]"), "{output}");
    assert!(
        output
            .lines()
            .any(|line| line.starts_with("42.0") && !line.contains(" : ")),
        "{output}"
    );
    assert!(output.contains("pub fn default() -> Int"), "{output}");
    for query in [
        "42",
        "42.0",
        ".t",
        "same(42.0, 42)",
        "same(42, 42.0)",
        "42[Float]",
    ] {
        let output = run_repl(
            package.path(),
            &[":enter app", &format!(":type {query}"), ":quit"],
        );
        assert!(
            output.contains(if matches!(query.trim(), "42" | "42.0" | ".t") {
                "error[literal-type-needed]  "
            } else {
                "error[type-error]  "
            }),
            "{query}: {output}"
        );
        assert!(!output.contains(&format!("{query} : ")), "{output}");
    }
    for literal in ["1e12", "42e0", "42E+3", "-4_2E-0"] {
        let output = run_repl(
            package.path(),
            &[":enter app", &format!(":type {literal}"), ":quit"],
        );
        assert!(
            output.contains("exponent notation is not supported for integer literals"),
            "{literal}: {output}"
        );
    }
}

#[test]
fn repl_numbered_bindings_normalize_through_ordinary_patterns() {
    let pkg = TempPackage::new("numbered-bindings");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\npub fn unit() { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":normalize .() { let .x. = ((), ()); x2 }()",
            ":normalize .() { let .x. = ((), ()); let .x. = x2; x1 }()",
            ":quit",
        ],
    );
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    assert!(
        !out.contains("error[") && !out.contains("does not type-check"),
        "{out}"
    );
}

#[test]
fn public_session_refreshes_list_on_default_stack() {
    const CHILD: &str = "KIO_DEBUG_SESSION_STACK_TEST_CHILD";
    const TEST: &str = "public_session_refreshes_list_on_default_stack";
    const OUTPUT_LIMIT: u64 = 4 * 1024 * 1024;

    if std::env::var_os(CHILD).as_deref() == Some(std::ffi::OsStr::new("1")) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-data/poc/list/workdir");
        let mut session = kio_lang::repl_core::session::Session::new(root);
        eprintln!("public Session refresh started");
        session.refresh().expect("refresh the list package");
        drop(session);
        eprintln!("public Session refresh and drop completed");
        return;
    }

    // A fresh process cannot inherit a CLI-initialized Rayon pool from another test.
    let capture = TempPackage::new("session-default-stack");
    let stdout_path = capture.path().join("stdout");
    let stderr_path = capture.path().join("stderr");
    let stdout_file = fs::File::create(&stdout_path).expect("create stdout capture");
    let stderr_file = fs::File::create(&stderr_path).expect("create stderr capture");
    let child = Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", TEST, "--nocapture"])
        .env(CHILD, "1")
        .env_remove("RUST_MIN_STACK")
        .env_remove("KIO_STACK_SIZE_MB")
        .stdin(Stdio::null())
        .stdout(stdout_file)
        .stderr(stderr_file)
        .spawn()
        .expect("spawn default-stack Session child");

    struct ReapChild(Option<std::process::Child>);
    impl Drop for ReapChild {
        fn drop(&mut self) {
            if let Some(child) = &mut self.0 {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    let mut child = ReapChild(Some(child));
    let deadline = Instant::now() + Duration::from_secs(180);
    let result = (|| -> std::io::Result<std::process::ExitStatus> {
        loop {
            for path in [&stdout_path, &stderr_path] {
                if fs::metadata(path)?.len() > OUTPUT_LIMIT {
                    return Err(std::io::Error::other("Session child output limit exceeded"));
                }
            }
            if let Some(status) = child.0.as_mut().expect("live child").try_wait()? {
                child.0 = None;
                return Ok(status);
            }
            if Instant::now() >= deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "Session child exceeded 180 seconds",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    })();
    // Stop/reap before any capture read or assertion can fail.
    drop(child);
    for path in [&stdout_path, &stderr_path] {
        assert!(
            fs::metadata(path).expect("final capture length").len() <= OUTPUT_LIMIT,
            "Session child output limit exceeded"
        );
    }
    let read_capture = |path: &Path| {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .expect("open child capture")
            .take(OUTPUT_LIMIT)
            .read_to_end(&mut bytes)
            .expect("read bounded child capture");
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let stdout = read_capture(&stdout_path);
    let stderr = read_capture(&stderr_path);
    eprintln!("Session child result: {result:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        result.is_ok_and(|status| status.success()),
        "Session child failed"
    );
    assert!(stdout.contains(&format!("test {TEST} ... ok")));
    assert!(stderr.contains("public Session refresh and drop completed"));
}

/// Run `kio repl` in `package_dir` feeding `transcript` (a list of
/// input lines) on stdin, and return the captured stdout. The
/// transcript should end with `:quit` (or rely on stdin EOF) so the
/// process terminates.
///
/// `TERM=dumb` and `NO_COLOR=1` are set so the output is plain text
/// — assertions match literal substrings, not ANSI escapes.
fn run_repl(package_dir: &Path, transcript: &[&str]) -> String {
    run_repl_with_args(package_dir, &[], transcript)
}

#[test]
fn repl_declaration_selectors_and_operator_listing() {
    let package = TempPackage::new("declaration-selectors");
    for (path, source) in [
        (
            "demo/main.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/main.kio"
            ),
        ),
        (
            "demo/ops.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/ops.kio"
            ),
        ),
        (
            "demo/other.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/other.kio"
            ),
        ),
    ] {
        package.write(path, source);
    }
    let output = run_repl(
        package.path(),
        &[
            ":enter demo/main",
            ":ls demo/ops",
            ":sig arithmetic.(op _ + _)",
            ":sig arithmetic.(op_var [* *])",
            ":refs arithmetic.(op _ + _)",
            ":quit",
        ],
    );
    assert!(
        output.contains("  pub op _ + _\n") && output.contains("  pub op_var [* *]\n"),
        "{output}"
    );
    assert!(
        output.contains("pub op _ + _ { impl choose }")
            && output.contains("pub op_var [* *] { foldr choose empty }"),
        "{output}"
    );
    assert!(
        output.contains("in fn use") && !output.contains("in fn unrelated"),
        "{output}"
    );
    assert!(!output.contains("did not resolve"), "{output}");
}

#[test]
fn repl_block_ufcs_types_and_normalizes_all_four_directions() {
    let package = TempPackage::new("block-ufcs");
    package.write("app.pkg.kio", "pkg app; bridge { app; provider; }");
    package.write(
        "src/provider.kio",
        &format!(
            "{}\npub macro prefixed : ((. & .) & . & .) -> . {{ block product; block product fallback; impl first_checked }}",
            include_str!("fixtures/trailing-blocks/provider.kio")
        ),
    );
    package.write("src/app.kio", "mod app; import provider {macro prefixed}\n");
    let calls = [
        "().>prefixed(()) { () } fallback { () }",
        "().>>prefixed(()) { () } fallback { () }",
        "prefixed(()) { () } fallback { () }.<<()",
        "prefixed(()) { () } fallback { () }.<()",
    ];
    let mut transcript = vec![":enter app".to_owned()];
    for call in calls {
        transcript.push(format!(":type {call}"));
        transcript.push(format!(":normalize {call}"));
    }
    transcript.push(":quit".to_owned());
    let output = run_repl(
        package.path(),
        &transcript.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    for call in calls {
        assert!(output.contains(&format!("{call} : .")), "{output}");
    }
    assert_eq!(
        output.lines().filter(|line| *line == "()").count(),
        4,
        "{output}"
    );
    assert!(!output.contains("error"), "{output}");
}

#[test]
fn repl_types_and_normalizes_all_three_trailing_block_exposures() {
    let package = TempPackage::new("trailing-blocks");
    package.write("app.pkg.kio", "pkg app; bridge { app; provider; }");
    package.write(
        "src/provider.kio",
        include_str!("fixtures/trailing-blocks/provider.kio"),
    );
    package.write(
        "src/app.kio",
        include_str!("fixtures/trailing-blocks/app.kio"),
    );
    let output = run_repl(
        package.path(),
        &[
            ":enter app",
            ":type packet { () }",
            ":normalize packet { () }",
            ":type enter { let value = (); value }",
            ":normalize enter { let value = (); value }",
            ":type sequence(box_bind) { let .(value: .) <- box_pure(()); box_pure(value) }",
            ":normalize sequence(box_bind) { let .(value: .) <- box_pure(()); box_pure(value) }",
            ":quit",
        ],
    );
    assert!(output.contains("packet { () } : ."), "{output}");
    assert!(
        output.contains("enter { let value = (); value } : ."),
        "{output}"
    );
    assert!(output.contains("provider.Box[.]"), "{output}");
    assert_eq!(
        output.lines().filter(|line| *line == "()").count(),
        2,
        "{output}"
    );
    assert!(output.lines().any(|line| line == "Box.mk(())"), "{output}");
    assert!(!output.contains("error"), "{output}");
}

/// Like [`run_repl`], but forwards `extra_args` to `kio repl` before
/// the transcript starts — used by the startup-selector tests.
fn run_repl_with_args(package_dir: &Path, extra_args: &[&str], transcript: &[&str]) -> String {
    let mut child = Command::new(test_binary!("kio"))
        .arg("repl")
        .args(extra_args)
        .current_dir(package_dir)
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn kio repl");

    {
        let mut stdin = child.stdin.take().expect("stdin");
        for line in transcript {
            writeln!(stdin, "{line}").expect("write transcript line");
        }
        // Dropping stdin closes the pipe — the REPL sees EOF.
    }

    let mut stdout = String::new();
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read stdout");
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_string(&mut stderr)
        .expect("read stderr");

    let status = child.wait().expect("wait for kio repl");
    assert!(
        status.success(),
        "kio repl exited non-zero ({status:?})\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // Both streams are part of the user-visible transcript; the REPL
    // routes diagnostics to stderr. Join them so substring assertions
    // can target either.
    format!("{stdout}\n{stderr}")
}

/// Run `kio repl` in `package_dir` with `extra_args`, expecting a
/// non-zero exit. Returns `(exit-code, combined-stdout-and-stderr)`.
/// Used by the selector-mismatch test, which asserts a usage exit.
fn run_repl_expect_failure(package_dir: &Path, extra_args: &[&str]) -> (i32, String) {
    let output = Command::new(test_binary!("kio"))
        .arg("repl")
        .args(extra_args)
        .current_dir(package_dir)
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn kio repl");
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (code, format!("{stdout}\n{stderr}"))
}

/// A minimal valid package: a package file plus one module declaring
/// a documented `fn`.
fn minimal_package(tag: &str) -> TempPackage {
    let pkg = TempPackage::new(tag);
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         /// The package entry point.\n\
         pub fn run() -> . { () }\n",
    );
    pkg
}

/// A **package-less** module tree: one documented module on disk and
/// no `*.pkg.kio`. The REPL is module-centric — modules load by their
/// FQN with no package gate — so this directory opens and its module
/// loads just like a packaged one.
fn loose_module_tree(tag: &str) -> TempPackage {
    let dir = TempPackage::new(tag);
    dir.write(
        "demo/main.kio",
        "mod demo/main;\n\n\
         /// The package entry point.\n\
         pub fn run() -> . { () }\n",
    );
    dir
}

#[test]
fn repl_opens_on_bare_module_tree() {
    // A directory with a `.kio` module and NO `*.pkg.kio` is a valid
    // module tree — the REPL opens on it and exits cleanly. Modules
    // load by their FQN; a package file is optional and never gates
    // the REPL.
    let dir = loose_module_tree("baretree");
    let out = run_repl(dir.path(), &[":quit"]);
    assert!(
        out.contains("kio repl — interactive Kio"),
        "the REPL should open on a bare module tree, got:\n{out}"
    );
    // The banner advertises the available module (count + how to load).
    assert!(
        out.contains("available") && out.contains(":enter"),
        "the banner should advertise the available module, got:\n{out}"
    );
    assert!(out.contains("bye"), "should exit cleanly, got:\n{out}");
}

#[test]
fn repl_bare_module_tree_loads_and_queries() {
    // On a package-less tree, `:enter <fqn>` brings the module in and
    // `:t` / `:source` answer — proof the module-centric load path does
    // not depend on a package file.
    let dir = loose_module_tree("baretreeload");
    let out = run_repl(
        dir.path(),
        &[":enter demo/main", ":t run", ":source run", ":quit"],
    );
    assert!(out.contains("entered demo/main"), "got:\n{out}");
    assert!(out.contains("run :"), "`:t` should answer, got:\n{out}");
    assert!(
        out.contains("fn run"),
        "`:source` should answer, got:\n{out}"
    );
}

#[test]
fn repl_empty_directory_opens_and_quits() {
    // An empty directory (no modules, no package file) opens on a
    // blank slate and `:quit` exits 0.
    let dir = TempPackage::new("emptydir");
    let out = run_repl(dir.path(), &[":quit"]);
    assert!(
        out.contains("kio repl — interactive Kio"),
        "the REPL should open on an empty directory, got:\n{out}"
    );
    assert!(
        out.contains("no modules in this directory"),
        "the banner should note the empty directory, got:\n{out}"
    );
    assert!(out.contains("bye"), "should exit cleanly, got:\n{out}");
}

#[test]
fn repl_nested_fqn_module_loads_by_slash_path() {
    // A module nested under several path segments loads by its full
    // slash FQN on a package-less tree.
    let dir = TempPackage::new("nestedfqn");
    dir.write(
        "app/sub/deep.kio",
        "mod app/sub/deep;\n\npub fn here() -> . { () }\n",
    );
    let out = run_repl(dir.path(), &[":enter app/sub/deep", ":t here", ":quit"]);
    assert!(out.contains("entered app/sub/deep"), "got:\n{out}");
    assert!(out.contains("here :"), "`:t` should answer, got:\n{out}");
}

#[test]
fn repl_help_lists_commands() {
    let output = Command::new(test_binary!("kio"))
        .arg("repl")
        .arg("--help")
        .output()
        .expect("run kio repl --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for description in ["scratch", ":enter op/main", ":leave", "Saved changes"] {
        assert!(stdout.contains(description), "{stdout}");
    }
}

#[test]
fn repl_load_and_query() {
    let pkg = minimal_package("loadquery");
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":mods",
            ":t run",
            ":source run",
            ":quit",
        ],
    );
    // `:enter` reports the loaded module.
    assert!(out.contains("entered demo/main"), "got:\n{out}");
    // `:mods` marks the current module.
    assert!(out.contains("* demo/main"), "got:\n{out}");
    // `:t` shows the function's type.
    assert!(out.contains("run :"), "got:\n{out}");
    // `:source` shows the declaration with a body.
    assert!(out.contains("fn run"), "got:\n{out}");
}

#[test]
fn repl_prompt_not_printed_over_piped_stdin() {
    // On the *interactive* terminal path the prompt is two-line: after
    // `:enter demo/main` the context line above the `kio> ` input symbol
    // names the current module (`demo/main\nkio> `); with nothing
    // loaded it shows the `(no module — :enter …)` hint. That shape is
    // covered by the `prompt.rs` unit tests and
    // `current_module_of_names_the_loaded_module`, which drive the
    // reedline `KioPrompt` directly.
    //
    // Over piped stdin (this harness) the prompt is **not** written to
    // stdout: reedline's `Prompt` only renders on the interactive
    // terminal path, and a piped transcript has no terminal control
    // stream. The earlier rustyline-driven REPL leaked the prompt to
    // stdout even over a pipe; the reedline non-TTY branch deliberately
    // does not; see `repl::run_loop_piped`. This test pins the
    // no-prompt-over-pipe contract so a future "always print a prompt"
    // regression fails loudly, while the `:enter` itself still succeeds.
    let pkg = minimal_package("promptmodule");
    let out = run_repl(pkg.path(), &[":enter demo/main", ":quit"]);
    assert!(
        out.contains("entered demo/main"),
        "the load should still succeed, got:\n{out}"
    );
    // Neither the input symbol nor the module-context line reaches
    // piped stdout.
    assert!(
        !out.contains("kio> ") && !out.contains("(no module —"),
        "no interactive prompt should reach piped stdout, got:\n{out}"
    );
}

#[test]
fn repl_piped_stdin_does_not_require_tty() {
    // Explicit assertion on the non-TTY branch: reedline puts the
    // terminal in raw mode unconditionally and errors on a pipe, so the
    // REPL must take a `BufRead` path when stdin is not a terminal. Feed
    // a small transcript over piped stdin and confirm the process exits
    // zero with the expected output. The existing smokes cover this
    // implicitly; this one pins the behaviour so a future "always
    // construct reedline" change fails loudly with a raw-mode error
    // instead of running.
    let pkg = minimal_package("pipednotty");
    let mut child = Command::new(test_binary!("kio"))
        .arg("repl")
        .current_dir(pkg.path())
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn kio repl");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        writeln!(stdin, ":enter demo/main").expect("write :enter");
        writeln!(stdin, ":t run").expect("write :t");
        // Drop stdin without `:quit` — EOF on the pipe must break the
        // loop the same as Ctrl-D would on the interactive path.
    }
    let output = child.wait_with_output().expect("wait for kio repl");
    assert!(
        output.status.success(),
        "piped stdin should exit zero (no raw-mode requirement), status: {:?}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("entered demo/main"),
        "the transcript should have run, got:\n{stdout}"
    );
    assert!(
        stdout.contains("run :"),
        "`:t run` should have produced a type, got:\n{stdout}"
    );
    // EOF (no `:quit`) still reaches the clean-exit `bye`.
    assert!(
        stdout.contains("bye"),
        "EOF should exit cleanly, got:\n{stdout}"
    );
}

#[test]
fn piped_repl_omits_history_and_reedline_can_persist_it() {
    // The interactive path persists history to
    // the platform data directory via reedline's `FileBackedHistory`,
    // which appends entries as they are submitted. The smoke harness
    // drives *piped* stdin (no TTY), where history is intentionally off
    // — reedline is never constructed, so no history file is written —
    // and no PTY harness exists yet to exercise the interactive path
    // end-to-end. This test pins the two observable, PTY-free facts:
    //
    //  1. A piped session does **not** create the history file (history
    //     is off for non-TTY stdin, by design).
    //  2. The reedline `FileBackedHistory` mechanism the interactive
    //     path uses does round-trip entries through that same path —
    //     verified by driving `FileBackedHistory` directly against the
    //     resolved path, so the persistence plumbing regression-fails
    //     loudly even without a terminal.
    use reedline::{FileBackedHistory, History, HistoryItem, SearchQuery};

    let home = TempPackage::new("history");
    let data_home = if cfg!(target_os = "macos") {
        home.path().join("Library/Application Support")
    } else {
        home.path().join("data")
    };
    let pkg = minimal_package("histpkg");

    // (1) On Unix we can redirect the platform data directory to the
    // fixture. Windows gets its known folders from the user's profile.
    let mut child = Command::new(test_binary!("kio"))
        .arg("repl")
        .current_dir(pkg.path())
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env("HOME", home.path())
        .env("XDG_DATA_HOME", &data_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn kio repl");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        writeln!(stdin, ":mods").expect("write :mods");
        writeln!(stdin, ":quit").expect("write :quit");
    }
    let status = child.wait().expect("wait for kio repl");
    assert!(status.success(), "piped session should exit zero");
    let history_path = data_home.join("kio/history");
    #[cfg(unix)]
    assert!(
        !history_path.exists(),
        "piped stdin keeps history off — no file should be written at {}",
        history_path.display()
    );

    // (2) The `FileBackedHistory` mechanism the interactive path uses
    // round-trips entries through the resolved path. Write a session's
    // worth of entries, drop the history (its `Drop` syncs to disk),
    // then re-open the same path and confirm the prior entries survive.
    {
        let mut history = FileBackedHistory::with_file(1000, history_path.clone())
            .expect("open file-backed history");
        history
            .save(HistoryItem::from_command_line(":enter demo/main"))
            .expect("save first entry");
        history
            .save(HistoryItem::from_command_line(":t run"))
            .expect("save second entry");
        history.sync().expect("sync history to disk");
    }
    assert!(
        history_path.exists(),
        "FileBackedHistory should have written the history file"
    );
    let reopened =
        FileBackedHistory::with_file(1000, history_path.clone()).expect("re-open history");
    let entries = reopened
        .search(SearchQuery::everything(
            reedline::SearchDirection::Forward,
            None,
        ))
        .expect("read history entries");
    let lines: Vec<&str> = entries.iter().map(|e| e.command_line.as_str()).collect();
    assert!(
        lines.contains(&":enter demo/main") && lines.contains(&":t run"),
        "the prior session's entries should persist, got: {lines:?}"
    );
}

#[test]
fn repl_startup_is_blank_slate_with_no_selectors() {
    // A fresh prompt starts in scratch, even when the package has modules.
    let pkg = TempPackage::new("startupblank");
    pkg.write_demo_package();
    pkg.write("src/demo/a.kio", "mod demo/a;\npub fn fa() -> . { () }\n");
    pkg.write("src/demo/b.kio", "mod demo/b;\npub fn fb() -> . { () }\n");
    let out = run_repl(pkg.path(), &[":mods", ":quit"]);
    let banner = out.split_once("no modules loaded").unwrap().0;
    assert!(
        banner.contains("available") && banner.contains(":enter"),
        "{out}"
    );
    assert!(!out.contains(":load"), "{out}");
    assert!(
        !out.contains("loaded:"),
        "blank-slate startup loads nothing — no `loaded:` line, got:\n{out}"
    );
    // The startup banner does not print a `package:` line.
    assert!(
        !out.contains("package:"),
        "the old `package: <path>` banner line is gone, got:\n{out}"
    );
    // `:mods` confirms nothing is loaded at startup.
    assert!(
        out.contains("no modules loaded"),
        "`:mods` should report an empty session at startup, got:\n{out}"
    );
}

#[test]
fn repl_startup_selector_filters_to_a_subset() {
    // A positional `<selector>` loads a chosen subset at startup
    // instead of opening on a blank slate. Matching is by module path,
    // filename, or stem.
    let pkg = TempPackage::new("startupsel");
    pkg.write_demo_package();
    pkg.write("src/demo/a.kio", "mod demo/a;\npub fn fa() -> . { () }\n");
    pkg.write("src/demo/b.kio", "mod demo/b;\npub fn fb() -> . { () }\n");
    // Selector by module path: only `demo/a` should be loaded.
    let out = run_repl_with_args(pkg.path(), &["demo/a"], &[":mods", ":quit"]);
    assert!(
        out.contains("demo/a"),
        "selected module should load, got:\n{out}"
    );
    // `demo/b` was not selected and shouldn't show in `:mods` output.
    // (The banner / mods output is short — a substring check is enough.)
    assert!(
        !out.lines().any(|line| line.contains("demo/b")),
        "unselected module should not be loaded, got:\n{out}"
    );
}

#[test]
fn repl_startup_selector_by_filename() {
    // Selectors can name a regular module's filename (with or
    // without the `.kio` extension) or its stem.
    let pkg = TempPackage::new("startupfile");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\npub fn run() -> . { () }\n",
    );
    pkg.write(
        "src/demo/util.kio",
        "mod demo/util;\npub fn helper() -> . { () }\n",
    );
    // `main.kio` (with extension) selects `demo/main`.
    let out = run_repl_with_args(pkg.path(), &["main.kio"], &[":mods", ":quit"]);
    assert!(out.contains("demo/main"), "got:\n{out}");
    assert!(
        !out.lines().any(|line| line.contains("demo/util")),
        "got:\n{out}"
    );
}

#[test]
fn repl_startup_selector_mismatch_exits_usage() {
    // A selector that matches no regular module is a usage error.
    let pkg = minimal_package("badsel");
    let (code, combined) = run_repl_expect_failure(pkg.path(), &["does.not.exist"]);
    assert_ne!(code, 0, "selector mismatch should exit non-zero");
    assert!(
        combined.contains("does.not.exist"),
        "error should name the bad selector, got:\n{combined}"
    );
    assert!(
        combined.contains("regular module"),
        "error should reference regular modules, got:\n{combined}"
    );
}

#[test]
fn repl_startup_selector_dotted_module_path_does_not_match_slash_module() {
    let pkg = TempPackage::new("startupdottedsel");
    pkg.write_demo_package();
    pkg.write("src/demo/a.kio", "mod demo/a;\npub fn fa() -> . { () }\n");

    let (code, combined) = run_repl_expect_failure(pkg.path(), &["demo.a"]);
    assert_ne!(code, 0, "dotted selector should exit non-zero");
    assert!(
        combined.contains("selector `demo.a` matches no regular module"),
        "error should name the dotted selector, got:\n{combined}"
    );
    assert!(
        combined.contains("demo/a"),
        "error should list the slash module path, got:\n{combined}"
    );
}

#[test]
fn repl_doc_renders_doc_comment() {
    let pkg = minimal_package("doc");
    let out = run_repl(pkg.path(), &[":enter demo/main", ":doc run", ":quit"]);
    assert!(
        out.contains("The package entry point."),
        "doc-comment should render, got:\n{out}"
    );
    assert!(
        out.contains("fn run"),
        "signature should render, got:\n{out}"
    );
}

#[test]
fn repl_recursive_group_doc_preserves_context_and_selected_prose() {
    let pkg = TempPackage::new("recursive-group-doc");
    pkg.write("demo.pkg.kio", "pkg demo; bridge { demo/**; }\n");
    pkg.write("src/demo/main.kio", "mod demo/main;\n\n/// Group prose.\nrec {\n  /// Alias prose.\n  type Chain = Node;\n  /// Nominal prose.\n  type { Node: . | Chain { mk; get; }; };\n}\n");
    for command in [
        ":doc Node",
        ":doc demo/main.Node",
        ":signature Node",
        ":source Node",
    ] {
        let out = run_repl(pkg.path(), &[":enter demo/main", command, ":quit"]);
        assert!(out.contains("rec {"), "{command}: {out}");
        assert!(out.contains("type Chain = Node;"), "{command}: {out}");
        assert!(out.contains("type { Node: . | Chain"), "{command}: {out}");
        assert!(!out.contains("Alias prose."), "{command}: {out}");
        assert!(!out.contains("Group prose."), "{command}: {out}");
        if command.starts_with(":doc") {
            assert_eq!(out.matches("Nominal prose.").count(), 1, "{out}");
        }
    }
}

#[test]
fn repl_recursive_nominal_docs_show_their_source_owner() {
    let pkg = TempPackage::new("recursive-label-doc");
    pkg.write("demo.pkg.kio", "pkg demo; bridge { demo/**; }\n");
    pkg.write("src/demo/main.kio", "mod demo/main;\nrec {\n  type Tree = Twig;\n  /// Twig prose.\n  type { Twig: . | Tree; };\n}\n/// List prose.\nrec type { List: . | List; };\n");
    for (name, context, prose) in [
        ("Twig", "rec {", "Twig prose."),
        ("List", "rec type", "List prose."),
    ] {
        let command = format!(":doc {name}");
        let out = run_repl(pkg.path(), &[":enter demo/main", &command, ":quit"]);
        assert!(out.contains(context), "{out}");
        assert_eq!(out.matches(prose).count(), 1, "{out}");
    }
}

#[test]
fn repl_intrinsic_in_scope_resolves_via_which_doc_and_bare_input() {
    // When a loaded module declares `import __intrinsics__;`, the
    // intrinsic names (`__left__`, `__fst__`, `__pair__`, …)
    // resolve through `:which`, `:doc`, and the bare-input router.
    let pkg = TempPackage::new("intrinsicresolve");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\nimport __intrinsics__;\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":which __left__",
            ":doc __left__",
            // Bare input → router dispatches to `:doc`.
            "__fst__",
            // Another intrinsic via `:which`.
            ":which __pair__",
            ":quit",
        ],
    );
    // `:which __left__` reports intrinsic-in-scope.
    assert!(
        out.contains("__left__")
            && out
                .lines()
                .any(|l| l.contains("__left__") && l.contains("intrinsic in scope")),
        "`:which __left__` should report intrinsic-in-scope, got:\n{out}"
    );
    // `:doc __left__` renders the scope provenance + type scheme.
    assert!(
        out.lines()
            .any(|l| l.contains("__left__") && l.contains("intrinsic in scope")),
        "`:doc __left__` should explain provenance, got:\n{out}"
    );
    // Bare `__fst__` routes through `:doc`.
    assert!(
        out.lines()
            .any(|l| l.contains("__fst__") && l.contains("intrinsic in scope")),
        "bare `__fst__` should dispatch through `:doc`, got:\n{out}"
    );
    // `:which __pair__` likewise.
    assert!(
        out.lines()
            .any(|l| l.contains("__pair__") && l.contains("intrinsic in scope")),
        "`:which __pair__` should report intrinsic-in-scope, got:\n{out}"
    );
}

#[test]
fn repl_comptime_in_scope_resolves_via_which_doc_and_bare_input() {
    let pkg = TempPackage::new("comptimeresolve");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\nimport __comptime__;\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":which __reflect_type__",
            ":doc __reflect_type__",
            "__Type__",
            ":which __structural_recur__",
            ":quit",
        ],
    );
    assert!(
        out.lines()
            .any(|l| l.contains("__reflect_type__") && l.contains("compile-time helper in scope")),
        "`:which __reflect_type__` should report comptime-in-scope, got:\n{out}"
    );
    assert!(
        out.contains("__reflect_type__ :") && out.contains("Reflects a type argument"),
        "`:doc __reflect_type__` should render its signature and docs, got:\n{out}"
    );
    assert!(
        out.contains("type __Type__"),
        "bare `__Type__` should dispatch through `:doc`, got:\n{out}"
    );
    assert!(
        out.lines().any(|l| {
            l.contains("__structural_recur__") && l.contains("compile-time helper in scope")
        }),
        "`:which __structural_recur__` should report comptime-in-scope, got:\n{out}"
    );
}

#[test]
fn repl_doc_on_a_module_renders_summary() {
    // `:doc <module>` renders the module summary: doc-comment +
    // item count + import count.
    let pkg = TempPackage::new("docmodule");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "/// The main module of the demo package.\nmod demo/main;\n\n\
         pub fn run() -> . { () }\n\
         fn helper() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":doc demo/main", ":quit"]);
    assert!(
        out.contains("The main module of the demo package."),
        "module doc-comment should render, got:\n{out}"
    );
    assert!(out.contains("mod demo/main"), "got:\n{out}");
    assert!(out.contains("2 declared items"), "got:\n{out}");
}

#[test]
fn repl_bare_module_name_routes_through_doc() {
    // A bare module path now routes through `:doc`, so typing the
    // module's `/`-joined path renders the module summary.
    let pkg = TempPackage::new("docmodulebare");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "/// Greeting module.\nmod demo/main;\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", "demo/main", ":quit"]);
    assert!(out.contains("Greeting module."), "got:\n{out}");
    assert!(out.contains("mod demo/main"), "got:\n{out}");
}

#[test]
fn repl_implicit_loading_pulls_in_import_deps() {
    let pkg = TempPackage::new("implicit");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/util.kio",
        "mod demo/util;\npub fn helper() -> . { () }\n",
    );
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\nimport demo/util {fn helper}\n\n\
         pub fn run() -> . { helper() }\n",
    );
    // Blank-slate startup loads nothing; `:enter demo/main` brings the
    // explicit module in and pulls `demo/util` along as an implicit
    // import dep.
    let out = run_repl(pkg.path(), &[":enter demo/main", ":mods", ":quit"]);
    // The explicit module plus its implicit import dep.
    assert!(out.contains("entered demo/main"), "got:\n{out}");
    assert!(
        out.contains("demo/util (via demo/main)"),
        "implicit dep should be marked, got:\n{out}"
    );
}

#[test]
fn repl_leave_restores_scratch_without_visit_imports() {
    let pkg = TempPackage::new("unload");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/util.kio",
        "mod demo/util;\npub fn helper() -> . { () }\n",
    );
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\nimport demo/util {fn helper}\n\n\
         pub fn run() -> . { helper() }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "pure fn sample() -> . { () }",
            ":enter demo/main",
            ":scope",
            "fn nope() -> . { () }",
            ":scope",
            ":leave",
            ":ls",
            ":normalize sample()",
            ":quit",
        ],
    );
    assert!(out.contains("helper"), "{out}");
    assert!(
        out.contains("nope") && out.contains("import __scratch__ as s;"),
        "{out}"
    );
    let (_, scratch) = out
        .split_once("back in scratch")
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        scratch.contains("sample") && scratch.lines().any(|line| line == "()"),
        "{out}"
    );
    assert!(
        !scratch.contains("helper") && !scratch.contains("nope"),
        "{out}"
    );
}

#[test]
fn repl_reference_ownership() {
    let package = TempPackage::new("reference-ownership");
    for (path, source) in [
        (
            "demo/a.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/a.kio"
            ),
        ),
        (
            "demo/b.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/b.kio"
            ),
        ),
        (
            "demo/main.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/main.kio"
            ),
        ),
    ] {
        package.write(path, source);
    }
    let out = run_repl_with_args(
        package.path(),
        &["demo/main"],
        &[
            ":refs truth",
            ":refs second.truth",
            ":refs first.proof",
            ":refs build",
            ":refs Field",
            ":refs second.Field",
            ":refs field",
            ":refs proof",
            ":refs first.field",
            ":which proof",
            ":quit",
        ],
    );
    assert_eq!(
        out.trim_end(),
        include_str!("../../test-data/goldens/00_success/repl_reference_ownership/expected.stdout")
            .trim_end()
    );
}

#[test]
fn repl_which_and_refs() {
    let pkg = TempPackage::new("whichrefs");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         pub fn helper() -> . { () }\n\
         pub fn run() -> . { helper() }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[":enter demo/main", ":which helper", ":refs helper", ":quit"],
    );
    // `:which` reports the FQN.
    assert!(out.contains("demo/main.helper"), "got:\n{out}");
    // `:refs` finds the declaration and the call site.
    assert!(out.contains("references to `helper`"), "got:\n{out}");
}

#[test]
fn repl_packages_lists_and_views_a_package() {
    // `:packages` with no argument lists the `*.pkg.kio` pkg files;
    // `:packages <name>` views one's contract (its `bridge` glob). The
    // command is read-only and independent of the module load path.
    let pkg = minimal_package("packageslist");
    let out = run_repl(pkg.path(), &[":packages", ":packages demo", ":quit"]);
    // The listing names the package by its `.pkg.kio` stem.
    assert!(
        out.lines().any(|l| l.contains("demo")),
        "`:packages` should list the package, got:\n{out}"
    );
    // The view renders the package contract.
    assert!(
        out.contains("pkg demo"),
        "`:packages demo` should render the package header, got:\n{out}"
    );
    assert!(
        out.contains("bridge:") && out.contains("demo/**"),
        "the bridge glob should render, got:\n{out}"
    );
}

#[test]
fn repl_packages_pkgs_synonym_and_loose_only_dir() {
    // The `:pkgs` synonym works, and a package-less (loose-only) module
    // tree reports that there are no packages — the REPL still runs.
    let dir = loose_module_tree("packagesloose");
    let out = run_repl(dir.path(), &[":pkgs", ":quit"]);
    assert!(
        out.contains("no `*.pkg.kio` packages"),
        "a loose-only tree should report no packages, got:\n{out}"
    );
}

#[test]
fn repl_scope_lists_each_section() {
    // `:scope` lists everything in the current module's scope —
    // declared items, imported names by source module, operator
    // bindings, module aliases, and intrinsics state.
    let pkg = TempPackage::new("scopecmd");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/util.kio",
        "mod demo/util;\npub fn helper() -> . { () }\n",
    );
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         import __intrinsics__;\n\
         import __comptime__;\n\
         import demo/util {fn helper}\n\
         import demo/util as u;\n\
         pub fn run() -> . { helper() }\n\
         fn add(x: ., y: .) -> . { x }\n\
         op _ + __ { impl add; };\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":scope", ":quit"]);
    assert!(out.contains("scope of demo/main"), "got:\n{out}");
    assert!(out.contains("declared:"), "got:\n{out}");
    assert!(out.contains("pub fn run"), "got:\n{out}");
    assert!(out.contains("imported:"), "got:\n{out}");
    assert!(out.contains("from demo/util:"), "got:\n{out}");
    assert!(out.contains("operators: op _ + __"), "got:\n{out}");
    assert!(out.contains("module aliases:"), "got:\n{out}");
    assert!(out.contains("u -> demo/util"), "got:\n{out}");
    assert!(out.contains("intrinsics: in scope"), "got:\n{out}");
    assert!(out.contains("comptime: in scope"), "got:\n{out}");
}

#[test]
fn repl_unresolved_name_diagnoses_with_scope_hint() {
    // The "did not resolve" diagnostic now points at `:scope`.
    let pkg = minimal_package("unresolved");
    let out = run_repl(
        pkg.path(),
        &[":enter demo/main", ":t no_such_name", ":quit"],
    );
    assert!(
        out.contains("current scope") && out.contains(":scope"),
        "the unresolved diagnostic should point at `:scope`, got:\n{out}"
    );
}

#[test]
fn repl_refs_labels_with_enclosing_function() {
    // `:refs` labels each hit with the enclosing top-level item —
    // here both the declaration site and the call site sit inside
    // a `fn`, getting two distinct `in fn …` labels.
    let pkg = TempPackage::new("refslabel");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         pub fn callee() -> . { () }\n\
         pub fn caller() -> . { callee() }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":refs callee", ":quit"]);
    assert!(
        out.contains("in fn caller"),
        "call site should be labelled with enclosing fn, got:\n{out}"
    );
    assert!(
        out.contains("in fn callee"),
        "declaration should be labelled with its own fn, got:\n{out}"
    );
}

#[test]
fn repl_refs_labels_import_clause_as_module() {
    // A reference inside an `import` clause is outside every item's span;
    // the label falls back to `in module <path>`.
    let pkg = TempPackage::new("refsuseclause");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/util.kio",
        "mod demo/util;\npub fn callee() -> . { () }\n",
    );
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\nimport demo/util {fn callee}\n\n\
         pub fn run() -> . { callee() }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":refs callee", ":quit"]);
    // The `import demo/util {fn callee}` line sits in demo/main outside
    // any item; the hit's label is the module fallback.
    assert!(
        out.contains("in module demo/main"),
        "import-clause hit should be labelled with module, got:\n{out}"
    );
}

#[test]
fn repl_which_finds_private_item() {
    // `:which` scans declared items — a private (no `pub`) fn is
    // reachable, not just `pub`-exported ones.
    let pkg = TempPackage::new("whichprivate");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         fn priv_helper() -> . { () }\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":which priv_helper",
            ":which run",
            ":quit",
        ],
    );
    // The private fn is found by its FQN.
    assert!(
        out.contains("demo/main.priv_helper"),
        "`:which` should find private items, got:\n{out}"
    );
    // The pub fn still works.
    assert!(
        out.contains("demo/main.run"),
        "`:which` should still find pub items, got:\n{out}"
    );
}

#[test]
fn repl_ls_does_not_leak_internal_nominal_braces() {
    // An anonymous nominal block must list each declared type rather than
    // exposing its structural fragment as an item.
    let pkg = TempPackage::new("lsanonlabels");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\
         pub fn run() -> . { () }\n\
         type { Red: .; Green: .; };\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":ls demo/main", ":quit"]);
    assert!(
        !out.contains("{ … }"),
        "literal `{{ … }}` should not appear in :ls output, got:\n{out}"
    );
    assert!(
        !out.contains("type {"),
        "literal `type {{...}}` should not appear in :ls output, got:\n{out}"
    );
    // Each nominal entry surfaces as its own line.
    assert!(out.contains("type Red"), "got:\n{out}");
    assert!(out.contains("type Green"), "got:\n{out}");
}

#[test]
fn repl_ls_no_arg_lists_current_module() {
    // `:ls` with no argument lists the current module's items — after
    // `:enter demo/main` the current module is `demo/main`, so the
    // no-arg `:ls` should show its declared `fn run`.
    let pkg = minimal_package("lsnoarg");
    let out = run_repl(pkg.path(), &[":enter demo/main", ":ls", ":quit"]);
    assert!(out.contains("entered demo/main"), "got:\n{out}");
    assert!(
        out.contains("demo/main:"),
        "`:ls` should header the current module, got:\n{out}"
    );
    assert!(
        out.contains("fn run"),
        "`:ls` should list the current module's items, got:\n{out}"
    );
}

#[test]
fn repl_ls_with_no_argument_shows_empty_scratch() {
    let pkg = minimal_package("lsnocurrent");
    let out = run_repl(pkg.path(), &[":ls", ":scope", ":quit"]);
    assert!(out.contains("mod `__scratch__` declares no items"), "{out}");
    assert!(out.contains("scope of __scratch__"), "{out}");
    assert!(!out.contains("_scratch0"), "{out}");
}

#[test]
fn repl_synonyms_accepted() {
    let pkg = minimal_package("synonyms");
    // Drive the short synonyms: `:ls` / `:mods` / `:q`.
    let out = run_repl(
        pkg.path(),
        &[":enter demo/main", ":ls demo/main", ":mods", ":q"],
    );
    assert!(out.contains("entered demo/main"), "got:\n{out}");
    assert!(
        out.contains("fn run"),
        "`:ls` should list items, got:\n{out}"
    );
}

#[test]
fn repl_rejects_garbage_expression_input() {
    // A non-`:` line is an expression query. Multi-token garbage that
    // matches no kind — not a name, not an expression, not a module
    // path — keeps the invalid-input guidance above its syntax explanation.
    let pkg = minimal_package("garbageexpr");
    let out = run_repl(pkg.path(), &[":enter demo/main", "hello world", ":quit"]);
    assert!(
        out.contains("not a name or a Kio expression"),
        "garbage input should land in the invalid-input line, got:\n{out}"
    );
}

#[test]
fn repl_bare_name_routes_to_doc() {
    // A bare name (no `:`) now routes to `:doc`: it renders the
    // doc-comment plus the signature, not just the signature.
    let pkg = minimal_package("barenamedoc");
    let out = run_repl(pkg.path(), &[":enter demo/main", "run", ":quit"]);
    assert!(
        out.contains("The package entry point."),
        "a bare name should render the doc-comment (`:doc`), got:\n{out}"
    );
    assert!(
        out.contains("fn run"),
        "the signature should still appear, got:\n{out}"
    );
}

#[test]
fn repl_bare_compound_prints_type_and_normal_form() {
    // A bare compound expression (no `:`) prints both views — the
    // synthesized type line, then the residual normal form. Host-
    // touching expressions commonly stay stuck as residual trees, so
    // the type line is the reliable summary either way.
    let pkg = minimal_package("barecompoundnormalize");
    let out = run_repl(pkg.path(), &[":enter demo/main", "()", ":quit"]);
    assert!(out.contains("() :"), "type line expected, got:\n{out}");
    assert!(
        out.lines().any(|l| l.trim() == "()"),
        "normal-form line expected, got:\n{out}"
    );
}

#[test]
fn repl_bare_input_neither_prints_the_invalid_line() {
    // Input that matches no kind keeps its category guidance pointing at
    // `:help` — not the retired fixed `:doc`/`:normalize` two-command dump.
    let pkg = minimal_package("bareneither");
    let out = run_repl(pkg.path(), &["hello world", ":quit"]);
    assert!(
        out.contains("not a name or a Kio expression"),
        "the invalid-input line should fire, got:\n{out}"
    );
    assert!(out.contains(":help"), "should point at :help, got:\n{out}");
}

#[test]
fn repl_bare_name_footer_lists_applicable_commands() {
    // A bare name routes to `:doc` AND appends a footer advertising the
    // other commands applicable to a name, under their full spellings
    // (`:signature`, `:type`, …). The unit test
    // `applicable_commands_footer_shows_full_spellings` pins the
    // spelling rule; this pins that the footer reaches the transcript.
    let pkg = minimal_package("barenamefooter");
    let out = run_repl(pkg.path(), &[":enter demo/main", "run", ":quit"]);
    assert!(out.contains("also:"), "footer should appear, got:\n{out}");
    assert!(
        out.contains(":signature"),
        "footer should list :signature, got:\n{out}"
    );
    assert!(
        out.contains(":normalize"),
        "footer should list :normalize, got:\n{out}"
    );
    assert!(
        out.contains(":type"),
        "footer should list :type in full, got:\n{out}"
    );
}

#[test]
fn repl_type_on_fully_qualified_path_reports_type() {
    // `:t mod/path.item` — a genuine FQN mixing `/` and `.` — now
    // classifies as a name and reports the item's type, instead of
    // leaking the synthetic wrapper's `;`.
    let pkg = minimal_package("fqntype");
    let out = run_repl(
        pkg.path(),
        &[":enter demo/main", ":t demo/main.run", ":quit"],
    );
    assert!(
        out.contains("run : ") || out.contains("run :"),
        "`:t` on an FQN should report the item's type, got:\n{out}"
    );
    assert!(
        !out.contains("expected `;`"),
        "no synthetic wrapper `;` should leak, got:\n{out}"
    );
}

#[test]
fn repl_type_on_module_path_points_at_ls() {
    // `:t op/main` — a module path, not a value — points at `:ls`,
    // never the generic "did not resolve".
    let pkg = minimal_package("typemodule");
    let out = run_repl(pkg.path(), &[":enter demo/main", ":t demo/main", ":quit"]);
    assert!(
        out.contains("is a module, not a value") && out.contains(":ls demo/main"),
        "`:t` on a module should point at `:ls`, got:\n{out}"
    );
}

#[test]
fn repl_type_on_garbage_reports_cause_without_wrapper_framing() {
    let pkg = minimal_package("typegarbage");
    let out = run_repl(pkg.path(), &[":enter demo/main", ":t 1 +", ":quit"]);
    assert!(
        !out.contains("expected `;`"),
        "no synthetic wrapper `;` should leak, got:\n{out}"
    );
    assert!(out.contains("not a name or a Kio expression"), "{out}");
    assert!(out.contains("<repl>:1:"), "{out}");
    assert!(out.contains('^'), "{out}");
}

#[test]
fn repl_parse_cause_marks_the_actual_prompt_in_all_expression_views() {
    let pkg = minimal_package("parsecause");
    for prefix in ["", ":t ", ":pure ", ":normalize "] {
        let input = format!("{prefix}index(x., 0)");
        let out = run_repl(
            pkg.path(),
            &[":enter demo/main", &input, ":normalize ()", ":quit"],
        );
        assert!(out.contains("not a name or a Kio expression"), "{out}");
        assert!(
            out.contains("<repl>:1:9: error[parse-error]: expected identifier"),
            "{out}"
        );
        assert!(out.contains("1 | index(x., 0)\n  |         ^"), "{out}");
        assert!(
            !out.contains("_expr") && !out.contains("_repl_parse_check_"),
            "{out}"
        );
        assert!(out.lines().any(|line| line == "()"), "{out}");
    }
}

#[test]
fn repl_missing_argument_renders_usage_hint() {
    // `:doc` and `:t` (and other commands that take an argument)
    // get a per-command usage hint when invoked with no argument,
    // not a generic "see `:help`" message.
    let pkg = minimal_package("usagehint");
    let out = run_repl(pkg.path(), &[":doc", ":t", ":quit"]);
    assert!(
        out.contains("Usage: :doc"),
        "`:doc` with no arg should print a usage line, got:\n{out}"
    );
    assert!(
        out.contains("Usage: :type"),
        "`:t` with no arg should print the full-spelling usage line, got:\n{out}"
    );
}

#[test]
fn repl_signature_command_prints_declaration_header() {
    // `:signature` (and its `:sig` short form) prints a name's
    // declaration header, body suppressed.
    let pkg = minimal_package("sigcmd");
    let out = run_repl(
        pkg.path(),
        &[":enter demo/main", ":signature run", ":sig run", ":quit"],
    );
    assert!(
        out.contains("fn run"),
        "`:signature` should print the declaration header, got:\n{out}"
    );
}

#[test]
fn repl_source_includes_preceding_doc_comment() {
    // `:source <name>` prints the canonical-form body prefixed by
    // the contiguous run of `//` and `///` comment lines directly
    // above the declaration.
    let pkg = TempPackage::new("sourcedoc");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         /// First line of the doc.\n\
         /// Second line of the doc.\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":source run", ":quit"]);
    assert!(
        out.contains("/// First line of the doc."),
        "doc-comment line should appear in `:source`, got:\n{out}"
    );
    assert!(
        out.contains("/// Second line of the doc."),
        "every doc-comment line should appear, got:\n{out}"
    );
    assert!(
        out.contains("fn run"),
        "the declaration body should still appear, got:\n{out}"
    );
}

#[test]
fn repl_source_includes_mixed_line_and_doc_comments() {
    // A contiguous run of `//` and `///` lines is kept together —
    // including a line-comment that wouldn't show up in `:doc`.
    let pkg = TempPackage::new("sourcemixed");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         // implementation note (not Kiodoc)\n\
         /// public-facing doc\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":source run", ":quit"]);
    assert!(
        out.contains("// implementation note (not Kiodoc)"),
        "`//` line comment should appear in `:source`, got:\n{out}"
    );
    assert!(
        out.contains("/// public-facing doc"),
        "`///` doc-comment should appear in `:source`, got:\n{out}"
    );
}

#[test]
fn repl_source_skips_comment_separated_by_blank_line() {
    // A blank line between the comment and the declaration severs
    // the attachment — the comment is NOT part of the item's source.
    let pkg = TempPackage::new("sourceblank");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         // detached commentary — blank line below\n\
         \n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":source run", ":quit"]);
    assert!(
        !out.contains("detached commentary"),
        "a blank-line-separated comment should not appear, got:\n{out}"
    );
    assert!(
        out.contains("fn run"),
        "the body should still appear, got:\n{out}"
    );
}

#[test]
fn repl_source_short_synonym_accepted() {
    // `:src` is a first-class synonym for `:source`.
    let pkg = minimal_package("srcsyn");
    let out = run_repl(pkg.path(), &[":enter demo/main", ":src run", ":quit"]);
    assert!(
        out.contains("fn run"),
        "`:src` should print the canonical source, got:\n{out}"
    );
}

#[test]
fn repl_type_on_type_level_name_is_kind_aware_error() {
    // `:t` on a type-level name reports a kind-aware error — the same
    // message shape `kio doc check` produces for `@type`.
    let pkg = TempPackage::new("typelevelt");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\ntype Same[A] = A;\n\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", ":t Same", ":quit"]);
    assert!(
        out.contains("type alias") && out.contains("value binding"),
        "`:t` on a type-level name should be a kind-aware error, got:\n{out}"
    );
}

#[test]
fn repl_compound_expression_normalizes() {
    // A bare compound expression (no `:`) prints its residual normal
    // form. The unit literal reduces to itself: `()`.
    let pkg = minimal_package("compoundexpr");
    let out = run_repl(pkg.path(), &[":enter demo/main", "()", ":quit"]);
    assert!(out.contains("()"), "got:\n{out}");
}

#[test]
fn repl_type_only_named_and_anonymous_types() {
    let pkg = TempPackage::new("type-only-types");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\npub fn mark[A] { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":type mark",
            ":type mark[.]",
            ":type .[B] { () }",
            ":type .[B] { .(value: B) { value } }",
            ":quit",
        ],
    );
    for expected in [
        "mark : [A] .",
        "mark[.] : .",
        ".[B] { () } : [B] .",
        ".[B] { .(value: B) { value } } : [B] B -> B",
    ] {
        assert!(out.lines().any(|line| line == expected), "{out}");
    }
    assert!(
        !out.contains("error[") && !out.contains("does not type-check"),
        "{out}"
    );
}

#[test]
fn repl_type_only_normalization_preserves_written_applications() {
    let pkg = TempPackage::new("type-only-normalization");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\
         pub fn mark[A] { () }\n\
         pub fn nested[A] -> [B] . { .[B] { () } }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":normalize mark[.]",
            ":normalize nested[.]",
            ":normalize nested[.][.]",
            ":type .[A] { .(value: A) { value } }[.](())",
            ":normalize .[A] { .(value: A) { value } }[.](())",
            ":quit",
        ],
    );
    assert!(
        out.lines()
            .any(|line| line == ".[A] { .(value: A) { value } }[.](()) : ."),
        "{out}"
    );
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 3, "{out}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("<closure demo/main.nested::<")),
        "{out}"
    );
    assert!(
        !out.contains("error[") && !out.contains("does not type-check"),
        "{out}"
    );
}

#[test]
fn repl_type_only_explicit_unit_residual_query() {
    let pkg = TempPackage::new("type-only-unit-residual");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\npub fn delayed[A]() { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":type delayed",
            ":type delayed[.]",
            ":normalize delayed[.]",
            ":type delayed[.](())",
            ":normalize delayed[.](())",
            ":quit",
        ],
    );
    for expected in [
        "delayed : [A] . -> .",
        "delayed[.] : . -> .",
        "delayed[.](()) : .",
    ] {
        assert!(out.lines().any(|line| line == expected), "{out}");
    }
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 1, "{out}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("<closure demo/main.") && line.ends_with('>')),
        "{out}"
    );
    assert!(
        !out.contains("error[") && !out.contains("does not type-check"),
        "{out}"
    );
}

#[test]
fn repl_normalize_and_t_expression_commands() {
    // `:normalize <expr>` prints the residual NF; `:t <expr>` prints the
    // synthesized type. Exercise both over a function call: the call
    // β-reduces through the fn's body, so the NF is the body's value.
    let pkg = TempPackage::new("normt");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         pub fn greeting() -> . & . { ((), ()) }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":t greeting()",
            ":normalize greeting()",
            ":quit",
        ],
    );
    // `:t` reports the call's synthesized type.
    assert!(
        out.lines().any(|line| line == "greeting() : . & ."),
        "`:t <expr>` should print the type, got:\n{out}"
    );
    // `:normalize` reduces `greeting()` to its body's value.
    assert!(
        out.contains("__pair__((), ())"),
        "`:normalize <expr>` should print the residual NF, got:\n{out}"
    );
}

#[test]
fn repl_pure_uses_declaration_contracts_and_pure_context_typechecking() {
    let pkg = TempPackage::new("pure-query");
    pkg.write("demo.pkg.kio", "pkg demo;\n\nbridge { demo/main; }\n");
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         host type Text role(str);\n\
         host fn emit(value: Text) -> .;\n\n\
         pure fn _expr0(x: .) -> . { x }\n\
         pure fn identity(x: .) -> . { x }\n\
         fn unrestricted(x: .) -> . { x }\n\
         type Alias = .;\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":signature identity",
            ":signature emit",
            ":signature Text",
            ":pure ()",
            ":pure identity",
            ":pure demo/main.identity",
            ":pure identity(())",
            ":pure unrestricted",
            ":pure unrestricted(())",
            ":pure emit",
            ":pure emit(\"seen\")",
            ":pure .(x: .) { x }",
            ":pure (.(x: .) { x })(())",
            ":pure .(_x: .) { emit(\"captured\") }",
            ":pure Alias",
            ":quit",
        ],
    );
    for expected in ["pure fn identity", "host fn emit", "host type Text"] {
        assert!(out.contains(expected), "missing {expected}: {out}");
    }
    let verdicts: Vec<&str> = out
        .lines()
        .filter(|line| matches!(*line, "pure" | "impure"))
        .collect();
    assert_eq!(
        verdicts,
        [
            "pure", "pure", "pure", "pure", "impure", "impure", "impure", "impure", "pure", "pure",
            "impure",
        ],
        "each declaration, FQN, call, and lambda query needs its own verdict:\n{out}"
    );
    assert!(
        out.contains("`Alias` is a type alias") && out.contains("expects an executable value"),
        "a type-level declaration should receive a kind-aware diagnostic:\n{out}"
    );
    assert!(
        !out.contains("_expr"),
        "synthetic query framing leaked into the transcript:\n{out}"
    );
}

#[test]
fn repl_query_wrapper_does_not_capture_unresolved_spelling() {
    let pkg = TempPackage::new("query-wrapper-capture");
    pkg.write("demo.pkg.kio", "pkg demo;\n\nbridge { demo/main; }\n");
    pkg.write("src/demo/main.kio", "mod demo/main;\n");

    let out = run_repl(
        pkg.path(),
        &[":enter demo/main", ":pure (_expr0)", ":t (_expr1)", ":quit"],
    );

    assert!(
        out.contains("error[name-resolution-error]  unbound name `_expr0`")
            && out.contains("error[name-resolution-error]  unbound name `_expr1`")
            && !out.lines().any(|line| line == "pure"),
        "unresolved query spellings must remain unresolved:\n{out}"
    );
}

#[test]
fn repl_query_wrapper_avoids_existing_name_for_type_query() {
    let pkg = TempPackage::new("type-query-wrapper-collision");
    pkg.write("demo.pkg.kio", "pkg demo;\n\nbridge { demo/main; }\n");
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\npure fn _expr0(x: .) -> . { x }\n",
    );

    let out = run_repl(pkg.path(), &[":enter demo/main", ":t ()", ":quit"]);

    assert!(
        out.contains("() : .") && !out.contains("duplicate top-level declaration"),
        "`:t` must not collide with a legal same-module declaration:\n{out}"
    );
}

#[test]
fn repl_query_wrapper_stays_distinct_from_macro_capture() {
    let pkg = TempPackage::new("query-wrapper-macro-capture");
    pkg.write(
        "demo.pkg.kio",
        "pkg demo;\n\nbridge { demo/main; demo/macros; }\n",
    );
    pkg.write(
        "src/demo/macros.kio",
        "mod demo/macros;\n\n\
         import __comptime__;\n\n\
         pub pure fn _expr0() -> . { () }\n\n\
         pub pure fn captured_call_impl(\n\
           ct: __Comptime__, captured: __Checked_term__, _unit: __Checked_term__\n\
         ) -> __Checked_term__ {\n\
           __term_call__(ct, __term_type__(ct, captured), captured, __term_unit__(ct))\n\
         }\n\n\
         pub macro captured_call : . -> . { captures _expr0; impl captured_call_impl; };\n",
    );
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\nimport demo/macros {macro captured_call}\n",
    );

    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            ":pure captured_call()",
            ":normalize captured_call()",
            ":quit",
        ],
    );

    assert!(
        out.lines().any(|line| line == "pure") && out.lines().any(|line| line == "()"),
        "the macro's resolved capture must remain distinct from the same-spelled wrapper:\n{out}"
    );
    assert!(
        !out.contains("duplicate top-level declaration")
            && !out.contains("error[")
            && !out.contains("does not type-check"),
        "the elaborated query must stay valid:\n{out}"
    );
}

#[test]
fn repl_multiline_normalize_match_block() {
    // Multi-line input: a `:normalize` whose expression opens a brace on the
    // first physical line and closes it on the next is gathered into one
    // input and normalized once — no parse error fires on the partial
    // first line. The piped path reconstructs the continuation the
    // interactive validator drives, so the transcript reads exactly as a
    // user typing across the `... ` continuation prompt would.
    let pkg = TempPackage::new("multilinenorm");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         pub fn greeting() -> . & . { ((), ()) }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            // The expression opens a brace-delimited lambda body on line one
            // and closes it on line two; the call applies the lambda
            // to `()`. Gathered as one `:normalize`, it reduces to the
            // body's value.
            ":normalize (.(x: .) {",
            "  greeting()",
            "})(())",
            ":quit",
        ],
    );
    // The gathered input normalizes to the residual NF — proof the
    // two physical lines were joined and reduced as one expression.
    assert!(
        out.contains("__pair__((), ())"),
        "the multi-line `:normalize` should reduce to the fn body's value, got:\n{out}"
    );
    // The partial first line (`:normalize (.(x: .) {`) must NOT have
    // been dispatched on its own — that would surface a parse error
    // about an unexpected end of input / unclosed brace. The clean run
    // shows no such diagnostic.
    assert!(
        !out.contains("error["),
        "no parse error should fire on the partial first line, got:\n{out}"
    );
}

#[test]
fn repl_product_literal_normalizes() {
    // A bare product literal's residual NF is the product itself.
    let pkg = TempPackage::new("strlit");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(pkg.path(), &[":enter demo/main", "((), ())", ":quit"]);
    // The residual NF is the product literal.
    assert!(
        out.contains("__pair__((), ())"),
        "a product literal should reduce to itself, got:\n{out}"
    );
}

#[test]
fn repl_normalize_reduces_compound_expression() {
    // `:normalize` and bare-compound queries print the **residual normal
    // form**, not the surface form: a call into a sibling module's
    // fn unfolds through that fn's body, and the result is the body's
    // value — not the call expression as written.
    let pkg = TempPackage::new("normnf");
    pkg.write_demo_package();
    pkg.write(
        "src/demo/util.kio",
        "mod demo/util;\n\n\
         pub fn shout() -> . & . { ((), ()) }\n",
    );
    pkg.write(
        "src/demo/main.kio",
        "mod demo/main;\n\nimport demo/util {fn shout}\n\n\
         pub fn pick() -> . & . { shout() }\n\
         pub fn run() -> . { () }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            ":enter demo/main",
            // Calling an imported sibling-module fn reduces through
            // its body.
            ":normalize shout()",
            // Two-step unfold: `pick()` → its body `shout()` → the product.
            ":normalize pick()",
            ":quit",
        ],
    );
    // The product of the unfolded fn body shows up — not `shout()`,
    // which is the surface form.
    assert!(
        out.contains("__pair__((), ())"),
        "fn unfold should produce the body's value, got:\n{out}"
    );
    // Two-step unfold also lands on the same product.
    let product_count = out.matches("__pair__((), ())").count();
    assert!(
        product_count >= 2,
        "both `:normalize shout()` and `:normalize pick()` should reduce to `__pair__((), ())`, got:\n{out}"
    );
}

#[test]
fn scratch_revision_order_and_removal_are_the_same_with_shared_analysis() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("billing.kio"),
        "mod billing; pub host type Money role(str);",
    )
    .unwrap();
    std::fs::write(root.path().join("_scratch0.kio"), "mod _scratch0;").unwrap();
    for args in [&[][..], &["--linger=2s"][..]] {
        let out = run_repl_with_args(
            root.path(),
            args,
            &[
                ":ls billing",
                "import billing {type Money}",
                r#"pure fn currency() -> Money { "USD" }"#,
                "pure fn invoice() -> Money { currency() }",
                ":normalize invoice()",
                r#"pure fn euro() -> Money { "EUR" }"#,
                "pure fn currency() -> Money { euro() }",
                ":normalize invoice()",
                "pure fn euro() -> Money { invoice() }",
                ":normalize invoice()",
                ":undef euro",
                ":normalize invoice()",
                ":scope",
                ":which invoice",
                ":refs currency",
                ":undef -r euro",
                ":ls",
                ":q",
            ],
        );
        let values: Vec<_> = out.lines().filter(|line| line.starts_with('"')).collect();
        assert_eq!(
            values,
            [r#""USD""#, r#""EUR""#, r#""EUR""#, r#""EUR""#],
            "{out}"
        );
        for needle in [
            "dependency cycle",
            ":undef -r euro",
            "from billing: Money (REPL)",
            "__scratch__.invoice",
            "__scratch__:",
            "removed currency, invoice, euro",
            "declares no items",
        ] {
            assert!(out.contains(needle), "missing {needle} in {out}");
        }
        assert!(!out.contains("_scratch1"), "{out}");
    }
}

#[test]
fn scratch_revision_can_use_a_later_operator_and_follows_its_implementation() {
    let pkg = tempfile::tempdir().unwrap();
    let out = run_repl(
        pkg.path(),
        &[
            "host type Text role(str);",
            r#"pure fn greet() -> Text { "before" }"#,
            "let value = greet();",
            "pure fn first(x: Text, _y: Text) -> Text { x }",
            "op _ + _ { impl first }",
            r#"pure fn greet() -> Text { "one"[Text] + "two"[Text] }"#,
            r#"let value = greet() + "three"[Text];"#,
            ":normalize value",
            ":refs op _ + _",
            ":undef first",
            ":normalize value",
            "pure fn first(_x: Text, y: Text) -> Text { y }",
            ":normalize value",
            ":undef -r first",
            ":ls",
            ":q",
        ],
    );
    let answers: Vec<_> = out.lines().filter(|line| line.starts_with('"')).collect();
    assert_eq!(answers, [r#""one""#, r#""one""#, r#""three""#], "{out}");
    for expected in [
        "in fn greet",
        "in let value",
        "greet, value, op _ + _ still depend on `first`",
        "removed greet, value, first, op _ + _",
        "host type Text",
    ] {
        assert!(out.contains(expected), "{out}");
    }
}

#[test]
fn scratch_variadic_removal_follows_nested_uses() {
    let pkg = tempfile::tempdir().unwrap();
    let out = run_repl(
        pkg.path(),
        &[
            "pure fn first(x: ., _y: .) { x }",
            "pure fn empty() { () }",
            "op_var [% %] { foldr first empty }",
            "pure fn revised() { [% () %] }",
            "let result = [% revised() %];",
            ":normalize result",
            ":undef empty",
            ":undef -r empty",
            ":scope",
            ":q",
        ],
    );
    assert!(out.lines().any(|line| line == "()"), "{out}");
    assert!(
        out.contains("op_var [% %], revised, result still depend"),
        "{out}"
    );
    assert!(
        out.contains("removed empty, op_var [% %], revised, result"),
        "{out}"
    );
    assert!(out.contains("fn first"), "{out}");
}

#[test]
fn selected_operators_use_the_local_spelling_in_each_module() {
    let pkg = TempPackage::new("scratch-selected-op");
    pkg.write(
        "sample.kio",
        "mod sample; pub host type Text role(str);
        pub pure fn first(x: Text, _y: Text) -> Text { x }
        pub op _ + _ { impl first }",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {type Text; op _ + _ as _ %% _}",
            r#"pure fn selected() -> Text { "one"[Text] %% "two"[Text] }"#,
            r#"let result = selected() %% "three"[Text];"#,
            ":normalize result",
            ":refs op _ %% _",
            ":enter sample",
            r#"pure fn local() -> Text { "a"[Text] + "b"[Text] }"#,
            r#"let local_value = "c"[Text] + "d"[Text];"#,
            ":normalize local()",
            ":leave",
            ":enter sample",
            ":normalize local_value",
            ":undef local",
            ":leave",
            ":normalize result",
            ":q",
        ],
    );
    assert_eq!(
        out.lines().filter(|line| *line == r#""one""#).count(),
        2,
        "{out}"
    );
    assert!(
        out.contains("in fn selected") && out.contains("in let result"),
        "{out}"
    );
    for expected in [r#""a""#, r#""c""#, "removed local"] {
        assert!(out.lines().any(|line| line == expected), "{out}");
    }
}

#[test]
fn pasted_declarations_keep_their_modifiers_and_remain_available_during_a_visit() {
    let pkg = TempPackage::new("scratch-visibility");
    pkg.write("prices.kio", "mod prices;");
    let out = run_repl(
        pkg.path(),
        &[
            "pure pub fn pasted() { () }",
            "pub pure fn helper() { pasted() }",
            "fn plain() { () }",
            ":source pasted",
            ":source helper",
            ":source plain",
            ":enter prices",
            "import __scratch__ as s;",
            ":normalize s.plain()",
            ":normalize s.helper()",
            ":q",
        ],
    );
    assert!(
        out.contains("pub pure fn pasted() { () }")
            && out.contains("pub pure fn helper() { pasted() }")
            && out.lines().any(|line| line == "fn plain() { () }"),
        "{out}"
    );
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
}

#[test]
fn inspection_keeps_saved_closure_locations() {
    let pkg = TempPackage::new("visit-source");
    pkg.write(
        "prices.kio",
        "mod prices;\npure fn make() -> . -> . { .(_x:.) { () } }\n",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "let x = ();",
            ":enter prices",
            ":normalize make()",
            "import __scratch__ as s;",
            ":normalize make()",
            ":q",
        ],
    );
    let closures = out
        .lines()
        .filter(|line| line.starts_with("<closure "))
        .collect::<Vec<_>>();
    assert_eq!(closures.len(), 2, "{out}");
    assert_eq!(closures[0], closures[1], "{out}");
}

#[test]
fn inspection_gives_actionable_repair_advice() {
    let pkg = TempPackage::new("visit-recovery");
    pkg.write("demo/main.kio", "mod demo/main;");
    pkg.write("tax.kio", "mod tax; pub pure fn unit() { () }");
    let mut repl = AutoReloadRepl::with_flags(pkg.path(), &[]);
    for command in [
        ":leave",
        "import tax as t;",
        "let .(a: ., b: .) = (t.unit(), ());",
        ":enter tax",
        "import __scratch__ as s;",
        ":t s.b",
    ] {
        repl.send(command);
    }
    repl.wait_for("s.b : .", false);
    rewrite_with_distinct_mtime(
        &pkg.path().join("tax.kio"),
        "mod tax; pub pure fn unit() -> . & . { ((), ()) }",
    );
    repl.wait_for("reloaded ", true);
    let out = repl.finish();
    let (_, advice) = out
        .split_once("unavailable in scratch")
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        advice.contains(":leave") && advice.contains(":undef -r a"),
        "{out}"
    );
}

#[test]
fn inspection_keeps_private_helpers_out_of_source_and_suggestions() {
    let pkg = TempPackage::new("private-bindings");
    pkg.write("prices.kio", "mod prices;");
    let out = run_repl(
        pkg.path(),
        &[
            "let .(a, b) = ((), ());",
            ":doc __scratch__",
            "pure fn y() { _group() }",
            ":q",
        ],
    );
    assert!(
        !out.contains("_group0") && !out.contains("_scratch0"),
        "{out}"
    );
}

#[test]
fn scratch_refs_follow_lambda_type_annotations() {
    let pkg = TempPackage::new("lambda-references");
    let out = run_repl(
        pkg.path(),
        &["type T = .;", "let f = .(u:T) { u };", ":refs T", ":q"],
    );
    assert!(out.contains("__scratch__:2:13  in let f"), "{out}");
}

#[test]
fn scratch_refs_include_operators_and_literals_in_pattern_initializers() {
    let pkg = TempPackage::new("initializer-references");
    let out = run_repl(
        pkg.path(),
        &[
            "pure fn add(x:., y:.) { x }",
            "op _ + __ { impl add; };",
            "let .(a, b) = (() + (), ());",
            "host type I32 role(i32);",
            "lit x = 123;",
            "let .(d,e)=(x[I32],x[I32]);",
            ":refs op _ + __",
            ":refs x",
            ":q",
        ],
    );
    for hit in [
        "3:19  in let a, b",
        "6:13  in let d, e",
        "6:20  in let d, e",
    ] {
        assert_eq!(
            out.matches(&format!("__scratch__:{hit}")).count(),
            1,
            "{out}"
        );
    }
    assert!(!out.contains("_group"), "{out}");
}

#[test]
fn grouped_initializers_run_once_per_expression() {
    let pkg = TempPackage::new("pattern-sharing");
    pkg.write("prices.kio", "mod prices;");
    let out = run_repl(
        pkg.path(),
        &[
            "import __intrinsics__;",
            "host fn choose() -> . | .;",
            "fn collapse() { __either__[.][.][.](choose(), .(x:.) {x}, .(y:.) {y}) }",
            "let .(a,b) = .() { let x = collapse(); (x,x) }();",
            ":norm (a,b)",
            ":enter prices",
            "import __scratch__ as s;",
            ":norm (s.a,s.b)",
            ":leave",
            "host fn other() -> . | .;",
            "fn collapse() { __either__[.][.][.](other(), .(x:.) {x}, .(y:.) {y}) }",
            ":norm (a,b)",
            "let .(c,_) = (collapse(), ());",
            ":norm (c,c)",
            "let d = collapse();",
            ":norm (d,d)",
            "import __comptime__;",
            "host fn get() -> __Comptime__;",
            "fn inside[A](read: . -> A) -> A { __structural_recur__(get())[.][.][A]((), (), .(_next: (. & .) -> A, _fuel: ., _input: .) -> A { read() }) }",
            ":norm inside(.() { (a,b) })",
            ":norm (a, inside(.() { b }))",
            ":norm (inside(.() { a }), b)",
            ":norm __structural_recur__(get())[.][.][.]((), (), .(next: (. & .) -> ., fuel: ., input: .) { let _ = a; let _ = next(fuel,input); b })",
            "let saved = __structural_recur__(get())[.][.][. -> .]((), (), .(next: (. & .) -> . -> ., fuel: ., input: .) -> . -> . { .() { next(fuel, input)() } });",
            ":norm .() { let _ = saved; inside(.() { saved() }) }()",
            ":q",
        ],
    );
    // Each reduction of the stuck case creates fresh binders. Two uses of
    // the same binding must see the very same residual case.
    let pairs = out
        .lines()
        .filter_map(|line| line.strip_prefix("__pair__("))
        .collect::<Vec<_>>();
    assert_eq!(out.matches("error[totality-error]").count(), 2, "{out}");
    assert_eq!(out.matches("root=1, current=1, next=1").count(), 2, "{out}");
    assert_eq!(pairs.len(), 8, "{out}");
    for pair in &pairs {
        let (a, b) = pair.strip_suffix(')').unwrap().split_once("}, ").unwrap();
        assert_eq!(a, b.strip_suffix('}').unwrap(), "{out}");
    }
    assert!(pairs[0].starts_with("case choose("), "{out}");
    assert!(pairs[1].starts_with("case s.choose("), "{out}");
    assert!(
        pairs[2..]
            .iter()
            .all(|pair| pair.starts_with("case other(")),
        "{out}"
    );
}

#[test]
fn grouped_initializers_keep_written_locations_across_visits() {
    let pkg = TempPackage::new("pattern-source");
    pkg.write("prices.kio", "mod prices;");
    let out = run_repl(
        pkg.path(),
        &[
            "let base = ();",
            "let .(a, b) = (.() { base }, .(){ () });",
            ":refs base",
            ":normalize a",
            ":normalize b",
            ":enter prices",
            "import __scratch__ as s;",
            ":normalize s.a",
            ":leave",
            "let _group0 = ();",
            ":normalize a",
            ":normalize _group0",
            ":q",
        ],
    );
    assert!(out.contains("__scratch__:2:22  in let a, b"), "{out}");
    let closures = out
        .lines()
        .filter(|line| line.starts_with("<closure "))
        .collect::<Vec<_>>();
    assert_eq!(closures.len(), 4, "{out}");
    assert_eq!(closures[0], closures[2], "{out}");
    assert_eq!(closures[0], closures[3], "{out}");
    assert_ne!(closures[0], closures[1], "{out}");
    assert!(
        closures
            .iter()
            .all(|line| line.contains("__scratch__") && !line.contains("_group")),
        "{out}"
    );
    assert!(out.lines().any(|line| line == "()"), "{out}");
}

#[test]
fn a_broken_pattern_explains_how_to_remove_the_whole_declaration() {
    let pkg = TempPackage::new("scratch-reload-group");
    pkg.write("demo/main.kio", "mod demo/main;");
    pkg.write("tax.kio", "mod tax; pub pure fn unit() { () }");
    let mut repl = AutoReloadRepl::with_flags(pkg.path(), &[]);
    for command in [
        ":leave",
        "import tax as t;",
        "let .(a: ., b: .) = (t.unit(), ());",
        "let ok = ();",
        "pure fn uses() { b }",
        ":t b",
    ] {
        repl.send(command);
    }
    repl.wait_for("b : .", false);
    pkg.write(
        "tax.kio",
        "mod tax; pub pure fn unit() -> . & . { ((), ()) }",
    );
    for command in [":scope", ":source b", ":undef -r a", ":normalize ok"] {
        repl.send(command);
    }
    let out = repl.finish();
    assert!(
        out.contains(":undef -r a")
            && out.contains("removed a, b, uses")
            && out.contains("let .(a: ., b: .)")
            && out.lines().any(|line| line == "()"),
        "{out}"
    );
}

#[test]
fn prompt_let_accepts_either_ending_and_keeps_the_original_input() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_repl(
        dir.path(),
        &[
            "let b = ();",
            "let a = b",
            ":source a",
            "let .(first, second) = (",
            "  a, b) // test",
            ":source first",
            ":normalize second",
            "let a = unknown",
            ":normalize first",
            "let a = (); // explicit",
            ":source a",
            ":quit",
        ],
    );
    for line in [
        "let a = b",
        "let .(first, second) = (",
        "  a, b) // test",
        "let a = (); // explicit",
    ] {
        assert!(out.lines().any(|row| row == line), "{line:?} in {out}");
    }
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    assert!(
        out.contains("unknown") && !out.contains("not a name or a Kio expression"),
        "{out}"
    );
}

#[test]
fn a_pattern_binding_is_one_scratch_revision() {
    let pkg = TempPackage::new("scratch-binding-group");
    pkg.write("prices.kio", "mod prices;");
    let out = run_repl(
        pkg.path(),
        &[
            "let .(one, two) = ((), ());",
            ":scope -v",
            ":normalize (one, two)",
            ":signature one",
            ":source two",
            "let one = ();",
            "pure fn keep() { two }",
            ":undef one",
            ":normalize keep()",
            ":enter prices",
            "import __scratch__ as s;",
            ":normalize s.one",
            ":leave",
            ":undef -r one",
            ":scope -v",
            ":q",
        ],
    );
    assert!(
        out.contains("let .(one, two) = ((), ());")
            && out.contains("let one: .")
            && out.contains("let two: ."),
        "{out}"
    );
    assert!(
        out.contains("replace part of a declaration")
            && out.contains("one, two")
            && out.contains(":undef -r one"),
        "{out}"
    );
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    assert!(out.contains("removed one, two, keep"), "{out}");
    let last_scope = out.rsplit_once("scope of __scratch__:").unwrap().1;
    assert!(
        !last_scope.contains("one") && !last_scope.contains("two") && !last_scope.contains("keep"),
        "{out}"
    );
}

#[test]
fn undef_does_not_silently_retract_another_pattern_name() {
    let pkg = tempfile::tempdir().unwrap();
    let out = run_repl(
        pkg.path(),
        &[
            "let .(first, (_, last)) = ((), ((), ()));",
            ":undef first",
            ":normalize last",
            ":undef -r last",
            ":q",
        ],
    );
    assert!(
        out.contains("first, last")
            && out.contains(":undef -r first")
            && out.lines().any(|line| line == "()")
            && out.contains("removed first, last"),
        "{out}"
    );
}

#[test]
fn prompt_let_binds_a_value_instead_of_a_function() {
    let pkg = tempfile::tempdir().unwrap();
    let out = run_repl(
        pkg.path(),
        &[
            "let x = ();",
            ":normalize x",
            "pure fn sample() -> . { x }",
            ":normalize sample()",
            ":source x",
            ":source sample",
            ":signature x",
            ":scope -v",
            ":t x",
            ":undef x",
            ":q",
        ],
    );
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    assert!(
        out.contains("let x = ();")
            && out.contains("x : .")
            && out.contains(":undef -r x")
            && out.contains("{ x }")
            && out.matches("let x: .").count() == 2
            && !out.contains("fn x("),
        "{out}"
    );
}

#[test]
fn scratch_diagnostics_preserve_paths_typed_at_the_prompt_and_later_visit_aliases() {
    let pkg = TempPackage::new("scratch-diagnostic-alias");
    pkg.write("billing.kio", "mod billing;");
    pkg.write(
        "sample.kio",
        "mod sample; pub host type Cash; pub host fn price() -> Cash;",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "host type Cash;",
            "fn need(x: Cash) { () }",
            ":t .(_scratch0: .) { _scratch0.Cash.mk(()) }",
            ":enter billing",
            "import __scratch__ as s;",
            "import sample as _scratch0;",
            ":t s.need(_scratch0.price())",
            ":q",
        ],
    );
    assert!(out.contains("dotted-path `_scratch0.Cash.mk`"), "{out}");
    assert!(
        out.contains("expected `s.Cash`, found `_scratch0.Cash`"),
        "{out}"
    );
    assert!(!out.contains("__scratch__.Cash"), "{out}");
}

#[test]
fn diagnostics_show_the_type_visible_at_the_prompt_for_each_kind_of_error() {
    let pkg = TempPackage::new("scratch-type-diagnostics");
    pkg.write("billing.kio", "mod billing;");
    pkg.write(
        "sample.kio",
        "mod sample; pub host type Cash; pub host fn price() -> Cash; pub fn consume(x: Cash) { () }",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "host type Cash;",
            "host fn money() -> Cash;",
            "fn need(x: Cash) { () }",
            ":t need(1)",
            "let bad = need(1);",
            "fn wrong() { need(1) }",
            ":t .[Cash]() { money()() }",
            ":enter billing",
            "import __scratch__ as s;",
            "import sample as _scratch0;",
            ":t s.need(1)",
            ":t _scratch0.consume(1)",
            ":t s.need(.() { () })",
            ":t _scratch0.consume(.() { () })",
            ":t .() { s.money(); () }",
            ":t .() { _scratch0.price(); () }",
            ":t s.money()()",
            ":t _scratch0.price()()",
            ":q",
        ],
    );
    assert_eq!(
        out.matches("literal cannot have the expected type `Cash`")
            .count(),
        3,
        "{out}"
    );
    assert!(out.contains("but its type is `__scratch__.Cash`"), "{out}");
    for message in [
        "literal cannot have the expected type",
        "but the expected type is",
        "discarded expression has type",
        "but its type is",
    ] {
        for alias in ["s", "_scratch0"] {
            assert!(out.contains(&format!("{message} `{alias}.Cash`")), "{out}");
        }
    }
}

#[test]
fn a_generic_binder_can_hide_a_scratch_type_without_exposing_its_private_module_name() {
    let pkg = TempPackage::new("scratch-hidden-type");
    pkg.write(
        "_scratch0.kio",
        r#"mod _scratch0;
        pub host type Cash role(str);
        pub pure fn price() -> Cash { "saved" }"#,
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import _scratch0 {fn price}",
            "let saved = price();",
            "host type Cash role(str);",
            r#"pure fn money() -> Cash { "local"[Cash] }"#,
            "let d = money();",
            ":t .[Cash](x: Cash) -> Cash { d }",
            ":pure .[Cash](x: Cash) -> Cash { d }",
            ":normalize .[Cash](x: Cash) -> Cash { d }",
            "let bad = .[Cash](x: Cash) -> Cash { d };",
            "fn bad[Cash]() -> Cash { d }",
            "fn wrong() -> Cash { price() }",
            ":normalize d",
            ":q",
        ],
    );
    assert_eq!(
        out.matches("expected `Cash`, found `__scratch__.Cash`")
            .count(),
        5,
        "{out}"
    );
    assert!(
        out.contains("expected `Cash`, found `_scratch0.Cash`"),
        "{out}"
    );
    assert!(out.lines().any(|line| line == r#""local""#), "{out}");
}

#[test]
fn rejected_scratch_declarations_identify_the_original_type_provider() {
    let pkg = TempPackage::new("scratch-original-type");
    pkg.write(
        "sample.kio",
        r#"mod sample;
        pub host type Text role(str);
        pub pure fn greet() -> Text { "one" }"#,
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {fn greet}",
            "let g = greet();",
            "host type Cash role(str);",
            "pure fn require(x: Cash) -> Cash { x }",
            ":normalize require(g)",
            "let bad = require(g);",
            "pure fn bad() -> Cash { g }",
            ":normalize g",
            ":q",
        ],
    );
    assert_eq!(
        out.matches("expected `Cash`, found `sample.Text`").count(),
        3,
        "{out}"
    );
    assert!(out.lines().any(|line| line == r#""one""#), "{out}");
}

#[test]
fn scratch_mismatches_distinguish_the_implicit_provider_from_a_written_alias() {
    let pkg = TempPackage::new("scratch-type-owner");
    pkg.write(
        "sample.kio",
        r#"mod sample; pub host type Text role(str); pub pure fn greet() -> Text { "one" }"#,
    );
    pkg.write(
        "other.kio",
        r#"mod other; pub host type Text role(str); pub pure fn greet() -> Text { "other" }"#,
    );
    pkg.write("third.kio", "mod third; pub host type Text;");
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {fn greet}",
            "let g = greet();",
            "import other as sample;",
            "pure fn only(x: sample.Text) -> sample.Text { x }",
            ":normalize only(g)",
            "let wrong = only(g);",
            "pure fn wrong() -> sample.Text { g }",
            "import third {type Text as Message}",
            "host type Cash role(str);",
            "let triple = (g, g, g);",
            "pure fn take(x: Cash & Message & sample.Text) { () }",
            ":normalize take(triple)",
            "let bad = take(triple);",
            "pure fn wrong() -> Cash & Message & sample.Text { triple }",
            ":normalize g",
            ":normalize sample.greet()",
            ":q",
        ],
    );
    assert_eq!(
        out.matches("expected `other.Text`, found `sample.Text`")
            .count(),
        3,
        "{out}"
    );
    assert!(
        out.contains("expected `other.Text` because of this"),
        "{out}"
    );
    assert_eq!(
        out.matches("expected `Cash & Message & other.Text`, found `sample.Text & sample.Text & sample.Text`")
            .count(),
        3,
        "{out}"
    );
    assert!(
        out.contains("expected `Cash & Message & other.Text` because of this"),
        "{out}"
    );
    let values: Vec<_> = out.lines().filter(|line| line.starts_with('"')).collect();
    assert_eq!(values, [r#""one""#, r#""other""#], "{out}");
}

#[test]
fn scratch_mismatches_distinguish_chained_provider_aliases() {
    let pkg = TempPackage::new("scratch-owner-chain");
    for (name, value) in [("sample", "one"), ("other", "two"), ("third", "three")] {
        pkg.write(
            &format!("{name}.kio"),
            &format!(
                r#"mod {name}; pub host type Text role(str); pub pure fn greet() -> Text {{ "{value}" }}"#
            ),
        );
    }
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {fn greet}",
            "let g = greet();",
            "import other as sample;",
            "import third as other;",
            "pure fn want(x: other.Text) { () }",
            ":normalize want(g)",
            "let mismatch = want(g);",
            "pure fn bad() -> other.Text { g }",
            "pure fn by_alias() -> other.Text { sample.greet() }",
            "let pair = (g, g);",
            "pure fn take(x: sample.Text & other.Text) { () }",
            ":normalize take(pair)",
            "let failed = take(pair);",
            "pure fn wrong() -> sample.Text & other.Text { pair }",
            ":normalize g",
            ":normalize sample.greet()",
            ":normalize other.greet()",
            ":q",
        ],
    );
    assert_eq!(
        out.matches("expected `third.Text`, found `sample.Text`")
            .count(),
        3,
        "{out}"
    );
    assert!(
        out.contains("expected `other.Text`, found `sample.Text`"),
        "{out}"
    );
    assert_eq!(
        out.matches("expected `other.Text & third.Text`, found `sample.Text & sample.Text`")
            .count(),
        3,
        "{out}"
    );
    assert!(
        out.contains("expected `other.Text & third.Text` because of this"),
        "{out}"
    );
    let values: Vec<_> = out.lines().filter(|line| line.starts_with('"')).collect();
    assert_eq!(values, [r#""one""#, r#""two""#, r#""three""#], "{out}");
}

#[test]
fn inferred_scratch_signatures_keep_nominal_types_free_under_type_binders() {
    let pkg = TempPackage::new("scratch-type-binders");
    pkg.write(
        "sample.kio",
        r#"mod sample;
        pub host type Text role(str);
        pub pure fn greeting[A](_x: A) -> Text { "selected" }"#,
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {fn greeting; type Text as A}",
            "let g = greeting;",
            ":normalize g(())",
            ":reset",
            "host type A role(str);",
            r#"pure fn greet() -> A { "local" }"#,
            "pure fn keep[V](v: V) -> [A] A -> V { .[A](_x: A) -> V { v } }",
            "let g = keep(greet());",
            ":normalize g(())",
            ":sig g",
            ":t g",
            "pure fn identity[A](x: A) -> A { x }",
            "let unchanged = identity;",
            ":sig unchanged",
            ":q",
        ],
    );
    let values: Vec<_> = out.lines().filter(|line| line.starts_with('"')).collect();
    assert_eq!(values, [r#""selected""#, r#""local""#], "{out}");
    assert!(out.contains("let unchanged: [A] A -> A"), "{out}");
    assert!(!out.contains("let g: [A] A -> A"), "{out}");
    assert!(!out.contains("g : [A] A -> A"), "{out}");
}

#[test]
fn scratch_inference_preserves_the_provider_without_importing_its_names() {
    let pkg = TempPackage::new("scratch-inferred-identity");
    pkg.write(
        "sample.kio",
        r#"mod sample;
        pub host type Text role(str);
        pub pure fn greet() -> Text { "one" }"#,
    );
    pkg.write(
        "other.kio",
        r#"mod other;
        pub host type Text role(str);
        pub pure fn greet() -> Text { "other" }"#,
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {fn greet}",
            ":normalize greet()",
            ":normalize .() { let local = greet(); local }()",
            "let g = greet();",
            ":normalize g",
            "let pair = (g, greet());",
            ":normalize pair",
            ":scope",
            ":normalize sample.greet()",
            "import other as sample;",
            ":normalize sample.greet()",
            ":normalize g",
            ":refs greet",
            ":enter sample",
            "import __scratch__ as s;",
            ":normalize s.g",
            ":leave",
            ":normalize g",
            ":q",
        ],
    );
    let values: Vec<_> = out.lines().filter(|line| line.starts_with('"')).collect();
    assert_eq!(
        values,
        [
            r#""one""#,
            r#""one""#,
            r#""one""#,
            r#""other""#,
            r#""one""#,
            r#""one""#,
            r#""one""#
        ],
        "{out}"
    );
    for expected in [
        r#"__pair__("one", "one")"#,
        "from sample: greet (REPL)",
        "unbound name `sample`",
        "__scratch__:3:9  in let g",
        "__scratch__:4:16  in let pair",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert!(!out.contains("module aliases:"), "{out}");
}

#[test]
fn inferred_scratch_value_can_have_a_type_from_a_transitive_import() {
    let pkg = TempPackage::new("scratch-transitive-type");
    pkg.write(
        "nested/sample.kio",
        r#"mod nested/sample;
        pub host type Text role(str);
        pub pure fn greet() -> Text { "one" }"#,
    );
    pkg.write(
        "passing.kio",
        "mod passing;
        import nested/sample as s;
        pub pure fn greeting() -> s.Text { s.greet() }",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import passing as p;",
            ":normalize p.greeting()",
            "let u = p.greeting();",
            ":normalize u",
            ":scope",
            ":q",
        ],
    );
    assert_eq!(
        out.lines().filter(|line| *line == r#""one""#).count(),
        2,
        "{out}"
    );
    assert_eq!(out.matches(" -> ").count(), 1, "{out}");
    assert!(out.contains("p -> passing (REPL)"), "{out}");
}

#[test]
fn prompt_let_types_and_selectors_use_the_visible_scratch_name() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_repl(
        dir.path(),
        &[
            "host type Price role(str);",
            r#"pure fn quote() -> Price { "four" }"#,
            "let price = quote();",
            ":t quote()",
            ":t price",
            ":which quote",
            ":source __scratch__.quote",
            ":signature __scratch__.price",
            ":t __scratch__.price",
            ":ls _scratch0",
            ":refs __scratch__.quote",
            ":q",
        ],
    );
    for expected in [
        "quote() : Price",
        "price : Price",
        "__scratch__.price : Price",
        "no regular module `_scratch0`",
        "__scratch__.quote",
        r#"{ "four" }"#,
        "let price: Price",
        "in let price",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert_eq!(out.matches("_scratch0").count(), 1, "{out}");
}

#[test]
fn scratch_errors_show_prompt_text_and_keep_foreign_labels_in_their_files() {
    let pkg = TempPackage::new("scratch-error-positions");
    pkg.write(
        "sample.kio",
        r#"mod sample;
pub host type Text role(str);
pub pure fn greet() -> Text { "one" }"#,
    );
    pkg.write(
        "foreign.kio",
        "mod foreign;\npub host type Coin role(str);\npub pure fn check(v: Coin) -> Coin { v }",
    );
    let out = run_repl(
        pkg.path(),
        &[
            "import sample {fn greet}",
            "let g = greet();",
            "host type Cash role(str);",
            "pure fn bad() -> Cash { g }",
            "pure fn answer() { () }",
            "let later = answer();",
            "pure fn answer() -> Cash { g }",
            ":normalize later",
            "pure fn first() { () }",
            "let suffix = g;",
            "pure fn first() -> Cash { let _ = suffix; g }",
            ":normalize first()",
            ":reset",
            "import sample {fn greet}",
            "import foreign {type Coin; fn check}",
            "let g = greet();",
            "pure fn bad() -> Coin { check(g) }",
            ":normalize g",
            ":q",
        ],
    );
    for expected in [
        "__scratch__:4:25: error[type-error]",
        "4 | pure fn bad() -> Cash { g }",
        "__scratch__:4:28: error[type-error]",
        "4 | pure fn answer() -> Cash { g }",
        "__scratch__:6:43: error[type-error]",
        "6 | pure fn first() -> Cash { let _ = suffix; g }",
        "expected `Cash` because of this",
        "__scratch__:4:31: error[type-error]",
        "4 | pure fn bad() -> Coin { check(g) }",
        "foreign.kio:3:22",
        "3 | pub pure fn check(v: Coin) -> Coin { v }",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert!(!out.contains("_scratch0.kio"), "{out}");
    assert!(!out.contains("g()"), "{out}");
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    assert!(out.lines().any(|line| line == r#""one""#), "{out}");
}

#[test]
fn prompt_references_point_into_the_input_even_after_ordering_and_implicit_reads() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("billing.kio"),
        "mod billing; pub pure fn foo() -> . { () }",
    )
    .unwrap();
    let out = run_repl(
        dir.path(),
        &[
            "import billing as b;",
            "let x = b.foo();",
            "let y = x;",
            "pure fn pair() -> . { let unused = x; y }",
            ":refs x",
            ":refs y",
            ":refs b.foo",
            "let z = b.foo();",
            "let x = z;",
            ":refs z",
            ":q",
        ],
    );
    let positions = out
        .lines()
        .filter_map(|line| line.trim().strip_prefix("__scratch__:"))
        .collect::<Vec<_>>();
    assert_eq!(
        positions,
        [
            "2:5  in let x",
            "3:9  in let y",
            "4:36  in fn pair",
            "3:5  in let y",
            "4:39  in fn pair",
            "2:11  in let x",
            "2:9  in let x",
            "5:5  in let z",
        ],
        "{out}"
    );
}

#[test]
fn prompt_let_rechecks_callers_and_respects_shadowing() {
    let pkg = tempfile::tempdir().unwrap();
    std::fs::write(
        pkg.path().join("billing.kio"),
        r#"mod billing;
        pub host type Money role(str);
        pub pure fn euro() -> Money { "EUR" }
        pub pure fn dollar() -> Money { "USD" }
    "#,
    )
    .unwrap();
    let out = run_repl(
        pkg.path(),
        &[
            "import billing as b;",
            "let coin = b.euro();",
            "pure fn price() -> b.Money { coin }",
            "pure fn local(coin: .) -> . { coin }",
            ":normalize price()",
            "let coin = b.dollar();",
            ":normalize price()",
            ":normalize local(())",
            ":q",
        ],
    );
    let (before, after) = out.split_once("USD").unwrap_or_else(|| panic!("{out}"));
    assert!(
        before.contains("EUR") && after.lines().any(|line| line == "()"),
        "{out}"
    );
    assert!(!out.contains("error"), "{out}");
}

#[test]
fn repl_empty_scratch_handles_expressions_without_a_module_or_package() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_repl(
        dir.path(),
        &[
            ":normalize ()",
            "pure fn example() -> . { () }",
            ":normalize example()",
            ":quit",
        ],
    );
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    assert!(!out.contains("_scratch0"), "{out}");
}

#[test]
fn repl_normalizes_around_opaque_host_results() {
    let pkg = TempPackage::new("opaque-repl");
    pkg.write(
        "example.kio",
        "mod example;\nhost fn consume(x: .) -> .;\npure fn id[T](x: T) -> T { x }\n\
         fn opaque() -> . { consume(id[.](())) }\n",
    );
    let output = run_repl(
        pkg.path(),
        &[
            ":enter example",
            ":t consume(id[.](()))",
            ":pure consume(id[.](()))",
            ":normalize consume(id[.](()))",
            ":normalize opaque()",
            ":normalize id[.](consume(()))",
            ":normalize (consume(()), consume(()))",
            ":quit",
        ],
    );
    let lines: Vec<_> = output.lines().collect();
    let answers = [
        "consume(id[.](())) : .",
        "impure",
        "consume(())",
        "consume(())",
        "consume(())",
        "__pair__(consume(()), consume(()))",
    ];
    assert!(
        lines.windows(answers.len()).any(|w| w == answers),
        "{output}"
    );
}

#[test]
fn repl_reload_failure_keeps_queries_together_until_recovery() {
    reload_failure_and_recovery(&[]);
}

#[cfg(any(unix, windows))]
#[test]
fn shared_reload_failure_keeps_queries_together_until_recovery() {
    reload_failure_and_recovery(&["--linger=30s"]);
}

fn reload_failure_and_recovery(flags: &[&str]) {
    let pkg = TempPackage::new("reload-snapshots");
    let main = "mod demo/main; import rates as r; pure fn invoice() -> r.String { r.currency() }";
    let rates = r#"mod rates; pub host type String role(str);
pub pure fn currency() -> String { "USD" }
pub pure fn probe() -> . { () }"#;
    pkg.write("demo/main.kio", main);
    pkg.write("rates.kio", rates);
    let mut repl = AutoReloadRepl::with_flags(pkg.path(), flags);

    // Break the importer first. No intermediate save can publish EUR.
    let path = pkg.path().join("demo/main.kio");
    rewrite_with_distinct_mtime(&path, &main.replace("r.currency()", "missing()"));
    repl.wait_for("reload failed", true);
    rewrite_with_distinct_mtime(
        &pkg.path().join("rates.kio"),
        &rates.replace("USD", "EUR").replace(
            "pure fn probe() -> . { () }",
            "fn probe() -> String { currency() }",
        ),
    );
    repl.send(":enter demo/main");
    repl.wait_for("load aborted", false);
    let inspect = |repl: &mut AutoReloadRepl| {
        for query in [
            ":source rates.currency",
            ":normalize invoice()",
            ":t r.probe()",
            ":pure r.probe()",
        ] {
            repl.send(query);
        }
    };
    inspect(&mut repl);
    repl.send(":refs rates.currency");
    repl.wait_for("in fn invoice", false);
    rewrite_with_distinct_mtime(&path, main);
    repl.wait_for("reloaded ", true);
    inspect(&mut repl);
    let output = repl.finish();
    let answers: Vec<_> = output
        .lines()
        .filter(|line| {
            line.starts_with("pub pure fn currency")
                || line.starts_with('"')
                || line.starts_with("r.probe() : ")
                || matches!(*line, "pure" | "impure")
        })
        .collect();
    assert_eq!(
        answers,
        [
            "pub pure fn currency() -> String { \"USD\" }",
            "\"USD\"",
            "r.probe() : .",
            "pure",
            "pub pure fn currency() -> String { \"EUR\" }",
            "\"EUR\"",
            "r.probe() : rates.String",
            "impure",
        ],
        "{output}"
    );
}

#[test]
fn scratch_operators_survive_repair_of_an_unavailable_import() {
    for flags in [&[][..], &["--linger=2s"][..]] {
        let pkg = TempPackage::new("operator-repair");
        pkg.write("demo/main.kio", "mod demo/main;");
        let original = "mod sample; pub pure fn fetch() { () }";
        pkg.write("sample.kio", original);
        let mut repl = AutoReloadRepl::with_flags(pkg.path(), flags);
        for command in [
            ":leave",
            "import sample {fn fetch}",
            "pure fn first(x: ., _y: .) { x }",
            "op _ + _ { impl first }",
            "pure fn read() { fetch() + () }",
            "let copy = read() + ();",
            ":t copy",
            ":which first",
        ] {
            repl.send(command);
        }
        repl.wait_for("__scratch__.first", false);
        let before = repl.output();
        assert!(before.contains("copy : ."), "{before}");
        pkg.write("sample.kio", "mod sample; pub pure fn changed() { () }");
        for command in [
            ":scope",
            ":source read",
            "pure fn extra() { () + () }",
            ":t extra()",
            ":enter sample",
            ":t changed()",
        ] {
            repl.send(command);
        }
        repl.wait_for("changed() : .", false);
        let suspended = repl.output();
        for expected in [
            "unavailable in scratch: import sample {fn fetch}, read, copy",
            "fetch() + ()",
            "extra() : .",
        ] {
            assert!(suspended.contains(expected), "{suspended}");
        }
        pkg.write("sample.kio", original);
        repl.send(":leave");
        repl.send(":normalize copy");
        repl.send(":normalize extra()");
        let out = repl.finish();
        assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
    }
}

#[test]
fn prompt_let_reload_keeps_unrelated_uses_and_restores_callers() {
    for flags in [&[][..], &["--linger=2s"][..]] {
        let pkg = TempPackage::new("scratch-repair");
        pkg.write("demo/main.kio", "mod demo/main;");
        let original = "mod tax; pub pure fn check() -> . { () }";
        pkg.write("tax.kio", original);
        let mut repl = AutoReloadRepl::with_flags(pkg.path(), flags);
        for command in [
            ":leave",
            "import tax as t;",
            "pure fn receipt() -> . { t.check() }",
            "let copy = receipt();",
            "pure fn independent() -> . { () }",
            ":t copy",
        ] {
            repl.send(command);
        }
        repl.wait_for("copy : .", false);
        pkg.write("tax.kio", "mod tax; pub pure fn rate() -> . { () }");
        for command in [
            ":t independent()",
            ":scope",
            ":source receipt",
            ":t t.rate()",
            "pure fn extra() -> . { independent() }",
            ":t extra()",
        ] {
            repl.send(command);
        }
        repl.wait_for("extra() : .", false);
        let partial = repl.output();
        for needle in [
            "unavailable in scratch: receipt, copy",
            "t.check()",
            "independent() : .",
            "t.rate() : .",
            ":undef receipt",
        ] {
            assert!(partial.contains(needle), "{partial}");
        }
        pkg.write("tax.kio", original);
        repl.send(":normalize copy");
        let output = repl.finish();
        assert!(output.lines().any(|l| l == "()"), "{output}");
        assert!(!output.contains("_scratch0"), "{output}");
    }
}

#[test]
fn literal_aliases_keep_their_module_and_recheck_their_users() {
    let pkg = TempPackage::new("literal_aliases");
    pkg.write("billing.kio", "mod billing; host type Num role(i32);");
    let out = run_repl(
        pkg.path(),
        &[
            "lit fee = 10;",
            ":enter billing",
            "lit fee = 3;",
            ":type fee",
            ":type fee[Num]",
            "fn cost() -> Num { fee[Num] }",
            ":refs fee",
            ":undef fee",
            "lit fee = 4;",
            ":normalize cost()",
            ":leave",
            ":source fee",
            ":enter billing",
            ":source fee",
            ":undef -r fee",
            ":scope",
            ":quit",
        ],
    );
    for expected in [
        "fee[Type]",
        "fee[Num] : Num",
        "in fn cost",
        "cost still depends",
        "4[Num]",
        "lit fee = 10;",
        "lit fee = 4;",
        "removed fee, cost",
    ] {
        assert!(out.contains(expected), "{expected}: {out}");
    }
    assert!(
        !out.split_once("removed fee, cost")
            .unwrap()
            .1
            .contains("fee"),
        "{out}"
    );
}

#[test]
fn inspection_imports_are_separate_from_saved_and_scratch_modules() {
    let pkg = TempPackage::new("visit");
    let original = r#"mod billing;
        pub host type Money role(str);
        pub pure fn amount() -> Money { "USD" }
        pure fn private(x: Money) -> Money { x }
    "#;
    pkg.write("billing.kio", original);
    pkg.write("other.kio", "mod other; pub pure fn sample() -> . { () }");
    let out = run_repl(
        pkg.path(),
        &[
            "import billing as b;",
            "let sample = b.amount();",
            "pure fn get() -> b.Money { sample }",
            ":enter billing",
            "import __scratch__ as s;",
            ":scope",
            ":ls s",
            ":normalize private(s.sample)",
            ":normalize private(s.get())",
            "import other as o;",
            ":normalize o.sample()",
            ":source private",
            ":leave",
            ":scope",
            ":normalize get()",
            ":quit",
        ],
    );
    let (visit, after) = out
        .split_once("back in scratch")
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        visit.contains("s -> __scratch__ (REPL)")
            && visit.contains("let sample")
            && visit.contains("pure fn private")
            && visit.lines().any(|l| l == "()"),
        "{out}"
    );
    assert_eq!(
        visit.lines().filter(|line| *line == r#""USD""#).count(),
        2,
        "{out}"
    );
    assert!(
        after.contains("USD") && !after.contains("other") && !after.contains("s ->"),
        "{out}"
    );
    assert_eq!(
        std::fs::read_to_string(pkg.path().join("billing.kio")).unwrap(),
        original
    );
}

#[test]
fn inspection_import_collision_does_not_hold_back_a_reload() {
    let pkg = TempPackage::new("visit-alias");
    pkg.write("demo/main.kio", "mod demo/main;");
    pkg.write("tax.kio", "mod tax; pub pure fn amount() -> . { () }");
    let mut repl = AutoReloadRepl::start(pkg.path());
    for line in [
        ":leave",
        "let sample = ();",
        ":enter demo/main",
        "import __scratch__ as s;",
        ":t s.sample",
    ] {
        repl.send(line);
    }
    repl.wait_for("s.sample : .", false);
    pkg.write("demo/main.kio", "mod demo/main; import tax as s;");
    for line in [
        ":scope",
        "import __scratch__ as s;",
        ":normalize s_.sample",
        ":normalize s.amount()",
    ] {
        repl.send(line);
    }
    let out = repl.finish();
    for expected in [
        "renamed REPL import",
        "s_ -> __scratch__ (REPL)",
        "s -> tax (file)",
        "already in scope",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 2, "{out}");
}

#[test]
fn reload_alias_reserves_unaffected_prompt_imports() {
    let pkg = TempPackage::new("reserve-alias");
    pkg.write("demo/main.kio", "mod demo/main;");
    pkg.write("tax.kio", "mod tax; pub pure fn amount() -> . { () }");
    pkg.write("rates.kio", "mod rates; pub pure fn today() -> . { () }");
    let mut repl = AutoReloadRepl::start(pkg.path());
    for line in [
        ":leave",
        "let sample = ();",
        ":enter demo/main",
        "import __scratch__ as s;",
        "import rates as s_;",
        ":t s_.today()",
    ] {
        repl.send(line);
    }
    repl.wait_for("s_.today() : .", false);
    pkg.write("demo/main.kio", "mod demo/main; import tax as s;");
    for line in [
        ":scope",
        ":normalize s__.sample",
        ":normalize s_.today()",
        ":normalize s.amount()",
    ] {
        repl.send(line);
    }
    let out = repl.finish();
    for expected in [
        "s__ -> __scratch__ (REPL)",
        "s_ -> rates (REPL)",
        "s -> tax (file)",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert_eq!(out.matches("renamed REPL import").count(), 1, "{out}");
    assert_eq!(out.lines().filter(|line| *line == "()").count(), 3, "{out}");
}

#[test]
fn next_command_observes_package_membership_and_bytes() {
    reload_inventory(&[]);
}

#[cfg(any(unix, windows))]
#[test]
fn shared_next_command_observes_package_membership_and_bytes() {
    reload_inventory(&["--linger=30s"]);
}

fn reload_inventory(flags: &[&str]) {
    let pkg = TempPackage::new("reload-inventory");
    let source = r#"mod demo/main; host type String role(str);
pure fn currency() -> String { "USD" }"#;
    pkg.write("demo/main.kio", source);
    let mut repl = AutoReloadRepl::with_flags(pkg.path(), flags);
    repl.send(":norm currency()");
    repl.wait_for("\"USD\"", false);

    // Submit exactly one command after each save. A later notification
    // cannot make up for giving a stale answer to that command.
    let path = pkg.path().join("demo/main.kio");
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    pkg.write("demo/main.kio", &source.replace("USD", "EUR"));
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), stamp);
    repl.send(":norm currency()");
    repl.wait_for("\"EUR\"", false);

    pkg.write("demo/tax.kio", "mod demo/tax; fn invalid(");
    repl.send(":norm currency()");
    repl.wait_for("reload failed", false);
    pkg.write("demo/tax.kio", "mod demo/tax; pub fn tax() -> . { () }");
    repl.send(":mods");
    repl.wait_for("reloaded demo/tax", false);
    fs::remove_file(pkg.path().join("demo/tax.kio")).unwrap();
    repl.send(":norm currency()");
    let output = repl.finish();
    assert_eq!(output.matches("reloaded demo/tax").count(), 2, "{output}");
    assert_eq!(output.matches("\"USD\"").count(), 1, "{output}");
    assert_eq!(output.matches("\"EUR\"").count(), 3, "{output}");
}

#[test]
fn repl_auto_reload_picks_up_a_file_edit() {
    let pkg = minimal_package("autoreload");
    let mut repl = AutoReloadRepl::start(pkg.path());

    // Edit the file on disk — add a second function.
    rewrite_with_distinct_mtime(
        &pkg.path().join("src/demo/main.kio"),
        "mod demo/main;\n\n\
         /// The package entry point.\n\
         pub fn run() -> . { () }\n\
         pub fn added() -> . { () }\n",
    );

    repl.wait_for("reloaded demo/main", true);
    repl.send(":ls demo/main");
    repl.wait_for("added", false);
    let combined = repl.finish();
    assert!(
        combined.contains("demo/main:"),
        "`:ls` should have produced output, got:\n{combined}"
    );
    assert!(combined.contains("added"), "got:\n{combined}");
}

#[test]
fn repl_auto_reload_skips_content_unchanged_overwrite() {
    let pkg = minimal_package("noopreload");
    pkg.write("src/demo/barrier.kio", "mod demo/barrier;\n");
    let main_path = pkg.path().join("src/demo/main.kio");
    let main_contents = fs::read_to_string(&main_path).expect("read main.kio");
    let mut repl = AutoReloadRepl::start(pkg.path());
    rewrite_with_distinct_mtime(&main_path, &main_contents);
    // A change in the second file proves the prompt examined the new snapshot.
    rewrite_with_distinct_mtime(
        &pkg.path().join("src/demo/barrier.kio"),
        "mod demo/barrier;\npub fn added() -> . { () }\n",
    );
    repl.wait_for("reloaded demo/barrier", true);
    let combined = repl.finish();
    assert!(
        combined.contains("* demo/main"),
        "`:mods` should have produced output, got:\n{combined}"
    );
    let reloaded: Vec<_> = combined
        .lines()
        .filter(|line| line.starts_with("reloaded "))
        .collect();
    assert!(
        !reloaded.is_empty() && reloaded.iter().all(|line| *line == "reloaded demo/barrier"),
        "only the changed module should reload, got:\n{combined}"
    );
}

#[test]
fn repl_auto_reload_fires_on_content_change() {
    // The notice names the changed module even with other modules loaded.
    let pkg = minimal_package("contentchange");
    let mut repl = AutoReloadRepl::start(pkg.path());

    // A genuine content change — body added.
    rewrite_with_distinct_mtime(
        &pkg.path().join("src/demo/main.kio"),
        "mod demo/main;\n\n\
         /// The package entry point.\n\
         pub fn run() -> . { () }\n\
         pub fn added() -> . { () }\n",
    );

    repl.wait_for("reloaded demo/main", true);
    let combined = repl.finish();
    assert!(combined.contains("reloaded demo/main"), "got:\n{combined}");
}

fn rewrite_with_distinct_mtime(path: &Path, content: &str) {
    let previous = fs::metadata(path).unwrap().modified().unwrap();
    fs::write(path, content).expect("rewrite source");
    // Also exercise changes and identical rewrites with a different timestamp.
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(previous + Duration::from_secs(2))
        .expect("set distinct source mtime");
    assert_ne!(fs::metadata(path).unwrap().modified().unwrap(), previous);
}

#[cfg(any(unix, windows))]
#[test]
fn sharing_saved_sources_keeps_each_prompts_current_module_private() {
    let pkg = minimal_package("prompt-isolation");
    pkg.write("src/other.kio", "mod other; pub fn other() -> . { () }");
    let start = || AutoReloadRepl::with_flags(pkg.path(), &["--linger=30s"]);
    let mut first = start();
    let mut second = start();
    first.send(":enter other");
    first.wait_for("entered other", false);
    second.send(":mods");
    second.wait_for("* demo/main", false);
    first.send(":mods");
    first.wait_for("* other", false);
    let output = second.finish();
    assert!(!output.contains("* other"), "{output}");
    first.finish();
}

struct AutoReloadRepl {
    child: Child,
    stdin: Option<ChildStdin>,
    capture: TempPackage,
    module_queries: usize,
}

impl AutoReloadRepl {
    fn start(package: &Path) -> Self {
        Self::with_flags(package, &[])
    }

    fn with_flags(package: &Path, flags: &[&str]) -> Self {
        let capture = TempPackage::new("auto-reload-output");
        // Regular files avoid pipe backpressure and make every output read
        // finite, including failure capture when the child never exits.
        let mut child = Command::new(test_binary!("kio"))
            .arg("repl")
            .args(flags)
            .current_dir(package)
            .env("TERM", "dumb")
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(fs::File::create(capture.path().join("stdout")).unwrap())
            .stderr(fs::File::create(capture.path().join("stderr")).unwrap())
            .spawn()
            .expect("spawn kio repl");
        let stdin = child.stdin.take();
        let mut repl = Self {
            child,
            stdin,
            capture,
            module_queries: 0,
        };
        repl.send(":enter demo/main");
        repl.wait_for("entered demo/main", false);
        repl
    }

    fn send(&mut self, command: &str) {
        writeln!(self.stdin.as_mut().expect("open stdin"), "{command}")
            .expect("write REPL command");
    }

    fn output(&self) -> String {
        let read = |name| {
            let mut bytes = Vec::new();
            fs::File::open(self.capture.path().join(name))
                .unwrap()
                .take(1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .unwrap();
            assert!(bytes.len() <= 1024 * 1024, "REPL output exceeds 1 MiB");
            String::from_utf8_lossy(&bytes).into_owned()
        };
        format!("{}\n{}", read("stdout"), read("stderr"))
    }

    fn wait_for(&mut self, expected: &str, poll_modules: bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let output = self.output();
            if output.contains(expected) {
                return;
            }
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "REPL exited before {expected:?}:\n{output}"
            );
            assert!(
                Instant::now() < deadline,
                "REPL did not produce {expected:?}:\n{output}"
            );
            // Keep at most one polling command outstanding: a stuck child
            // must not fill stdin and block the test before its deadline.
            if poll_modules
                && output.lines().filter(|line| *line == "* demo/main").count()
                    == self.module_queries
            {
                self.send(":mods");
                self.module_queries += 1;
            }
            // Backoff between observable-state checks, never proof of readiness.
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn finish(mut self) -> String {
        self.send(":quit");
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait().expect("poll REPL exit") {
                let output = self.output();
                assert!(status.success(), "REPL failed: {status}\n{output}");
                return output;
            }
            assert!(
                Instant::now() < deadline,
                "REPL did not exit:\n{}",
                self.output()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for AutoReloadRepl {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
