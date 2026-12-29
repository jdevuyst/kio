//! Run native checks against an independent Git index and working tree.
#[path = "checks/clean.rs"]
mod clean;
mod support;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

const BUDGET: &str = "repo-lint/agent-instruction-budget";
const BUCKETS: &str = "repo-lint/golden-bucket-exit";
const SKILLS: &str = "repo-lint/skill-frontmatter";

struct Project(PathBuf);

impl Project {
    fn shared_pocs(&self) {
        self.put(
            "test-data/meta/poc.tsv",
            "macro-library\tlib\ndynamic-loader\tinterpreter\n",
        );
    }

    fn comparison_index(&self, law: &str) {
        self.put(
            "test-data/meta/goldens.toml",
            &format!("loader-smoke = ['a']\ncache-isolation = 'b'\nrust-output = ['c']\ncompare-kio-prime = ['{law}']\n"),
        );
    }

    fn baseline_index(&self) {
        let table = "test-data/meta/baseline-witnesses.tsv";
        let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let contents = fs::read_to_string(checkout.join(table)).unwrap();
        self.put(table, &contents);
    }

    #[cfg(unix)]
    fn distribution(&self) {
        self.put(
            "kio-rs/Cargo.toml",
            "[package]\nname = \"kio-lang\"\nversion = \"1.0.0\"\n",
        );
        self.put(
            "kio-rs/dist/Cargo.toml",
            r#"[package]
name = "kio"
version = "1.0.0"

[dependencies]
kio-lang = { path = "..", default-features = false, features = ["surface", "cli"] }
"#,
        );
        for name in [
            "Cargo.lock",
            "dist/Cargo.lock",
            "build.rs",
            "dist/build.rs",
            "manual_build.rs",
            "manual_pack.rs",
            "src/lib.rs",
        ] {
            self.put(&format!("kio-rs/{name}"), "");
        }
        self.put(
            "kio-rs/fixture-cargo.sh",
            include_str!("support/fixture-cargo.sh"),
        );
    }

    fn compiler_probe(&self) -> PathBuf {
        let path = self
            .0
            .join(format!("compiler-probe{}", std::env::consts::EXE_SUFFIX));
        let output = self
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["exec", "--"])
            .arg(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg("--edition=2024")
            .arg(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/support/compiler_probe.rs"),
            )
            .arg("-o")
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        path
    }

    fn new() -> Self {
        let path = support::directory("kio CI project");
        let project = Self(path);
        project.git(&["init", "-q"]);
        project
    }

    fn machine(&self) -> PathBuf {
        let mut entries = fs::read_dir(self.0.join("scratchpad/ci")).unwrap();
        let dir = entries.next().unwrap().unwrap().path();
        assert!(entries.next().is_none(), "unexpected second machine");
        dir
    }

    fn command(&self, exe: &str) -> Command {
        let mut c = Command::new(exe);
        c.current_dir(&self.0);
        // Each synthetic project has its own Git directory and scheduler.
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("KIO_") {
                c.env_remove(key);
            }
        }
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_PREFIX",
        ] {
            c.env_remove(key);
        }
        c.env("GIT_CEILING_DIRECTORIES", self.0.parent().unwrap())
            .env("GIT_CONFIG_GLOBAL", self.0.join("no-global-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        c
    }
    fn git(&self, args: &[&str]) {
        let status = self.command("git").args(args).status().unwrap();
        assert!(status.success());
    }
    fn put(&self, path: &str, text: &str) {
        if path.starts_with("test-data/goldens/")
            && !self.0.join("test-data/goldens").exists()
            && !self.0.join("test-data/meta/goldens.toml").exists()
        {
            self.put(
                "test-data/meta/goldens.toml",
                "loader-smoke = ['a']\ncache-isolation = 'b'\nrust-output = ['c']\ncompare-kio-prime = []\n",
            );
        }
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn test(&self, args: &[&str], code: i32) -> String {
        self.invoke("test", args, code)
    }
    fn invoke(&self, command: &str, args: &[&str], code: i32) -> String {
        let Output {
            status,
            stdout,
            stderr,
        } = self
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .arg(command)
            .args(args)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(status.code(), Some(code), "{text}");
        text
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn watch_builds_restarts_after_edits_and_exits_on_crate_removal() {
    use std::{
        env,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    let p = Project::new();
    p.put("kio-rs/Cargo.toml", "fixture");
    p.put("kio-rs/src/nested/file.rs", "original");
    let cargo = p.0.join(format!("cargo{}", env::consts::EXE_SUFFIX));
    fs::rename(p.compiler_probe(), &cargo).unwrap();
    let mut paths = vec![p.0.clone()];
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap()));
    let path = env::join_paths(paths).unwrap();
    let watcher = || {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.current_dir(p.0.join("kio-rs"))
            .env("PATH", &path)
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .env("KIO_CI_SERIALIZE_CARGO", "1")
            .arg("watch-builds");
        cmd
    };
    for args in [
        &["--poll=0"][..],
        &["--debounce=-1"],
        &["--worker"],
        &["--once", "--once"],
    ] {
        let out = watcher().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
    }
    let once = watcher()
        .env("WATCH_PROBE", "once")
        .arg("--once")
        .output()
        .unwrap();
    assert_eq!(once.status.code(), Some(17), "{once:?}");
    // The first build edits a nested input while still holding its permit.
    // The next one removes the crate manifest while in flight.
    let mut child = watcher()
        .env("WATCH_PROBE", "edit")
        .args(["--poll=1", "--debounce=0"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("watcher never stopped");
        }
        thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(p.0.join("kio-rs/builds")).unwrap(),
        "original\nchanged\n"
    );
    let log = String::from_utf8(out.stderr).unwrap();
    assert_eq!(log.matches("cancelled stale build").count(), 2, "{log}");
    assert!(!p.0.join("kio-rs/undrained").exists());
}

#[test]
fn proof_preview_checks_platform_without_building_compilers() {
    let p = Project::new();
    let args = ["preview", "verify-proofs"];
    if cfg!(unix) {
        assert!(p.test(&args, 0).contains("verify-proofs"));
    } else {
        assert!(p.test(&args, 2).contains("verify-proofs requires unix"));
    }
}

#[test]
fn baseline_probes_are_confined_to_the_declared_host_program() {
    let project = Project::new();
    let absent = project.test(&["list", "baseline"], 2);
    assert!(absent.contains("baseline-witnesses.tsv"), "{absent}");
    project.baseline_index();
    let list = project.test(&["list", "baseline"], 0);
    assert!(list.contains("baseline/js/es2020"));
    let check = "baseline/js/es2020";
    let missing = project.test(&["preview", check], 2);
    assert!(missing.contains("HOST_INTERFACE"), "{missing}");
    let table = "test-data/meta/baseline-witnesses.tsv";
    let current = fs::read_to_string(project.0.join(table)).unwrap();
    let changed = current
        .lines()
        .map(|line| {
            if line.starts_with("js es2020 ") {
                "js es2020 relocated es2020"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    project.put(table, &changed);
    let dir = "test-data/emissions/js/relocated";
    project.put(&format!("{dir}/HOST_INTERFACE"), "");
    project.put(&format!("{dir}/run.sh"), "exit 96");
    let both = project.test(&["preview", check], 0);
    assert!(
        both.contains("node14")
            && both.contains("development")
            && both.contains("emissions/js/relocated"),
        "{both}"
    );
    let upper = project.test(&["preview", "baseline/js/es2020/upper"], 0);
    assert!(
        !upper.contains("node14") && upper.contains("development"),
        "{upper}"
    );
    for args in [
        vec!["preview", "baseline/js/es2020/unknown"],
        vec!["preview", "baseline/js/es2009"],
        vec!["preview", check, "contrib"],
        vec!["preview", check, "--impls=python"],
        vec!["preview", check, "--profile=linux-ci"],
    ] {
        project.test(&args, 2);
    }
}

#[test]
fn test_help_precedes_platform_and_tool_selection() {
    let project = Project::new();
    let help = project.test(&["--help"], 0);
    assert!(help.contains("--all-impls") && help.contains("--all-cases"));
    assert!(
        help.lines()
            .any(|line| line.contains("--jobs=N") && line.contains("this run"))
    );
    assert!(
        help.lines()
            .any(|line| line.contains("--scheduler-compiler-jobs=N")
                && line.contains("across worktrees"))
    );
    for command in ["run", "preview"] {
        for flag in ["-h", "--help"] {
            assert_eq!(project.test(&[command, flag], 0), help);
        }
    }
}

#[test]
fn inventory_and_preview_do_not_execute_a_check_or_claim_an_entire_gate() {
    let p = Project::new();
    let list = p.test(&["list", "repo-lint"], 0);
    for path in [
        BUDGET,
        BUCKETS,
        "repo-lint/audit-agents-md-headings-selftest",
        "repo-lint/free-disk-space-preflight-selftest",
        "repo-lint/golden-reference-deps",
        "repo-lint/backend-api-stability",
        "repo-lint/blog-lint",
        "repo-lint/dep-materialization",
        "repo-lint/handbook-inventory",
        "repo-lint/emissions-corpus",
        "repo-lint/devcontainer-code-cli-selftest",
        "repo-lint/dyn-load-host-surface",
        "repo-lint/dyn-load-prime-coverage",
        "repo-lint/markdown-lint",
        "repo-lint/kio-gen-coverage-isolation-selftest",
        "repo-lint/mutation-shard-selftest",
        "repo-lint/github-lint",
        "repo-lint/sh-lint",
        SKILLS,
        "repo-lint/license-check",
        "repo-lint/version-check",
    ] {
        assert_eq!(list.matches(path).count(), 1);
    }
    let plan = p.test(&["preview", SKILLS, BUCKETS], 0);
    assert!(!plan.contains(BUDGET));
    for path in [SKILLS, BUCKETS] {
        assert_eq!(plan.matches(path).count(), 1);
    }
    for args in [
        vec!["run", "unknown"],
        vec!["run", SKILLS, "--bogus"],
        vec!["preview", BUCKETS, BUCKETS],
    ] {
        assert!(!p.test(&args, 2).contains("no skill files"));
    }
}

#[test]
fn history_is_local_optional_and_cannot_hide_failures() {
    let p = Project::new();
    let ci = p.0.join("scratchpad/ci");
    p.test(&["preview", BUDGET], 0);
    p.test(&["preview", BUDGET, "--no-history"], 2);
    p.test(&["run", BUDGET, "--no-history", "--no-history"], 2);
    assert!(!ci.exists());
    let plain = p.test(&["run", BUDGET, "--no-history"], 0);
    assert!(!plain.contains("workers occupied"));
    p.test(&["preview", BUDGET, "--scheduler-stats"], 2);
    p.test(
        &["run", BUDGET, "--scheduler-stats", "--scheduler-stats"],
        2,
    );
    let stats = p.test(
        &[
            "run",
            BUDGET,
            "--no-live",
            "--no-history",
            "--scheduler-stats",
        ],
        0,
    );
    assert!(stats.contains("workers occupied"));
    assert!(stats.contains("waiting directly for permits"));
    assert!(stats.contains("Memory     "));
    let failed = p.test(
        &["run", BUDGET, SKILLS, "--no-history", "--scheduler-stats"],
        1,
    );
    assert!(failed.contains("workers occupied"));
    assert!(
        failed
            .contains("kio-ci test run repo-lint/skill-frontmatter --no-history --scheduler-stats")
    );
    let dir = p.machine().join("scheduling");
    assert!(!dir.exists());
    let text = p.test(&["run", BUDGET, SKILLS], 1);
    assert!(text.contains("FAIL repo-lint/skill-frontmatter"));
    let entries = || {
        dir.read_dir()
            .unwrap()
            .map(|item| item.unwrap().path())
            .collect::<Vec<_>>()
    };
    let files = entries();
    assert_eq!(files.len(), 1);
    let json = fs::read_to_string(&files[0]).unwrap();
    let data: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(data["us"].as_object().unwrap().len(), 1);
    let jobs = data["observations"]["jobs"].as_object().unwrap();
    assert_eq!(jobs.len(), 1);
    assert!(
        jobs.values().next().unwrap()["occupied_us"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(data["observations"]["elapsed_ms"].is_u64());
    assert_eq!(data["observations"]["predictions"], 0);
    assert!(data["observations"]["first"].is_null());
    assert!(!json.contains("repo-lint"));
    assert!(!json.contains(&*p.0.to_string_lossy()));
    let replay = p.test(&["run", BUDGET, SKILLS, "--no-history"], 1);
    assert!(replay.contains("kio-ci test run repo-lint/skill-frontmatter --no-history"));
    assert_eq!(files, entries());
    fs::remove_dir_all(&dir).unwrap();
    fs::write(&dir, "unrelated").unwrap();
    let disabled = p.test(&["run", BUDGET, "--no-history"], 0);
    assert!(!disabled.contains("history unavailable"));
    let enabled = p.test(&["run", BUDGET], 0);
    assert!(enabled.contains("history unavailable"));
    assert_eq!(fs::read_to_string(&dir).unwrap(), "unrelated");
}

#[test]
fn native_groups_expand_before_exclusions_and_preflight() {
    let p = Project::new();
    let group = "repo-lint";
    let inventory = p.test(&["list", group], 0);
    let listed: Vec<_> = inventory.lines().collect();
    assert!(listed.contains(&BUDGET) && listed.contains(&SKILLS));
    for path in &listed {
        assert_eq!(p.test(&["list", path], 0).trim(), *path);
        assert_eq!(p.test(&["preview", path], 0).trim(), *path);
    }
    for names in [[group, BUDGET], [BUDGET, group]] {
        assert_eq!(p.test(&["preview", names[0], names[1]], 0), inventory);
    }
    let partial = p.test(
        &["preview", "--exclude=repo-lint/skill-frontmatter", group],
        0,
    );
    let retained: Vec<_> = partial
        .lines()
        .filter(|s| s.starts_with("repo-lint/"))
        .collect();
    assert_eq!(
        retained,
        listed
            .iter()
            .copied()
            .filter(|&s| s != SKILLS)
            .collect::<Vec<_>>()
    );
    assert!(partial.contains(&format!("EXCLUDE {SKILLS}")));
    let combined = p.test(
        &[
            "preview",
            group,
            "--exclude=repo-lint/skill-frontmatter",
            "--exclude=repo-lint/version-check",
        ],
        0,
    );
    assert_eq!(
        combined
            .lines()
            .filter(|s| s.starts_with("EXCLUDE "))
            .count(),
        2
    );
    assert_eq!(
        combined
            .lines()
            .filter(|s| s.starts_with("repo-lint/"))
            .count(),
        listed.len() - 2
    );
    // A removed sweep must not scan a missing corpus or look for a compiler.
    for action in ["preview", "run"] {
        let log = p.test(
            &[action, BUDGET, "golden-compile", "--exclude=golden-compile"],
            0,
        );
        assert!(
            log.contains("EXCLUDE golden-compile") && log.contains(BUDGET),
            "{log}"
        );
        let log = p.test(
            &[
                action,
                BUDGET,
                SKILLS,
                "--exclude=repo-lint/skill-frontmatter",
            ],
            0,
        );
        assert!(log.contains(&format!("EXCLUDE {SKILLS}")));
        assert!(!log.contains("no skill files"));
        if action == "run" {
            assert!(log.contains("1 check finished, 0 failed"));
        }
        for args in [
            vec![action, group, "--exclude=repo-lint"],
            vec![action, BUDGET, "--exclude=repo-lint/skill-frontmatter"],
            vec![action, group, "--exclude=repo-lint/skill"],
            vec![action, group, "--exclude="],
            vec![action, group, "--exclude=repo-lint/", BUDGET],
            vec![
                action,
                group,
                "--exclude=repo-lint/skill-frontmatter",
                "--exclude=repo-lint/skill-frontmatter",
            ],
            vec![
                action,
                group,
                "golden-compile",
                "--exclude=golden-compile",
                "--case-coverage=golden-compile:all",
            ],
        ] {
            let message = p.test(&args, 2);
            assert!(
                !message.contains("PASS ") && !message.contains("no skill files"),
                "{message}"
            );
        }
    }
}

#[test]
fn instruction_chains_count_overrides_once_and_ignore_empty_levels() {
    let p = Project::new();
    p.put("AGENTS.md", "123");
    p.git(&["add", "AGENTS.md"]);
    p.put("AGENTS.override.md", "12");
    p.put("sub dir/AGENTS.md", "");
    p.put("sub dir/child/AGENTS.override.md", &"x".repeat(24571));
    p.put("elsewhere/AGENTS.md", "next branch");
    p.put(".gitignore", "ignored/\n");
    p.put("ignored/AGENTS.md", &"z".repeat(25000));
    assert!(p.test(&["run", BUDGET], 0).contains("24576 bytes"));
    p.put("AGENTS.override.md", "1234");
    let diagnostics = p.test(&["run", BUDGET], 1);
    assert!(diagnostics.contains("24577 bytes") && diagnostics.contains("child"));
    p.put("AGENTS.override.md", "");
    fs::remove_file(p.0.join("AGENTS.md")).unwrap();
    assert!(p.test(&["run", BUDGET], 0).contains("24571 bytes"));
}

#[test]
fn bucket_rules_follow_the_index_and_only_runtime_is_exempt() {
    let p = Project::new();
    p.put(
        "test-data/goldens/08_usage/space here/expected.exit",
        " 008\r\n",
    );
    p.put("test-data/goldens/90_runtime_exit/x/expected.exit", "42");
    p.git(&["add", "test-data"]);
    p.put("test-data/goldens/00_success/untracked/expected.exit", "1");
    p.test(&["run", BUCKETS], 0);
    p.put("test-data/goldens/08_usage/space here/expected.exit", "9");
    p.put("test-data/goldens/bad/q/expected.exit", "0");
    p.git(&["add", "test-data/goldens/bad"]);
    let text = p.test(&["run", BUCKETS], 1);
    assert!(text.contains("space here") && text.contains("bad"));
    assert!(!text.contains("90_runtime_exit/x"));
}

#[test]
fn frontmatter_is_scoped_to_each_header_and_uses_the_skill_directory() {
    let p = Project::new();
    assert!(p.test(&["run", SKILLS], 1).contains("no skill files"));
    let good = "---\nname: demo\ndescription: text\nallowed-tools: Read\n---\nname: example";
    p.put("ai/skills/demo/SKILL.md", good);
    let detail = p.test(&["run", "--detailed", BUCKETS, SKILLS], 1);
    assert_eq!(detail.matches(" START ").count(), 2, "{detail}");
    assert_eq!(detail.matches(&format!("PASS {SKILLS}")).count(), 1);
    assert_eq!(detail.matches(&format!("FAIL {BUCKETS}")).count(), 1);
    assert!(!detail.contains('\x1b'));
    for args in [
        vec!["preview", "--detailed", SKILLS],
        vec!["run", "--detailed", "--no-live", SKILLS],
        vec!["run", "--detailed", "--detailed", SKILLS],
    ] {
        assert!(p.test(&args, 2).contains("--detailed"));
    }
    let mixed = p.test(&["run", BUCKETS, SKILLS], 1);
    assert!(
        mixed.contains(&format!("PASS {SKILLS}")) && mixed.contains(&format!("FAIL {BUCKETS}"))
    );
    let command = format!("kio-ci test run {BUCKETS}");
    for log in [mixed, p.test(&["run", BUCKETS, "--no-live", SKILLS], 1)] {
        assert!(log.contains("2 checks finished, 1 failed"), "{log}");
        assert_eq!(log.matches(&command).count(), 1, "{log}");
        assert!(!log.contains(&format!("kio-ci test run {SKILLS}")));
        let args = log
            .lines()
            .find(|line| line.contains(&command))
            .unwrap()
            .trim();
        let replay = p.test(&args.split_whitespace().skip(2).collect::<Vec<_>>(), 1);
        assert!(replay.contains("no tracked golden exit codes"));
        assert!(!replay.contains(SKILLS));
    }
    p.test(&["preview", "--no-live", SKILLS], 2);
    p.test(&["run", "--no-live", "--no-live", SKILLS], 2);
    for bad in [
        good.replace("demo", "other"),
        good.replace("text", "  "),
        good.replace("Read", "Read\nname: demo"),
        good.replace("allowed-tools: Read", ""),
        good.replace("---\nname: example", ""),
        good.trim_start_matches('-').to_owned(),
    ] {
        p.put("ai/skills/demo/SKILL.md", &bad);
        assert!(p.test(&["run", SKILLS], 1).contains("SKILL.md"));
    }
}

#[test]
fn nested_calls_cannot_drop_the_root_budget_and_no_index_cannot_pass() {
    let p = Project::new();
    p.put("AGENTS.md", &"X".repeat(24577));
    p.put("nested/AGENTS.md", "Y");
    let outcome = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .current_dir(p.0.join("nested"))
        .args(["test", "run", BUDGET])
        .output()
        .unwrap();
    assert_eq!(outcome.status.code(), Some(1), "{outcome:?}");
    assert!(String::from_utf8_lossy(&outcome.stderr).contains("24580 bytes"));
    fs::rename(p.0.join(".git"), p.0.join("moved-index")).unwrap();
    assert!(p.test(&["run", BUDGET], 2).contains("Git"));
}

// A simulated compiler invocation must never start the test harness.
#[test]
fn compiler_probe_is_silent_and_records_exactly_one_action() {
    let p = Project::new();
    let output = Command::new(p.compiler_probe())
        .current_dir(&p.0)
        .env("KIO_DEBUG_TYPED_CACHE_ROOT", &p.0)
        .env("KIO_CI_SCHEDULE_HELD", "work,compiler")
        .env("KIO_CI_EXPECTED_SHARED_JOBS", "2")
        .env("KIO_CI_SCHEDULE_JOBS", "2")
        .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
        .args(["build", "js"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(
        fs::read_to_string(p.0.join("actions")).unwrap(),
        "build js\n"
    );
}

#[test]
fn compile_cases_require_ordered_steps_and_drain_siblings_on_failure() {
    let p = Project::new();
    let base = "test-data/goldens/00_success";
    let put = |case: &str, path: &str, value: &str| p.put(&format!("{base}/{case}/{path}"), value);
    for case in ["full", "prime", "reject"] {
        put(
            case,
            "workdir/main.pkg.kio",
            "build {\n target js {\n }\n}\n",
        );
        put(case, "run.args", "--protocol basic");
        put(case, "expected.exit", "0\n");
        put(case, "expected.stdout", "never run this host");
        put(case, "expected.stderr.ignore", "");
    }
    put("prime", "IS_KIO_PRIME", "");
    put("full", "workdir/lib.dep.kio", "");
    put("reject", "workdir/reject", "");
    let ids = [
        "golden-compile/full",
        "golden-compile/prime",
        "golden-compile/reject",
    ];
    let compiler = p.compiler_probe();
    let run = |names: &[&str], jobs: &str| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.env("KIO_CI_EXPECTED_SHARED_JOBS", jobs)
            .env("KIO_BIN", &compiler)
            .env("KIO_CI_SCHEDULE_JOBS", jobs)
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .args(["test", "run"])
            .args(names)
            .output()
            .unwrap()
    };
    let directory = p.0.join(base);
    let log = |case: &str| directory.join(case).join("workdir/actions");
    let preview = p.test(&["preview", ids[0], ids[1]], 0);
    assert!(preview.contains("kio dep fetch then kio test then kio build js"));
    assert!(!log("full").exists());
    for workers in ["1", "3"] {
        let out = run(&ids, workers);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let diagnostics = String::from_utf8_lossy(&out.stderr);
        assert!(
            diagnostics.contains("FAIL golden-compile/reject"),
            "{diagnostics}"
        );
        assert!(
            diagnostics
                .lines()
                .any(|line| line.trim() == "kio-ci test run golden-compile/reject")
        );
        assert!(diagnostics.contains("50"), "{diagnostics}");
        let work = diagnostics
            .lines()
            .find_map(|l| l.strip_prefix("Work: "))
            .unwrap();
        assert!(!std::path::Path::new(work).exists());
        for (name, expected) in [
            ("full", "dep fetch\ntest\nbuild js\n"),
            ("prime", "build js\n"),
            ("reject", "test\n"),
        ] {
            assert_eq!(fs::read_to_string(log(name)).unwrap(), expected, "{out:?}");
            fs::remove_file(log(name)).unwrap();
        }
    }
    put("reject", "run.args", "--package-name injected");
    let out = run(&ids, "1");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("harness-owned"));
    assert!(!log("full").exists());
    put("reject", "run.args", "");
    put("reject", "expected.stderr.grep", " # missing expression\n");
    let out = run(&ids, "1");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("multiple stderr"));
    fs::remove_file(directory.join("reject/expected.stderr.ignore")).unwrap();
    assert!(p.test(&["preview", ids[2]], 2).contains("no regex lines"));
    put("reject", "expected.stderr.grep", "pattern");
    put(
        "reject",
        "workdir/main.pkg.kio",
        "build {\n target rust {\n }\n}\n",
    );
    assert!(p.test(&["preview", ids[2]], 2).contains("TargetAbsent"));
}

#[test]
fn a_frontend_verdict_cannot_substitute_for_testing_a_law() {
    let p = Project::new();
    let id = "goldens/00_success/with-law";
    let put = |name: &str, value: &str| p.put(&format!("test-data/{id}/{name}"), value);
    put("run.check-only", "");
    put("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n");
    put("expected.stdout", "");
    put("expected.stderr", "");
    put("expected.exit", "0\n");
    let law = "  equiv sample { () == () }\n";
    put("workdir/out/ignored.kio", law);
    put("workdir/.kio-cache/ignored.kio", law);
    put("workdir/main.kio", "// equiv law\n");
    put("workdir/deps/orig/library/main.kio", law);
    p.test(&["preview", id], 0);
    put("workdir/library.dep.kio", "dep library;");
    put("workdir/outside.kio", law);
    put("workdir/deps/remapped/missing/law.kio", law);
    put("workdir/src/example/nested.pkg.kio", "pkg nested;");
    put("workdir/src/example/src/law.kio", law);
    p.test(&["preview", id], 0);
    for module in [
        "workdir/src/out/main.kio",
        "workdir/src/deps/orig/laws.kio",
        "workdir/deps/remapped/library/out/main.kio",
        "workdir/src/sub/main.kio",
    ] {
        put(module, law);
        for action in ["preview", "run"] {
            assert!(
                p.test(&[action, id], 2).contains("requires kio test"),
                "{module}"
            );
        }
        put(module, "// no law\n");
    }
    put("workdir/src/sub/main.kio", law);
    put("expected.exit", "14\n");
    p.test(&["preview", id], 0);
    put("expected.exit", "0\n");
    put("IS_KIO_PRIME", "");
    p.test(&["preview", id], 0);
}

#[test]
fn refresh_requires_named_unambiguous_outputs_and_successful_assertions() {
    let project = Project::new();
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let a = "golden-compile/first";
    let b = "golden-compile/second";
    let case = |name: &str| project.0.join("test-data/goldens/00_success").join(name);
    let script = "# ROUTING: case-binary\nprintf 'new\\n'\nprintf 'diagnostic' >&2\n";
    for name in ["first", "second"] {
        let put = |file: &str, value: &str| {
            project.put(
                &format!("test-data/goldens/00_success/{name}/{file}"),
                value,
            )
        };
        put("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n");
        put("expected.exit", "0\n");
        put("expected.stdout", "old");
        put("run.sh", script);
    }
    let stdout = case("first").join("expected.stdout");
    let stderr = case("first").join("expected.stderr");
    let pattern = case("second").join("expected.stderr.grep");
    fs::write(&stderr, b"original").unwrap();
    fs::write(&pattern, b"not in output").unwrap();
    let refresh = |args: &[&str], code| {
        let out = project
            .command(bin)
            .env("KIO_BIN", bin)
            .args(["test", "update-expected"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    for args in [
        &[][..],
        &["golden-compile"],
        &[a, a],
        &[a, "--impls=js,rust"],
        &[a, "--show-output"],
        &["generative-tests/x"],
    ] {
        refresh(args, 2);
    }
    refresh(&[a, b], 1);
    assert_eq!(fs::read(&stdout).unwrap(), b"old");
    assert_eq!(fs::read(&stderr).unwrap(), b"original");
    fs::write(&pattern, b"^diag").unwrap();
    fs::write(case("second").join("run.sh"), format!("{script}exit 17\n")).unwrap();
    refresh(&[a, b], 1);
    assert_eq!(fs::read(&stdout).unwrap(), b"old");
    fs::write(case("second").join("run.sh"), script).unwrap();
    let log = refresh(&[a, b], 0);
    assert!(log.contains("3 expected files updated"), "{log}");
    assert_eq!(fs::read(&pattern).unwrap(), b"^diag");
    assert_eq!(fs::read(&stdout).unwrap(), b"new\n");
    assert_eq!(fs::read(&stderr).unwrap(), b"diagnostic");
    assert!(refresh(&[a, b], 0).contains("0 expected files updated"));
    let result = project
        .command(bin)
        .env("KIO_BIN", bin)
        .args(["test", "run", "--no-history", a, b])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn case_output_is_ordered_and_still_checked() {
    let p = Project::new();
    for name in ["alpha", "beta"] {
        let put = |file: &str, bytes: &str| {
            p.put(
                &format!("test-data/goldens/00_success/{name}/{file}"),
                bytes,
            )
        };
        put(
            "run.sh",
            &format!("# ROUTING: case-binary\nprintf '{name}'\nprintf 'detail\\n' >&2\n"),
        );
        put("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n");
        put("expected.exit", "0\n");
        put("expected.stdout", name);
        put("expected.stderr", "detail\n");
    }
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let run = |args: &[&str], code| {
        let output = p
            .command(bin)
            .args([
                "test",
                "run",
                "--no-history",
                "--jobs=2",
                "golden-compile/beta",
                "golden-compile/alpha",
            ])
            .args(args)
            .env("KIO_BIN", bin)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    assert!(!run(&[], 0).contains("stdout ("));
    let log = run(&["--show-output"], 0);
    assert!(log.contains("Workers: 1."), "{log}");
    let first = log
        .find("stdout (5 bytes)\nalpha\nstderr (7 bytes)\ndetail\n")
        .unwrap_or_else(|| panic!("{log}"));
    let second = log.find("stdout (4 bytes)\nbeta\n").unwrap();
    assert!(first < second, "{log}");
    assert_eq!(log.matches(" exit 0\n").count(), 2, "{log}");
    p.put("test-data/goldens/00_success/beta/expected.stdout", "wrong");
    let log = run(&["--show-output"], 1);
    assert!(
        log.contains("stdout (4 bytes)\nbeta\n") && log.contains("FAIL"),
        "{log}"
    );
    run(&["--show-output", "--no-live"], 2);
    run(&["--show-output", "--show-output"], 2);
    p.test(&["preview", "--show-output", "golden-compile/alpha"], 2);
    assert!(
        p.test(&["run", "--show-output", SKILLS], 2)
            .contains("output comparison")
    );
}

#[test]
fn script_launchers_are_ready_before_the_first_worker_starts() {
    let p = Project::new();
    let compiler = p.compiler_probe();
    for case in ["first", "second", "third"] {
        let put = |name: &str, data: &str| {
            p.put(&format!("test-data/goldens/00_success/{case}/{name}"), data)
        };
        put("expected.exit", "0\n");
        put("expected.stdout", "");
        put("expected.stderr", "");
        put("workdir/greeter.pkg.kio", "build {\n target js {\n }\n}\n");
        if case == "first" {
            put("run.check-only", "");
        } else if case == "second" {
            put(
                "run.sh",
                "# ROUTING: case-binary\ntest -f \"$PROXY_PROBE\"\n",
            );
        } else {
            put(
                "run.sh",
                "set -eu\ntest -f \"$PROXY_PROBE\"\ntest -f \"$KIO_RUNNER\"\n",
            );
        }
    }
    // One worker visits the plain check first. Its child observes the
    // state at dispatch without racing a second worker or using sleeps.
    let log = p.0.join("observed");
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    for (scope, case, expected) in [
        ("golden-compile", None, "none"),
        ("golden-compile", Some("second"), "compiler"),
        ("goldens/00_success", Some("third"), "host"),
    ] {
        let mut cmd = p.command(bin);
        cmd.args(["test", "run", "--no-history", "--jobs=1"])
            .arg(format!("{scope}/first"))
            .env("KIO_BIN", &compiler)
            .env("PROXY_PROBE", &log);
        if expected == "host" {
            cmd.arg("--impls=js")
                .env("KIO_PRIME_BIN", bin)
                .env("KIO_RUNNER", bin);
        }
        if let Some(name) = case {
            cmd.arg(format!("{scope}/{name}"));
        }
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&log).unwrap(), expected);
        fs::remove_file(&log).unwrap();
    }
}

#[test]
fn compiler_script_warnings_reach_the_named_case_verdict() {
    let p = Project::new();
    let id = "goldens/00_success/scripted";
    let put = |file: &str, text: &str| p.put(&format!("test-data/{id}/{file}"), text);
    put("expected.exit", "0");
    put("expected.stdout", "");
    put("expected.stderr.ignore", "");
    let run = |body: &str| {
        put("run.sh", &format!("# ROUTING: case-binary\n{body}\n"));
        let bin = env!("CARGO_BIN_EXE_kio-ci");
        p.command(bin)
            .args(["test", "run", "--no-history", id])
            .env("KIO_BIN", bin)
            .output()
            .unwrap()
    };
    // The script owns this package. A second check of the original would
    // run the stand-in compiler, which cannot process Kio programs.
    put("workdir/app.pkg.kio", "pkg app;\n");
    let clean = run("exit 0");
    assert!(clean.status.success(), "{clean:?}");
    // Simulate the proxy reporting a failure the script swallowed.
    let output = run(r#"if test -n "${KIO_TEST_WARNING_DIR:-}"; then
  printf 'missed warning' > "$KIO_TEST_WARNING_DIR/failed.1"
fi
exit 0"#);
    let log = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{log}");
    assert!(
        log.contains("missed warning") && log.contains("corpus warnings failed"),
        "{log}"
    );
}

#[test]
fn prime_library_builds_do_not_ignore_report_assertions() {
    let p = Project::new();
    let id = "goldens/00_success/library";
    let file = |name: &str| format!("test-data/goldens/00_success/library/{name}");
    let put = |name: &str, value: &str| p.put(&file(name), value);
    put(
        "workdir/main.pkg.kio",
        "pkg main;\nbuild {\n target js {\n }\n}\n",
    );
    put("IS_KIO_PRIME", "");
    put("COMPARE_KIO_PRIME", "");
    put("expected.exit", "0");
    put("expected.stderr.ignore", "");
    let preview = |status| p.test(&["preview", id, "--impls=js"], status);
    put("expected.stdout", "");
    preview(0);
    fs::remove_file(p.0.join(file("expected.stdout"))).unwrap();
    let missing = preview(2);
    assert!(missing.contains("expected.stdout"), "{missing}");
    put("expected.stdout", "not a law report");
    assert!(preview(2).contains("expected.stdout"));
    put("expected.stdout", "");
    preview(0);
    fs::remove_file(p.0.join(file("expected.stderr.ignore"))).unwrap();
    put("expected.stderr.grep", "missing");
    assert!(preview(2).contains("expected.stderr.ignore"));
}

#[test]
fn compiler_scripts_execute_the_whole_file() {
    let p = Project::new();
    let id = "golden-compile/script";
    let put = |name: &str, text: &str| {
        p.put(&format!("test-data/goldens/00_success/script/{name}"), text)
    };
    put("expected.exit", "0\n");
    put("expected.stdout", "");
    put("expected.stderr", "");
    put("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n");
    let script = "# ROUTING: case-binary\nset -eu\ncd workdir\ntest -f main.pkg.kio\n";
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let run = || {
        p.command(bin)
            .args(["test", "run", "--no-history", id])
            .env("KIO_BIN", bin)
            .output()
            .unwrap()
    };
    put("run.sh", script);
    assert!(p.test(&["preview", id], 0).contains("Brush run.sh"));
    let observed = p
        .command(bin)
        .args(["test", "run", id])
        .env("KIO_BIN", bin)
        .output()
        .unwrap();
    assert!(observed.status.success(), "{observed:?}");
    let machine = p.machine();
    let record = fs::read_dir(machine.join("scheduling"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let timing: serde_json::Value =
        serde_json::from_slice(&fs::read(record.path()).unwrap()).unwrap();
    assert_eq!(timing["us"].as_object().unwrap().len(), 1);
    let out = run();
    assert!(out.status.success(), "{out:?}");
    put("run.sh", &format!("{script}false\n"));
    let out = run();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("expected exit 0, got 1"));
    // A silent external failure independent of checkout contents and line endings.
    let invalid = "check-ref-format bad..ref";
    let status = p
        .command("git")
        .args(invalid.split_whitespace())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
    put("run.sh", &format!("{script}git {invalid}\n"));
    let out = run();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("expected exit 0, got 1"), "{log}");
    assert!(
        log.lines().any(
            |line| line.contains("last unsuccessful external command: \"git")
                && line.contains(&format!("({status})"))
        ),
        "{log}"
    );
    assert!(!log.contains("bad..ref"), "{log}");
    put("run.sh", &format!("{script}git {invalid} || :\n"));
    let out = run();
    assert!(out.status.success(), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("unsuccessful external command"));
    put("run.sh", &format!("{script}if invalid\n"));
    for action in ["preview", "run"] {
        assert!(p.test(&[action, id], 2).contains("run.sh"));
    }
}

#[test]
fn staged_loader_and_guest_must_each_run_their_laws() {
    let p = Project::new();
    p.shared_pocs();
    let id = "goldens/00_success/scripted";
    let probe = p.compiler_probe();
    let prime =
        p.0.join(format!("prime-probe{}", std::env::consts::EXE_SUFFIX));
    fs::copy(&probe, &prime).unwrap();
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let run = |script: &str, success: bool, diagnostic: &str| {
        p.put(
            &format!("test-data/{id}/run.sh"),
            &format!("set -eu\n{script}\n"),
        );
        let out = p
            .command(bin)
            .args(["test", "run", "--impls=js", "--no-history", id])
            .env("KIO_CI_EXPECTED_SHARED_JOBS", "1")
            .env("KIO_CI_SCHEDULE_JOBS", "1")
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "1")
            .env("KIO_BIN", &probe)
            .env("KIO_PRIME_BIN", &prime)
            .env("KIO_RUNNER", bin)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), success, "{out:?}");
        assert!(log.contains(diagnostic), "{log}");
    };
    let put = |name: &str, text: &str| p.put(&format!("test-data/{id}/{name}"), text);
    put("expected.exit", "0\n");
    put("expected.stdout", "");
    put("expected.stderr", "");
    put("DYN_LOAD_HOST", "");
    put("workdir/guest.pkg.kio", "build {\n target js {\n }\n}\n");
    let loader = "test-data/poc/interpreter/workdir";
    p.put(&format!("{loader}/loader.pkg.kio"), "pkg loader;\n");
    p.put(
        &format!("{loader}/src/law.kio"),
        "mod law;\nequiv loader_law() { (); (); }\n",
    );
    let host = r#"cp -R "$KIO_TEST_ROOT/test-data/poc/interpreter/workdir" "$TMPDIR/app"
( cd "$TMPDIR/app" && "$KIO_BIN" test >/dev/null )"#;
    let guest = r#"( cd workdir && "$KIO_BIN" test >/dev/null )"#;
    run(guest, false, "staged loader");
    run(host, true, "");
    run(
        r#"( cd "$KIO_TEST_ROOT/test-data/poc/interpreter/workdir" && "$KIO_BIN" test >/dev/null )"#,
        false,
        "staged loader",
    );
    let failed = host.replace("&& \"$KIO_BIN\"", "&& : > reject && \"$KIO_BIN\"");
    run(&format!("{failed} || :"), false, "staged loader");
    put(
        "workdir/src/law.kio",
        "mod law;\nequiv guest_law() { (); (); }\n",
    );
    run(host, false, "case package");
    run(guest, false, "staged loader");
    run(&format!("{host}\n{guest}"), true, "");

    // A dependency shared by both packages does not identify either one.
    for package in [loader, &format!("test-data/{id}/workdir")] {
        p.put(&format!("{package}/shared.dep.kio"), "dep shared;\n");
        p.put(
            &format!("{package}/deps/remapped/shared/core.kio"),
            "mod shared/core;\nequiv dependency_law() { (); (); }\n",
        );
    }
    run(guest, false, "staged loader");
    run(host, false, "case package");
    run(&format!("{guest}\n{host}"), true, "");
}

#[test]
fn host_scripts_run_unchanged_for_the_requested_host_but_not_compile_only() {
    let p = Project::new();
    let id = "goldens/00_success/scripted";
    let probe = p.compiler_probe();
    let prime =
        p.0.join(format!("prime-probe{}", std::env::consts::EXE_SUFFIX));
    fs::copy(&probe, &prime).unwrap();
    let put = |name: &str, text: &str| p.put(&format!("test-data/{id}/{name}"), text);
    put("expected.exit", "0\n");
    put("expected.stdout", "js\n");
    put("expected.stderr", "");
    put("workdir/greeter.pkg.kio", "build {\n target js {\n }\n}\n");
    let script = r#"set -eu
test -f "$KIO_BIN"
test -f "$KIO_RUNNER"
test -f "$KIO_ENCODE_PRIME"
test -f "$KIO_CASE_TOOL"
if "$KIO_CASE_TOOL" unknown 2>"$TMPDIR/rejection"; then exit 1; fi
grep -q 'unknown case tool' "$TMPDIR/rejection"
test -d "$TMPDIR"
test "$("$KIO_BIN" --version)" = compiler-probe
test "$(kio-prime --version)" = prime-probe
cd workdir
test -f greeter.pkg.kio
"$KIO_ENCODE_PRIME" . > "$TMPDIR/guest"
test -s "$TMPDIR/guest"
printf '%s\n' "$KIO_TARGET"
printf 'private\n' > generated
"#;
    put("run.sh", script);
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let run = || {
        p.command(bin)
            .args(["test", "run", "--impls=js", "--no-history", id])
            .env("KIO_BIN", &probe)
            .env("KIO_PRIME_BIN", &prime)
            .env("KIO_RUNNER", bin)
            .output()
            .unwrap()
    };
    assert_eq!(p.test(&["list", "goldens/00_success"], 0).trim(), id);
    let preview = p.test(&["preview", "--impls=js", id], 0);
    assert!(
        preview.contains("Brush run.sh") && preview.contains("js"),
        "{preview}"
    );
    assert!(
        p.test(&["preview", "golden-compile/scripted"], 2)
            .contains("NeedsHostScript")
    );
    p.test(&["preview", "--impls=rust", id], 2);
    let out = run();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !p.0.join(format!("test-data/{id}/workdir/generated"))
            .exists()
    );
    let sibling =
        p.0.join(format!("kio-prime{}", std::env::consts::EXE_SUFFIX));
    let ambient = p.0.join("ambient");
    fs::create_dir(&ambient).unwrap();
    fs::copy(&prime, ambient.join(sibling.file_name().unwrap())).unwrap();
    let sibling_run = || {
        let path = std::env::join_paths(
            std::iter::once(ambient.clone())
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        p.command(bin)
            .args(["test", "run", "--impls=js", "--no-history", id])
            .env("KIO_BIN", &probe)
            .env("PATH", path)
            .env("KIO_RUNNER", bin)
            .output()
            .unwrap()
    };
    put("run.sh", &script.replace("prime-probe", "kio-prime"));
    let missing = sibling_run();
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("KIO_PRIME_BIN"),
        "{missing:?}"
    );
    put(
        "run.sh",
        &script.replace("test \"$(kio-prime --version)\" = prime-probe", ""),
    );
    let single = sibling_run();
    assert!(single.status.success(), "{single:?}");
    fs::copy(&prime, &sibling).unwrap();
    put("run.sh", &script.replace("prime-probe", "kio-prime"));
    let out = sibling_run();
    assert!(out.status.success(), "{out:?}");
    put(
        "run.sh",
        &script.replace("prime-probe", "kio-prime").replace(
            "$(kio-prime --version)",
            "$(\"$(dirname \"$KIO_BIN\")/kio-prime\" --version)",
        ),
    );
    let out = sibling_run();
    assert!(out.status.success(), "{out:?}");
    // The explicit selection still takes precedence over the sibling.
    put("run.sh", &format!("{script}exit 19\n"));
    let out = run();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("expected exit 0, got 19"));
    put("run.sh", script);
    assert_eq!(
        fs::read_to_string(p.0.join(format!("test-data/{id}/workdir/observed"))).unwrap(),
        "--no-cache check"
    );
    put(
        "expected.warnings.json",
        r#"{"greeter":{"reason":"require a warning","operations":{"check":{"signature":true}}}}"#,
    );
    let out = p
        .command(bin)
        .args([
            "test",
            "run",
            "--impls=js",
            "--no-history",
            "--keep-failed",
            id,
        ])
        .env("KIO_BIN", &probe)
        .env("KIO_PRIME_BIN", &prime)
        .env("KIO_RUNNER", bin)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("corpus warnings failed") && log.contains("Retained case:"),
        "{log}"
    );
    fs::remove_file(p.0.join(format!("test-data/{id}/expected.warnings.json"))).unwrap();
    put("workdir/law.kio", "equiv example() { () }\n");
    let out = run();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("completed kio test"));
    put("run.sh", &format!("{script}if invalid\n"));
    assert!(p.test(&["preview", "--impls=js", id], 2).contains("run.sh"));
}

#[test]
fn scratchpad_path_is_read_only_from_every_checkout() {
    let p = Project::new();
    let path = |dir: &std::path::Path| {
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .current_dir(dir)
            .args(["scratchpad", "path"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(result.stderr.is_empty());
        let line = result.stdout.strip_suffix(b"\n").expect("one path");
        let printed = PathBuf::from(std::str::from_utf8(line).unwrap());
        assert!(printed.is_absolute());
        assert_eq!(printed.file_name().unwrap(), "scratchpad");
        assert_eq!(
            printed.parent().unwrap().canonicalize().unwrap(),
            p.0.canonicalize().unwrap()
        );
    };
    // This also checks an empty repository before its first commit.
    path(&p.0);
    p.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.org",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "test",
    ]);
    p.git(&["worktree", "add", "--quiet", "--detach", "linked space"]);
    let subdir = p.0.join("linked space/inner");
    fs::create_dir(&subdir).unwrap();
    path(&subdir);
    assert!(!p.0.join("scratchpad").exists());
    assert!(!p.0.join("linked space/scratchpad").exists());
    p.put("scratchpad/keep", "owned by the user");
    path(&subdir);
    assert_eq!(
        fs::read_to_string(p.0.join("scratchpad/keep")).unwrap(),
        "owned by the user"
    );
    for args in [vec!["--help"], vec!["path", "-h"]] {
        assert!(
            p.invoke("scratchpad", &args, 0)
                .contains("kio-ci scratchpad path")
        );
    }
    for args in [vec![], vec!["paths"], vec!["path", "extra"]] {
        p.invoke("scratchpad", &args, 2);
    }
}

#[cfg(unix)]
#[test]
fn scratchpad_path_preserves_native_bytes_in_a_pipe() {
    use std::os::unix::ffi::OsStrExt;
    let outer = Project::new();
    let nested = outer.0.join("raw-\n-folder");
    fs::create_dir(&nested).unwrap();
    assert!(
        outer
            .command("git")
            .args(["init", "-q"])
            .current_dir(&nested)
            .status()
            .unwrap()
            .success()
    );
    let result = outer
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .current_dir(&nested)
        .args(["scratchpad", "path"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let mut expected = nested
        .canonicalize()
        .unwrap()
        .join("scratchpad")
        .as_os_str()
        .as_bytes()
        .to_vec();
    expected.push(b'\n');
    assert_eq!(result.stdout, expected);
}

#[test]
fn linked_worktrees_share_machine_state_outside_git() {
    let p = Project::new();
    p.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.org",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "test",
    ]);
    p.git(&["worktree", "add", "--quiet", "--detach", "linked"]);
    let linked = p.0.join("linked");
    let run = |dir: &std::path::Path, trial: Option<&str>| {
        let mut command = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        command
            .current_dir(dir)
            .args(["exec", "--", "git", "--version"]);
        if let Some(trial) = trial {
            command.env("KIO_DEBUG_CI_SCHEDULER_TRACE", trial);
        }
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    run(&linked, None);
    assert!(!p.0.join(".git/kio-ci-schedule").exists());
    assert!(!linked.join("scratchpad").exists());
    let machine = p.machine();
    let scheduler = machine.join("scheduler");
    assert!(scheduler.join("compiler/state.lock").is_file());
    let traces = scheduler.join("debug/compiler-admission");
    assert!(!traces.exists());
    for (dir, trial) in [(&p.0, "primary"), (&linked, "sibling")] {
        run(dir, Some(trial));
        let trace = fs::read_dir(traces.join(trial))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(
            fs::read_to_string(trace)
                .unwrap()
                .contains("kio-ci-compiler-admission")
        );
    }
    assert!(!p.0.join(".git/kio-ci-schedule").exists());
}

#[test]
fn scheduler_does_not_configure_an_idle_queue() {
    let p = Project::new();
    let status = || p.invoke("scheduler", &["status"], 0);
    assert!(status().contains("idle"));
    for value in ["0", "1", "auto", "1.5", "-3", "", "false"] {
        let message = p.invoke(
            "scheduler",
            &["set", &format!("--compiler-jobs={value}")],
            2,
        );
        let reason = if matches!(value, "1" | "auto") {
            "idle"
        } else {
            "positive integer"
        };
        assert!(message.contains(reason), "{message}");
    }
    assert!(status().contains("auto"));
    p.test(&["run", BUDGET, "--shared-compiler-jobs=1"], 2);
}

#[test]
fn work_limits_are_positive_unique_and_retained_on_reruns() {
    let p = Project::new();
    p.put("AGENTS.md", "guidance");
    let log = p.test(
        &[
            "run",
            SKILLS,
            BUDGET,
            "--jobs=1",
            "--scheduler-compiler-jobs=2",
            "--memory=low",
            "--no-history",
        ],
        1,
    );
    assert!(log.contains("Workers: 1"), "{log}");
    assert!(log.contains("Shared compiler limit: 2"), "{log}");
    assert!(
        log.contains(&format!(
            "kio-ci test run {SKILLS} --jobs=1 --scheduler-compiler-jobs=2 --memory=low --no-history"
        )),
        "{log}"
    );
    p.test(&["run", BUDGET, "--memory="], 2);
    p.test(&["run", BUDGET, "--memory=lower"], 2);
    p.test(&["run", BUDGET, "--memory=normal", "--memory=low"], 2);
    for flag in ["--jobs", "--scheduler-compiler-jobs"] {
        for n in ["", "+1", "-1", "0", "1.5", "18446744073709551616"] {
            p.test(&["run", BUDGET, &format!("{flag}={n}")], 2);
        }
        let arg = format!("{flag}=2");
        p.test(&["run", &arg, BUDGET, &arg], 2);
        p.test(&["preview", BUDGET, &arg], 2);
    }
}

#[test]
fn local_jobs_do_not_throttle_a_sibling_run() {
    let p = Project::new();
    p.put("AGENTS.md", "instructions");
    for name in ["one", "two"] {
        for (path, text) in [
            ("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n"),
            ("workdir/lib.dep.kio", ""),
            ("run.args", ""),
            ("expected.stdout", ""),
            ("expected.stderr", ""),
            ("expected.exit", "0\n"),
        ] {
            p.put(&format!("test-data/goldens/00_success/{name}/{path}"), text);
        }
    }
    let compiler = p.compiler_probe();
    // Hold both work slots while a third process changes the compiler limit.
    // Both must fit under the inherited capacity, even with serial workers.
    let runs = ["one", "two"].map(|name| {
        p.command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_BIN", &compiler)
            .env("KIO_CI_EXPECTED_SHARED_JOBS", "2")
            .env("KIO_CI_SCHEDULE_JOBS", "2")
            .env("KIO_CI_SCHEDULE_COMPILER_JOBS", "3")
            .env("FETCH_READY", p.0.join(name))
            .env("PEER_READY", p.0.join("continue"))
            .args([
                "test",
                "run",
                BUDGET,
                "--scheduler-compiler-jobs=1",
                &format!("golden-compile/{name}"),
                "--jobs=1",
                "--no-history",
            ])
            .stderr(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !["one", "two"]
        .iter()
        .all(|marker| p.0.join(marker).is_file())
    {
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let both_ready = ["one", "two"]
        .iter()
        .all(|marker| p.0.join(marker).is_file());
    let status = p.invoke("scheduler", &["status"], 0);
    let changed = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .args(["scheduler", "set", "--compiler-jobs=2"])
        .output()
        .unwrap();
    p.put("continue", "");
    let outputs = runs.map(|child| child.wait_with_output().unwrap());
    assert!(both_ready, "expected both workers to start: {outputs:?}");
    assert!(status.contains("Limit: 1"), "{status}");
    assert!(changed.status.success(), "{changed:?}");
    for result in outputs {
        assert!(
            String::from_utf8_lossy(&result.stderr)
                .contains("Shared compiler limit changed from 1 to 2"),
            "{result:?}"
        );
        assert!(result.status.success(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("Workers: 1"),
            "{result:?}"
        );
    }
    assert!(p.invoke("scheduler", &["status"], 0).contains("idle"));
}

#[test]
fn local_jobs_respect_a_lower_shared_capacity() {
    let p = Project::new();
    p.put("AGENTS.md", "instructions");
    p.put("test-data/goldens/00_success/first/expected.exit", "0");
    p.git(&["add", "test-data"]);
    let result = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .env("KIO_CI_SCHEDULE_JOBS", "1")
        .args(["test", "run", BUDGET, BUCKETS, "--jobs=2"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("Workers: 1"),
        "{result:?}"
    );
}

#[test]
fn broad_profiles_follow_the_same_selection_rules_as_explicit_flags() {
    let p = Project::new();
    let profiles = [
        (
            "linux-ci",
            "--pinned-impls --sample-impls --impl-version=sample --sample-cases --case-coverage=dyn-load-prime:10",
        ),
        (
            "exhaustive",
            "--pinned-impls --all-impls --impl-version=both --all-cases",
        ),
    ];
    for (name, flags) in profiles {
        let command = p.test(&["profile", "show", name], 0);
        assert_eq!(command.trim(), format!("kio-ci test run {flags}"));
        let flag = format!("--profile={name}");
        assert_eq!(
            p.test(&["preview", &flag, SKILLS], 0),
            p.test(&["preview", SKILLS], 0)
        );
        p.test(&["preview", &flag, SKILLS, "--sample-cases"], 2);
        p.test(&["preview", &flag, SKILLS, "--impls=js"], 2);
    }
}

#[test]
fn windows_profile_expands_before_selection_and_preserves_explicit_options() {
    let p = Project::new();
    let profile = "--profile=windows-ci";
    let seed = "--case-seed=repeat this";
    let scope = "--case-coverage=golden-compile:3";
    assert!(p.test(&["profile"], 0).contains("test profile list"));
    assert!(p.test(&["profile", "list"], 0).contains("windows-ci"));
    let shown = p.test(&["profile", "show", "windows-ci"], 0);
    assert_eq!(
        shown.trim(),
        "kio-ci test run scheduler-self-test scheduler-tests compiler-library compiler-smoke golden-compile --case-coverage=golden-compile:100"
    );
    let mut explicit = vec!["preview", seed];
    explicit.extend(shown.split_ascii_whitespace().skip(3));

    // Listing and showing worked even without a corpus or a shell.
    for i in 0..102 {
        for (file, text) in [
            ("expected.exit", "0\n"),
            ("expected.stdout", ""),
            ("expected.stderr", ""),
            ("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n"),
            ("run.args", ""),
        ] {
            p.put(&format!("test-data/goldens/00_success/g{i}/{file}"), text);
        }
    }
    let ordinary = p.test(&["preview", profile, seed], 0);
    assert_eq!(ordinary, p.test(&explicit, 0));
    assert!(
        ordinary.contains("100/102 selected, 100 runnable"),
        "{ordinary}"
    );
    let all = p.test(&["preview", "--all-cases", profile, seed], 0);
    assert_eq!(
        all,
        p.test(
            &[
                "preview",
                profile,
                seed,
                "--case-coverage=golden-compile:all"
            ],
            0
        )
    );
    assert_eq!(
        all.lines()
            .filter(|s| s.starts_with("golden-compile/"))
            .count(),
        102
    );
    let three = p.test(&["preview", seed, "--sample-cases=3", profile], 0);
    assert!(three.contains("3/102 selected, 3 runnable"));
    assert_eq!(
        three,
        p.test(&["preview", scope, profile, seed, "--all-cases"], 0)
    );
    assert_eq!(three, p.test(&["preview", profile, seed, scope], 0));
    let rest = p.test(&["preview", profile, "--exclude=golden-compile"], 0);
    assert!(rest.contains("compiler-smoke") && !rest.contains("golden-compile/"));
    for bad in [
        vec!["preview", profile, profile],
        vec!["preview", profile, scope, scope],
        vec!["preview", profile, "--all-cases", "--sample-cases"],
        vec!["preview", "--profile=default"],
        vec!["profile", "show", "windows-ci", "--all-cases"],
    ] {
        p.test(&bad, 2);
    }
}

#[test]
fn windows_profile_runs_the_native_scheduler_probe_without_shell_helpers() {
    let p = Project::new();
    let args = [
        "run",
        "--profile=windows-ci",
        "--exclude=scheduler-tests",
        "--exclude=compiler-library",
        "--exclude=compiler-smoke",
        "--exclude=golden-compile",
    ];
    assert!(p.test(&args, 0).contains("PASS scheduler-self-test"));
}

#[test]
fn select_before_routing_and_replay_the_same_draw() {
    let p = Project::new();
    for name in [
        "one", "two", "three", "four", "five", "six", "seven", "eight",
    ] {
        let put = |file: &str, text: &str| {
            p.put(&format!("test-data/goldens/00_success/{name}/{file}"), text)
        };
        put("expected.exit", "0\n");
        put("expected.stdout", "");
        put("expected.stderr", "");
        put("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n");
        put("run.args", "");
    }
    let group = "golden-compile";
    let seed = "--case-seed=repeat this";
    let scope = "--case-coverage=golden-compile:3";
    let preview = p.test(&["preview", group, "--all-cases", scope, seed], 0);
    assert_eq!(
        preview,
        p.test(&["preview", seed, scope, "--all-cases", group], 0)
    );
    assert_eq!(
        preview,
        p.test(&["preview", group, seed, "--sample-cases=3"], 0)
    );
    assert!(preview.contains("3/8 selected, 3 runnable"));
    let sample = preview
        .lines()
        .filter(|line| line.starts_with("golden-compile/"))
        .collect::<Vec<_>>();
    assert_eq!(sample.len(), 3);
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let all_fail = |args: &[&str]| {
        let out = p
            .command(bin)
            .env("KIO_BIN", bin)
            .args(["test", "run"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let log = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            log.lines()
                .filter(|line| line.starts_with("  kio-ci test run "))
                .count(),
            1,
            "{log}"
        );
        assert!(log.contains("Every check failed"), "{log}");
        log
    };
    let log = all_fail(&[group, "--sample-cases=3"]);
    let replay = log.lines().last().unwrap().trim();
    assert!(
        replay.starts_with("kio-ci test run golden-compile --sample-cases=3 --case-seed="),
        "{replay}"
    );
    let again = all_fail(&replay.split_whitespace().skip(3).collect::<Vec<_>>());
    let failed = |text: &str| {
        text.lines()
            .filter_map(|l| l.strip_prefix("FAIL ").map(String::from))
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(failed(&log).len(), 3);
    assert_eq!(failed(&log), failed(&again));
    assert_eq!(again.lines().last().unwrap().trim(), replay);
    assert!(all_fail(&[group, scope, seed]).trim_end().ends_with(
        "kio-ci test run golden-compile --case-coverage=golden-compile:3 '--case-seed=repeat this'"
    ));
    let first = sample[0]
        .split_once('\t')
        .unwrap()
        .0
        .split_once('/')
        .unwrap()
        .1;
    let dir = p.0.join("test-data/goldens/00_success").join(first);
    fs::rename(dir.join("run.args"), dir.join("run.sh")).unwrap();
    let changed = p.test(&["preview", group, scope, seed], 0);
    assert!(changed.contains("3/8 selected, 2 runnable, 1 excluded, 5 outside selection"));
    assert!(changed.contains(&format!("SKIP golden-compile/{first}\tNeedsHostScript")));
    assert!(changed.contains(sample[1]) && changed.contains(sample[2]));
    let all = p.test(
        &[
            "preview",
            "--sample-cases=1",
            group,
            "--case-coverage=golden-compile:all",
            seed,
        ],
        0,
    );
    assert!(all.contains("8/8 selected, 7 runnable"));
    assert!(!all.contains("case seed"));
    assert!(
        p.test(&["preview", group], 0)
            .contains("cap 100 per bucket")
    );
    let log = p.test(&["preview", group, "--sample-cases=3"], 0);
    let seed = log
        .lines()
        .find_map(|s| s.split_once("case seed "))
        .unwrap()
        .1
        .trim_matches('"');
    assert!(!seed.is_empty());
    assert_eq!(
        log,
        p.test(
            &[
                "preview",
                group,
                "--sample-cases=3",
                &format!("--case-seed={seed}")
            ],
            0
        )
    );
    for args in [
        vec![group, group],
        vec![group, "golden-compile/one"],
        vec![group, seed, seed],
        vec![group, "--case-seed="],
        vec![group, "--case-coverage=missing:all"],
        vec![group, scope, scope],
        vec![group, "--sample-cases", "--all-cases"],
        vec![group, "--sample-cases=0"],
        vec![group, "--sample-cases=+1"],
        vec![group, "--sample-cases=all"],
        vec![group, "--case-coverage=golden-compile:bogus"],
        vec![BUDGET, scope],
        vec!["golden-compile/one", seed],
    ] {
        let mut command = vec!["preview"];
        command.extend_from_slice(&args);
        p.test(&command, 2);
    }
}

#[test]
fn omitted_host_scripts_cannot_turn_an_empty_sweep_into_success() {
    let p = Project::new();
    let put =
        |name: &str, text: &str| p.put(&format!("test-data/goldens/00_success/only/{name}"), text);
    put("expected.exit", "0\n");
    put("run.sh", "exit 0\n");
    put("workdir/main.pkg.kio", "build {\n target js {\n }\n}\n");
    for action in ["preview", "run"] {
        let text = p.test(&[action, "golden-compile", BUDGET, "--all-cases"], 2);
        assert!(
            text.contains("NeedsHostScript") && text.contains("no applicable checks"),
            "{text}"
        );
        assert!(!text.contains("PASS"));
    }
}

#[test]
fn report_selection_before_preparing_the_compiler() {
    let p = Project::new();
    let id = "goldens/00_success/hello";
    for (file, text) in [
        ("expected.exit", "0\n"),
        ("expected.stdout", ""),
        ("expected.stderr", ""),
        ("workdir/hello.pkg.kio", "build {\n target js {\n }\n}\n"),
        ("run.args", "--protocol example"),
    ] {
        p.put(&format!("test-data/{id}/{file}"), text);
    }
    for live in [false, true] {
        let mut command = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        command.args(["test", "run", id, "--impls=js", "--no-history"]);
        if !live {
            command.arg("--no-live");
        }
        let output = command.env("KIO_BIN", "").output().unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{log}");
        let before = log
            .split_once("set KIO_BIN")
            .unwrap_or_else(|| panic!("{log}"))
            .0;
        assert_eq!(before.contains("Selected 1 check."), live, "{log}");
        assert!(!log.contains("PASS"), "{log}");
    }
}

#[test]
fn host_requests_preserve_package_and_protocol_and_never_downgrade_to_compilation() {
    let p = Project::new();
    let put =
        |file: &str, text: &str| p.put(&format!("test-data/goldens/00_success/hello/{file}"), text);
    put("expected.exit", "0\n");
    put("expected.stdout", "hello\n");
    put("expected.stderr", "");
    put("workdir/greeter.pkg.kio", "build {\n target js {\n }\n}\n");
    put("input.stdin", "from fixture");
    put(
        "run.args",
        "--protocol example --artifact-namespace python=other --artifact-namespace=js=namespace",
    );
    let name = "goldens/00_success/hello";
    assert_eq!(p.test(&["list", "goldens/00_success"], 0).trim(), name);
    let plan = p.test(&["preview", name, "--impls=js@es2020"], 0);
    assert!(plan.contains("kio test then kio build js then QuickJS (es2020) --package-name greeter --protocol example --artifact-namespace namespace out/js < input.stdin"),"{plan}");
    assert_eq!(plan, p.test(&["preview", "--impls=js", name], 0));
    for options in [
        &["preview", name, "--impls=rust"],
        &["preview", name, "--impls=js@24"],
        &["preview", name, "--impls=js,js"],
        &["preview", "golden-compile/hello", "--impls=js"],
    ] {
        p.test(options, 2);
    }
    assert!(p.test(&["preview", name], 0).contains("QuickJS (es2020)"));
    let binary = env!("CARGO_BIN_EXE_kio-ci");
    let failure = p
        .command(binary)
        .env("KIO_BIN", binary)
        .env("KIO_RUNNER", binary)
        .args(["test", "run", name, "--impls=js", "--no-live"])
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&failure.stderr);
    assert_eq!(failure.status.code(), Some(1), "{message}");
    assert!(message.contains("1 check finished, 1 failed"), "{message}");
    assert!(
        message
            .trim_end()
            .ends_with(&format!("kio-ci test run {name} --impls=js --no-live")),
        "{message}"
    );
    assert!(!message.contains("Workers:"), "{message}");
    put("run.args", "--package-name other");
    assert!(
        p.test(&["preview", name, "--impls=js"], 2)
            .contains("harness-owned")
    );
}

#[cfg(unix)]
#[test]
fn scripted_case_owns_its_files_and_retains_only_requested_failures() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let p = Project::new();
    let id = "goldens/00_success/script";
    let fixture = format!("test-data/{id}");
    let put = |name: &str, text: &str| p.put(&format!("{fixture}/{name}"), text);
    put(
        "run.sh",
        "# ROUTING: case-binary\nset -eu\ncd workdir\n\"$KIO_BIN\" check\n",
    );
    put("workdir/main.pkg.kio", "");
    put("library/.hidden", "original");
    put(
        "workdir/a.dep.kio",
        "  path \"../../../../poc/a/workdir/a.pkg.kio\";\n",
    );
    p.put("test-data/poc/a/workdir/a.pkg.kio", "a");
    p.put(
        "test-data/poc/a/workdir/b.dep.kio",
        "path \"../../b/workdir/b.pkg.kio\";\n",
    );
    p.put("test-data/poc/b/workdir/b.pkg.kio", "b");
    p.put("test-data/poc/b/workdir/out/stale", "must not leak");
    put("workdir/out/input", "ignored");
    put("expected.exit", "0");
    put("expected.stdout", "");
    put("expected.stderr", "");
    let original = p.0.join(&fixture);
    symlink("../library/.hidden", original.join("workdir/link")).unwrap();
    p.put(
        "compiler",
        r#"#!/bin/sh
set -eu
if test "$PWD" = "$AUTHORED"; then
    test "$*" = check || test "$*" = "--no-cache check"
    printf '{"package":"main","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
    exit 0
fi
test "$1" = check
test "$TMPDIR" = "$TEMP"
test "$TMPDIR" = "$TMP"
test -L link
test "$(cat link)" = original
test "$(cat out/input)" = ignored
libs=../../../../poc
test "$(cat "$libs/a/workdir/a.pkg.kio")" = a
test "$(cat "$libs/b/workdir/b.pkg.kio")" = b
test ! -e "$libs/b/workdir/out/stale"
printf modified >"$libs/b/workdir/b.pkg.kio"
test ! -e "$TMPDIR/debug"
pwd >"$RECORD"
printf changed >link
printf data >"$TMPDIR/debug"
"#,
    );
    let bin = p.0.join("compiler");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let record = p.0.join("record");
    let run = |keep: bool, status| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.args(["test", "run", id, "--no-history"])
            .env("KIO_BIN", &bin)
            .env("AUTHORED", original.join("workdir").canonicalize().unwrap())
            .env("RECORD", &record);
        if keep {
            cmd.arg("--keep-failed");
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(status), "{result:?}");
        let work = PathBuf::from(fs::read_to_string(&record).unwrap().trim());
        fs::remove_file(&record).unwrap();
        assert_eq!(
            fs::read_to_string(original.join("workdir/link")).unwrap(),
            "original"
        );
        assert_eq!(
            fs::read_to_string(p.0.join("test-data/poc/b/workdir/b.pkg.kio")).unwrap(),
            "b"
        );
        if status == 0 || !keep {
            assert!(!work.exists());
        } else {
            let root = work
                .ancestors()
                .find(|p| p.ends_with("test-data"))
                .unwrap()
                .parent()
                .unwrap();
            assert_eq!(fs::read_to_string(work.join("link")).unwrap(), "changed");
            assert_eq!(fs::read_to_string(root.join("tmp/debug")).unwrap(), "data");
            let logs = format!(
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(
                logs.contains(&format!("Retained case: {}", root.display())),
                "{logs}"
            );
        }
    };
    run(false, 0);
    put("SKIP_DEP_MATERIALIZED", "");
    run(true, 0);
    put("expected.stdout", "different");
    run(false, 1);
    run(true, 1);
    p.test(&["preview", id, "--keep-failed"], 2);
    p.test(&["run", id, "--keep-failed", "--keep-failed"], 2);
}

#[test]
fn named_script_checks_capture_rejections_without_a_host() {
    let p = Project::new();
    let id = "goldens/02_cli_error/script";
    let put = |name: &str, value: &str| p.put(&format!("test-data/{id}/{name}"), value);
    let script = "# ROUTING: case-binary\nset -u\ncd workdir || exit 1\n\"$KIO_BIN\" check\n";
    put("run.sh", script);
    put("workdir/input", "");
    put("expected.stdout", "");
    put("expected.exit", "2");
    put("expected.stderr.grep", "unknown command.*check");
    assert_eq!(p.test(&["list", "goldens"], 0).trim(), id);
    assert!(p.test(&["preview", id], 0).contains("Brush run.sh"));
    let run = |code| {
        let bin = env!("CARGO_BIN_EXE_kio-ci");
        let output = p
            .command(bin)
            .args(["test", "run", id])
            .env("KIO_BIN", bin)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(code), "{text}");
        text
    };
    run(0);
    put("expected.stderr.grep", "not the actual diagnostic");
    assert!(run(1).contains("not the actual diagnostic"));
    let fetch = "# ROUTING: case-binary\nset -eu\ncd workdir\n\"$KIO_BIN\" dep fetch >/dev/null\n\"$KIO_BIN\" check\n";
    put("run.sh", fetch);
    put("expected.stderr.grep", "unknown command.*dep");
    run(0);
    put("expected.stderr.grep", "unknown command.*check");
    assert!(run(1).contains("unknown command \"dep\""));
    put("run.sh", &format!("{script}false\n"));
    assert!(run(1).contains("expected exit 2, got 1"));
    assert_eq!(p.test(&["list", "goldens"], 0).trim(), id);
}

// The CI executable rejects "check" with status 2. Use its actual
// multiline diagnostic to exercise a nonzero child on every platform.
#[test]
fn frontend_verdict_requires_the_right_exit_and_every_diagnostic() {
    let p = Project::new();
    let id = "goldens/02_cli_error/one";
    let put = |name: &str, value: &str| p.put(&format!("test-data/{id}/{name}"), value);
    put("run.check-only", "");
    put("workdir/one.pkg.kio", "");
    put("expected.stdout", "");
    put("expected.exit", "2\n");
    let valid = "  # one literal and two EREs\n  \nunknown command\n^error: .*\"(check|run)\"$\n^Usage:[[:space:]]+kio-ci exec\n";
    put("expected.stderr.grep", valid);
    for wrong in ["02\n", "2\n\n", " 2", "2\r\n"] {
        put("expected.exit", wrong);
        assert!(p.test(&["preview", id], 2).contains("expected.exit"));
    }
    put("expected.exit", "2");
    assert!(p.test(&["list", "goldens"], 0).contains(id));
    assert!(
        p.test(&["preview", id, "--impl-seed=4"], 2)
            .contains("--impl-seed")
    );
    assert!(p.test(&["preview", id], 0).contains("kio check"));
    let run = |code| {
        let bin = env!("CARGO_BIN_EXE_kio-ci");
        let output = p
            .command(bin)
            .args(["test", "run", id])
            .env("KIO_BIN", bin)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(code), "{text}");
        text
    };
    run(0);
    put(
        "expected.stderr.grep",
        &format!("{valid}missing literal\n^Usage: nowhere$\n[broken\n"),
    );
    put("expected.stdout", "stale");
    put("expected.exit", "0\n");
    let errors = run(1);
    for detail in [
        "missing literal",
        "^Usage: nowhere$",
        "git grep failed",
        "stdout mismatch",
        "expected exit 0",
        "actual stderr",
    ] {
        assert!(errors.contains(detail), "{detail}: {errors}");
    }
    assert_eq!(errors.matches("actual stderr:").count(), 1);
    put("expected.stderr.grep", "  # no expressions\n");
    assert!(p.test(&["preview", id], 2).contains("no regex lines"));
}

#[path = "checks/mutation.rs"]
mod mutation;

#[test]
fn reports_are_explicit_and_keep_single_and_bulk_exit_semantics() {
    let project = Project::new();
    let names = [
        "equiv-eval-reachability",
        "fuzz",
        "kio-gen-coverage-delta",
        "mutation",
    ];
    for name in names {
        project.put(
            &format!("ci/reports/{name}.sh"),
            "echo obsolete >> runs\nexit 17\n",
        );
    }
    let runs = project.0.join("runs");
    let listed = project.invoke("report", &["list"], 0);
    assert_eq!(
        listed
            .lines()
            .map(|l| l.split_once('\t').unwrap().0)
            .collect::<Vec<_>>(),
        names
    );
    for rejected in [
        vec!["run"],
        vec!["run", "../mutation"],
        vec!["run", "all", "--timeout=0"],
        vec!["list", "fuzz"],
        vec!["run", "fuzz", "--timeout", "0"],
        vec!["run", "fuzz", "--timeout=-1"],
        vec!["run", "fuzz", "--target=../lex"],
        vec!["run", "fuzz", "--target"],
        vec!["run", "fuzz", "--timeout=1;echo surprise"],
    ] {
        project.invoke("report", &rejected, 2);
    }
    let checks = project.test(&["list"], 0);
    assert!(!checks.contains("equiv-eval-reachability"));
    assert!(!runs.exists());
    let help = project.invoke("report", &["run", "fuzz", "--help"], 0);
    assert!(help.contains("--timeout"));
    assert!(!runs.exists());
    let help = project.invoke("report", &["run", "kio-gen-coverage-delta", "--help"], 0);
    assert!(help.contains("--count") && help.contains("--impls=js,rust"));
    for invalid in ["--impls=js,js", "--impls=swift", "--impls=js@es2020"] {
        project.invoke("report", &["run", "kio-gen-coverage-delta", invalid], 2);
        assert!(!runs.exists());
    }
    project.invoke(
        "report",
        &["run", "kio-gen-coverage-delta", "a b", ";echo surprise", ""],
        2,
    );
    assert!(!runs.exists());
    let output = project.invoke("report", &["run", "all"], 1);
    assert!(
        output.contains(
            "Failed reports: equiv-eval-reachability, fuzz, kio-gen-coverage-delta, mutation"
        ),
        "{output}"
    );
    assert!(!runs.exists());
}

#[test]
fn checkout_commands_use_their_own_debug_builds() {
    let p = Project::new();
    let commands = p.0.join("tools/commands");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tools/commands");
    fs::create_dir_all(&commands).unwrap();
    for (tool, project) in [("kio", "kio-rs"), ("kio-ci", "ci")] {
        let name = if cfg!(windows) {
            format!("{tool}.cmd")
        } else {
            tool.to_owned()
        };
        let launcher = commands.join(&name);
        fs::copy(source.join(name), &launcher).unwrap();
        let run = || {
            Command::new(&launcher)
                .current_dir(&commands)
                .arg("--help")
                .output()
                .unwrap()
        };
        let missing = run();
        assert_eq!(missing.status.code(), Some(127), "{missing:?}");
        assert!(String::from_utf8_lossy(&missing.stderr).contains(&format!("Missing {tool} ")));

        // This binary handles --help under either name. kio-ci itself
        // switches to the compiler proxy when invoked as kio.
        let bin = p.0.join(project).join("target/debug");
        fs::create_dir_all(&bin).unwrap();
        let destination = bin.join(format!("{tool}{}", std::env::consts::EXE_SUFFIX));
        let host = std::path::Path::new(env!("CARGO_BIN_EXE_accept-container"));
        if fs::hard_link(host, &destination).is_err() {
            fs::copy(host, &destination).unwrap();
        }
        let built = run();
        assert!(built.status.success(), "{built:?}");
        assert!(String::from_utf8_lossy(&built.stdout).contains("Usage: accept-container"));
        fs::remove_file(destination).unwrap();
    }
}

#[cfg(unix)]
#[path = "checks/bootstrap.rs"]
mod bootstrap;
#[path = "checks/contrib.rs"]
mod contrib;
#[path = "checks/generated.rs"]
mod generated;
#[cfg(unix)]
#[path = "checks/highlight.rs"]
mod highlight;
#[path = "checks/hygiene.rs"]
mod hygiene;
#[path = "checks/manifests.rs"]
mod manifests;
#[path = "checks/stability.rs"]
mod stability;
#[cfg(unix)]
#[path = "checks/website.rs"]
mod website;

#[test]
fn tracked_macro_copies_and_links_cannot_hide_behind_rerooted_modules() {
    let p = Project::new();
    let run = ["run", "repo-lint/golden-reference-deps"];
    p.shared_pocs();
    for module in ["macro_util", "algebraic_macros", "spine_macros"] {
        p.put(
            &format!("test-data/poc/lib/workdir/src/{module}.kio"),
            module,
        );
    }
    p.put("test-data/poc/lib/workdir/src/match.kio", "original");
    p.put("test-data/poc/lib/workdir/src/derive.kio", "later");
    p.put("test-data/poc/interpreter/derive.kio", "later");
    p.put("test-data/consumer/demo.pkg.kio", "pkg demo;");
    p.put("test-data/consumer/library.dep.kio", "dep library;");
    p.put("test-data/consumer/deps/orig/library/match.kio", "original");
    p.put(
        "test-data/consumer/deps/remapped/library/match.kio",
        "rerooted",
    );
    p.git(&["add", "test-data"]);
    p.put("test-data/last case/derive.kio", "later");
    p.test(&run, 0);
    p.put(
        "test-data/consumer/src/deps/orig/library/match.kio",
        "original",
    );
    p.put(
        "test-data/consumer/deps/orig/undeclared/derive.kio",
        "later",
    );
    p.git(&["add", "test-data"]);
    let text = p.test(&run, 1);
    assert!(
        text.contains("last case") && !text.contains("dyn_load_prime"),
        "{text}"
    );
    assert_eq!(
        text.matches("byte-identical macro copy:").count(),
        3,
        "{text}"
    );
    p.put(
        "test-data/consumer/link",
        "../poc/lib/workdir/src/match.kio",
    );
    p.git(&["add", "test-data/consumer/link"]);
    // Model a Git checkout that materializes a symlink as a regular file.
    let hash = p
        .command("git")
        .args(["hash-object", "-w", "test-data/consumer/link"])
        .output()
        .unwrap();
    assert!(hash.status.success());
    p.git(&[
        "update-index",
        "--cacheinfo",
        "120000",
        std::str::from_utf8(&hash.stdout).unwrap().trim(),
        "test-data/consumer/link",
    ]);
    let text = p.test(&run, 1);
    assert!(
        text.contains("last case") && text.contains("consumer/link"),
        "{text}"
    );
    #[cfg(unix)]
    {
        let path = p.0.join("test-data/consumer/link");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("../poc/lib/workdir/src/match.kio", path).unwrap();
        assert!(p.test(&run, 1).contains("consumer/link"));
    }
}

// The two host failures and frontend failure come from one run. The
// independent repository check passes and must not join either rerun.
#[test]
fn reruns_group_only_failed_cases_with_identical_arguments() {
    let p = Project::new();
    let hosts = ["goldens/00_success/first", "goldens/00_success/last"];
    let front = "goldens/02_usage/solo";
    for name in [hosts[0], hosts[1], front] {
        let put = |path: &str, data: &str| p.put(&format!("test-data/{name}/{path}"), data);
        put("workdir/example.pkg.kio", "build {\n target js {\n }\n}\n");
        put("expected.stderr.ignore", "");
        put("expected.stdout", "intentionally different");
        if name == front {
            put("run.check-only", "");
            put("expected.exit", "2");
        } else {
            put("run.args", "--protocol example");
            put("expected.exit", "0");
        }
    }
    let run = |args: &[&str]| {
        let bin = env!("CARGO_BIN_EXE_kio-ci");
        let output = p
            .command(bin)
            .env("KIO_BIN", bin)
            .env("KIO_RUNNER", bin)
            .args(args)
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{error}");
        error
    };
    let log = run(&[
        "test",
        "run",
        hosts[1],
        BUDGET,
        front,
        hosts[0],
        "--impls=js",
    ]);
    let commands = log
        .lines()
        .filter_map(|s| s.strip_prefix("  kio-ci "))
        .collect::<Vec<_>>();
    assert_eq!(
        commands,
        [
            format!("test run {front}"),
            format!("test run {} {} --impls=js@es2020", hosts[0], hosts[1])
        ],
        "{log}"
    );
    for (cmd, expected) in commands.iter().zip([&[front][..], &hosts[..]]) {
        let replay = run(&cmd.split_whitespace().collect::<Vec<_>>());
        let mut failures = replay
            .lines()
            .filter_map(|s| s.strip_prefix("FAIL "))
            .collect::<Vec<_>>();
        failures.sort_unstable();
        assert_eq!(failures, expected, "{replay}");
    }
}

#[test]
fn toolchain_inspection_is_read_only_and_keeps_ambient_tools_distinct() {
    let p = Project::new();
    let cli = env!("CARGO_BIN_EXE_kio-ci");
    let root = p.0.canonicalize().unwrap();
    let custom = root.join("custom store");
    let query = |args: &[&str], store: Option<&std::path::Path>, status: i32| {
        let mut cmd = p.command(cli);
        cmd.arg("toolchain").args(args);
        if let Some(value) = store {
            cmd.env("KIO_TOOLCHAINS_ROOT", value);
        }
        let out = cmd.output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(status), "{text}");
        text
    };
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let text = query(&["verify", "js", "--environment=node14"], Some(&custom), 1);
        assert!(text.contains("Linux x64"), "{text}");
    }
    let text = query(&["list", "js"], None, 0);
    assert!(
        text.contains(".toolchains")
            && text.contains("es2020")
            && text.contains("node14")
            && text.contains("QuickJS"),
        "{text}"
    );
    assert!(!root.join(".toolchains").exists());
    let text = query(&["list", "ts"], Some(&custom), 0);
    assert!(
        text.contains("custom store") && text.contains("typescript5_0"),
        "{text}"
    );
    assert!(!text.contains("verified ts"), "{text}");
    assert!(query(&["list", "js"], Some("relative".as_ref()), 2).contains("absolute"));
    for bad in [
        &["list", "js,js"][..],
        &["verify", "missing"],
        &["verify", "rust", "--environment=node14"],
        &["list", "js", "--environment=development"],
    ] {
        query(bad, Some(&custom), 2);
    }
    assert!(!custom.exists());
}

#[test]
fn a_source_tree_owns_its_store_and_a_bare_repo_requires_an_override() {
    use kio_ci::toolchain::store;
    let p = Project::new();
    let root = p.0.join("unpacked");
    fs::create_dir_all(root.join("ci/src")).unwrap();
    fs::write(root.join("ci/Cargo.toml"), "").unwrap();
    fs::write(root.join("ci/src/lib.rs"), "").unwrap();
    let mut list = p.command(env!("CARGO_BIN_EXE_kio-ci"));
    list.arg("toolchain").args(["list", "js"]);
    let out = list.current_dir(root.join("ci/src")).output().unwrap();
    assert!(out.status.success(), "{:?}", out);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap()
            .contains("unpacked")
    );
    assert!(!root.join(".toolchains").exists());
    p.git(&["init", "--bare", "-q", "empty.git"]);
    let bare = p.0.join("empty.git");
    assert_eq!(store::checkout(&bare).unwrap(), bare);
    let out = list.current_dir(&bare).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("KIO_TOOLCHAINS_ROOT"));
    let out = list
        .env("KIO_TOOLCHAINS_ROOT", root.join("shared"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out);
    assert!(!root.join("shared").exists());
}

#[test]
fn tool_store_keys_bind_the_selected_environment_and_recipe_not_the_checkout() {
    let p = Project::new();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let base = p.0.join("shared tools");
    let key_with_helpers = |dir: &std::path::Path,
                            store: &std::path::Path,
                            args: &[&str],
                            helpers: Option<&std::path::Path>| {
        let mut command = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        if let Some(path) = helpers {
            command.env("KIO_GENERAL_MISE_DATA_DIR", path);
        }
        let output = command
            .current_dir(dir)
            .env("KIO_TOOLCHAINS_ROOT", store)
            .args(["toolchain", "key"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(
            text.trim_end()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        );
        assert!(!store.exists());
        text
    };
    let key = |dir: &std::path::Path, store: &std::path::Path, args: &[&str]| {
        key_with_helpers(dir, store, args, None)
    };
    let checkout = |dir: &str| {
        let repo = p.0.join(dir);
        for name in [
            ".mise/config.toml",
            ".mise/mise.lock",
            ".mise/config.typescript5_0.toml",
            ".mise/mise.typescript5_0.lock",
            "tools/toolchains/mise.version",
            "tools/toolchains/mise.sha256",
            "ci/bootstrap.ps1",
            "ci/bootstrap.sh",
            "ci/src/toolchain.rs",
            "ci/src/digest.rs",
            "ci/src/toolchain/recipe.rs",
            "ci/Cargo.toml",
            "ci/Cargo.lock",
        ] {
            let to = repo.join(name);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(fixture.join(name), to).unwrap();
        }
        fs::write(repo.join("ci/src/lib.rs"), "").unwrap();
        repo
    };
    let a = checkout("first");
    let b = checkout("second");
    let original = key(&a, &base, &["ts"]);
    let alternate = p.0.join("other helpers");
    let default_helpers = base.join("mise").join("helpers").join(".");
    let with_tool = ["ts", "--helpers=tree-sitter"];
    let tool_key = key(&a, &base, &with_tool);
    assert_eq!(
        tool_key,
        key_with_helpers(&b, &base, &with_tool, Some(&default_helpers))
    );
    assert_eq!(
        original,
        key_with_helpers(&b, &base, &["ts"], Some(&alternate))
    );
    assert_ne!(
        tool_key,
        key_with_helpers(&a, &base, &with_tool, Some(&alternate))
    );
    assert!(!alternate.exists());
    assert_eq!(original, key(&b, &base, &["ts"]));
    assert_ne!(original, key(&b, &base, &["js"]));
    assert_ne!(
        original,
        key(&b, &base, &["ts", "--environment=typescript5_0"])
    );
    assert_ne!(original, key(&a, &p.0.join("other"), &["ts"]));
    fs::write(b.join("unrelated"), "").unwrap();
    assert_eq!(original, key(&b, &base, &["ts"]));
    for name in [
        ".mise/mise.lock",
        ".mise/config.typescript5_0.toml",
        "ci/src/toolchain/recipe.rs",
        "ci/bootstrap.ps1",
        "ci/bootstrap.sh",
        "tools/toolchains/mise.sha256",
    ] {
        let path = b.join(name);
        let old = fs::read(&path).unwrap();
        let mut edited = old.clone();
        edited.push(b'\n');
        fs::write(&path, edited).unwrap();
        assert_ne!(original, key(&b, &base, &["ts"]), "{name}");
        fs::write(path, old).unwrap();
    }
    assert_eq!(original, key(&b, &base, &["ts"]));
}

#[test]
fn tool_plan_reads_current_checkout_with_no_installed_manager() {
    let p = Project::new();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    for name in [
        ".mise/config.toml",
        ".mise/mise.lock",
        ".mise/config.typescript5_0.toml",
        ".mise/mise.typescript5_0.lock",
        "tools/toolchains/mise.version",
        "tools/toolchains/mise.sha256",
        "tools/toolchains/rustup.toml",
        "tools/toolchains/ghcup.toml",
    ] {
        let to = p.0.join(name);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixture.join(name), to).unwrap();
    }
    let store = p.0.join("missing tools");
    let plan = |args: &[&str], status| {
        let output = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .args(["toolchain", "plan"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(!store.exists());
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    let core = plan(&["--core"], 0);
    for (helper, file) in [
        ("lean", "verification/lean/lean-toolchain"),
        ("verus", "verification/verus/verus-version"),
    ] {
        let pin = fs::read_to_string(fixture.join(file)).unwrap();
        let version = pin.trim().trim_start_matches("leanprover/lean4:v");
        let expected = format!("Helper: http:kio-{helper}@{version}");
        assert_eq!(
            core.lines().any(|line| line == expected),
            !cfg!(windows),
            "{core}"
        );
    }
    #[cfg(unix)]
    {
        let refusal = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .env_remove("CI")
            .args(["test", "run", "verify-proofs"])
            .output()
            .unwrap();
        assert_eq!(refusal.status.code(), Some(2), "{refusal:?}");
        let text = String::from_utf8(refusal.stderr).unwrap();
        let command = text
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("./ci/target/debug/kio-ci toolchain install ")
            })
            .expect(&text);
        let recovery = plan(&command.split_whitespace().collect::<Vec<_>>(), 0);
        for tool in ["http:kio-lean", "http:kio-verus"] {
            assert!(recovery.contains(tool), "{recovery}");
        }
        assert!(!text.contains("[y/N]") && !store.exists(), "{text}");
    }
    let current = plan(&["js,ts,python,rust,java,swift,go,haskell"], 0);
    for name in [
        "mise",
        "node",
        "npm:typescript",
        "npm:pyright",
        "python",
        "rustup",
        "rust",
        "maven",
        "java",
        "swift",
        "go",
        "ghcup",
        "ghc",
        "cabal-install",
    ] {
        assert_eq!(
            current
                .lines()
                .filter(|s| s.starts_with(&format!("{name}@")))
                .count(),
            1,
            "{name} in {current}"
        );
    }
    for args in [
        &["ts", "--environment=development", "--for-tests"][..],
        &["ts", "--endpoint=upper"],
        &["ts", "--baseline=v5_0", "--environment=development"],
        &["ts", "--baseline=v5_0", "--endpoint=no"],
        &["ts", "--baseline=missing"],
        &["ts", "--for-tests", "--for-tests"],
        &["ts,js", "--baseline=v5_0"],
        &["--supported-set", "--baseline=v5_0"],
        &["--portability-set", "ts"],
        &["--portability-set", "--supported-set"],
    ] {
        plan(args, 2);
    }
    let selected = plan(&["ts,js,java", "--for-tests"], 0);
    assert_eq!(selected.matches("Environment: ").count(), 2, "{selected}");
    assert!(
        selected.contains("Languages: ts,js,java")
            && selected.contains("Environment: typescript5_0"),
        "{selected}"
    );
    assert!(!selected.contains("node14"));
    let ts = plan(&["ts", "--environment=typescript5_0"], 0);
    assert_eq!(ts, plan(&["ts", "--baseline=v5_0", "--endpoint=lower"], 0));
    let both = plan(&["ts", "--baseline=v5_0", "--endpoint=both"], 0);
    assert!(
        both.contains("Environment: development") && both.contains("Environment: typescript5_0")
    );
    if cfg!(target_os = "macos") {
        assert!(current.contains("python setup is best-effort"))
    }
    assert!(
        ts.contains("npm:typescript@5.0.") && ts.contains("node@"),
        "{ts}"
    );
    fs::write(
        p.0.join(".mise/config.typescript5_0.toml"),
        "[tools]\n\"npm:typescript\" = \"5.0.999\"\n",
    )
    .unwrap();
    assert!(plan(&["ts", "--environment=typescript5_0"], 2).contains("lock"));
    // A bad lower endpoint must prevent starting the valid first group.
    let invalid = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .env("KIO_TOOLCHAINS_ROOT", &store)
        .env("PATH", p.0.join("no-downloader"))
        .args(["toolchain", "install", "ts", "--for-tests"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("lock"),
        "{invalid:?}"
    );
    assert!(!store.exists());
    fs::write(p.0.join(".mise/config.typescript5_0.toml"), "[tools]\n").unwrap();
    assert!(plan(&["ts", "--environment=typescript5_0"], 2).contains("npm:typescript"));
    for args in [
        &["toolchain", "verify", "ts", "--environment=typescript5_0"][..],
        &[
            "exec",
            "--toolchain=ts",
            "--environment=typescript5_0",
            "--",
            "tsc",
            "--version",
        ],
    ] {
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(args)
            .env("KIO_TOOLCHAINS_ROOT", &store)
            .output()
            .unwrap();
        assert_ne!(out.status.code(), Some(0));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("missing npm:typescript pin"),
            "{out:?}"
        );
    }
    assert_eq!(
        current,
        plan(&["js,ts,python,rust,java,swift,go,haskell"], 0)
    );
}

// Host fixtures supply the original build. Share the compiler's warning
// protocol and two cold builds so the same fixtures exercise comparisons.
#[cfg(unix)]
fn golden_compiler(package: &str, commands: &str) -> String {
    let checks = r#"
if test -n "${KIO_DEBUG_CORPUS_WARNING_REPORT:-}"; then
    printf '{"package":"%s","root":"%s","warnings":[],"operational":{}}\n' "$package" "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
fi
case "$*" in
    check) exit 0 ;;
    'debug kio-prime-roundtrip-package '*) cat "$3"; exit 0 ;;
    '--no-cache build __kio_roundtrip_target __kio_roundtrip_prime '*)
        test "$KIO_DEBUG_CORPUS_WARNING_SCOPE" = full
        mkdir __kio_roundtrip_target __kio_roundtrip_prime
        echo direct >__kio_roundtrip_target/value
        cp "$package.pkg.kio" __kio_roundtrip_prime/
        if test -n "${KIO_FIXTURE_COMPARE_TRACE:-}"; then echo direct >>"$KIO_FIXTURE_COMPARE_TRACE"; fi
        exit 0 ;;
    '--no-cache build --ignore-warning '*)
        test "$KIO_DEBUG_CORPUS_WARNING_SCOPE" = operational-only
        mkdir __kio_roundtrip_target
        echo "${KIO_FIXTURE_EMITTED_VALUE:-direct}" >__kio_roundtrip_target/value
        if test -n "${KIO_FIXTURE_COMPARE_TRACE:-}"; then echo prime >>"$KIO_FIXTURE_COMPARE_TRACE"; fi
        exit 0 ;;
esac
"#;
    format!("package={package}\n{checks}\n{commands}")
}

#[cfg(unix)]
#[test]
fn typescript_requires_both_checked_declarations_and_runtime_behavior() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let name = "goldens/00_success/ts_only";
    let put = |file: &str, text: &str| p.put(&format!("test-data/{name}/{file}"), text);
    put("run.args", "--protocol hello --artifact-namespace ts=api");
    put("workdir/demo.pkg.kio", "build {\n target ts {\n }\n}\n");
    put("expected.stdout", "hello\n");
    put("expected.exit", "0\n");
    put("expected.stderr", "");
    put("IS_KIO_PRIME", "");
    put("workdir/out/ts/api.d.ts", "old");
    assert!(
        p.test(&["list", "goldens/00_success"], 0)
            .lines()
            .any(|line| line == name)
    );
    let script = |name: &str, body: &str| {
        let path = p.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    script("node", "echo v24.1.0");
    script(
        "tsc",
        r#"
if test "$1" = --version; then echo 'Version 5.0.777'; exit; fi
test "$1 $2" = '--strict --noEmit'
test "$(cat "$3")" = fresh
echo tsc >> "$TRACE"
if test "$FAULT" = declaration; then echo "bad declaration" >&2; exit 1; fi
"#,
    );
    let compiler = script(
        "kio",
        &golden_compiler(
            "demo",
            r#"
case "$*" in
  "debug build-output-plan ts")
    printf '[{"package_root":"%s","target":"ts","backend":"ts","baseline":"v5_0","output_dir":"%s/out/ts/","namespace":"api"}]\n' "$PWD" "$PWD" ;;
  "build ts")
    mkdir -p out/ts
    echo JS >out/ts/api.js
    if test "$FAULT" != missing; then echo fresh >out/ts/api.d.ts; fi ;;
  *) echo "unexpected $*" >&2; exit 3;;
esac
"#,
        ),
    );
    let runner = script(
        "runner",
        r#"
test "$*" = '--package-name demo --protocol hello --artifact-namespace api out/ts'
test -f out/ts/api.js
echo runtime >> "$TRACE"
if test "$FAULT" = runtime; then echo wrong; else echo hello; fi
"#,
    );
    let trace = p.0.join("events");
    let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
    cmd.env("KIO_BIN", compiler)
        .env("KIO_RUNNER", runner)
        .env(
            "PATH",
            std::env::join_paths([
                p.0.as_path(),
                std::path::Path::new("/usr/bin"),
                std::path::Path::new("/bin"),
            ])
            .unwrap(),
        )
        .env("HOME", &p.0)
        .env("MISE_DATA_DIR", p.0.join("mise"))
        .env("TRACE", &trace)
        .args(["test", "run", name, "--impls=ts@5.0.777"]);
    for (fault, status, expected) in [
        ("", 0, "hello"),
        ("declaration", 1, "bad declaration"),
        ("missing", 1, "api.d.ts"),
        ("runtime", 1, "stdout"),
    ] {
        fs::write(&trace, "").unwrap();
        let out = cmd.env("FAULT", fault).output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(status), "{text}");
        if fault.is_empty() {
            assert_eq!(fs::read_to_string(&trace).unwrap(), "tsc\nruntime\n");
            assert!(
                text.contains("5.0.777")
                    && text.contains("QuickJS (es2020)")
                    && text.contains("v5_0"),
                "{text}"
            );
        } else {
            assert!(text.contains(expected), "{text}");
        }
        assert_eq!(
            fs::read_to_string(
                p.0.join("test-data")
                    .join(name)
                    .join("workdir/out/ts/api.d.ts")
            )
            .unwrap(),
            "old"
        );
    }
    let link = p.0.join("test-data").join(name).join("workdir/escape");
    for source in [trace.as_path(), p.0.as_path()] {
        std::os::unix::fs::symlink(source, &link).unwrap();
        fs::write(&trace, "").unwrap();
        let out = cmd.env("FAULT", "").output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("outside test-data"),
            "{out:?}"
        );
        assert_eq!(fs::read_to_string(&trace).unwrap(), "");
        fs::remove_file(&link).unwrap();
    }
    fs::remove_file(p.0.join("test-data").join(name).join("run.args")).unwrap();
    fs::remove_file(p.0.join("test-data").join(name).join("expected.stderr")).unwrap();
    put("expected.stderr.ignore", "");
    put("COMPARE_KIO_PRIME", "");
    put("expected.stdout", "");
    fs::copy(p.0.join("kio"), p.0.join("kio-prime")).unwrap();
    cmd.env_remove("KIO_RUNNER");
    for (fault, expected) in [("", 0), ("declaration", 1)] {
        fs::write(&trace, "").unwrap();
        let out = cmd.env("FAULT", fault).output().unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        assert_eq!(fs::read_to_string(&trace).unwrap(), "tsc\n");
    }
}

#[cfg(unix)]
#[test]
fn external_host_uses_the_selected_tool_and_checks_its_result() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let name = "goldens/00_success/go_only";
    let put = |file: &str, text: &str| p.put(&format!("test-data/{name}/{file}"), text);
    put("run.args", "--protocol example");
    put("input.stdin", "witness\n");
    put("expected.stdout", "witness\n");
    put("expected.stderr", "");
    put("expected.exit", "0");
    put("IS_KIO_PRIME", "");
    put("workdir/demo.pkg.kio", "build {\n target go {\n }\n}\n");
    let exe = |name: &str, body: &str| {
        let path = p.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    exe(
        "go",
        r#"test "$1" = version && echo 'go version go1.27.987 test'"#,
    );
    let kio = exe(
        "kio",
        &golden_compiler(
            "demo",
            r#"
case "$*" in
 "debug build-output-plan go") printf '[{"package_root":"%s","target":"go","backend":"go","baseline":"v1_27","output_dir":"%s/out/go/","namespace":"demo"}]\n' "$PWD" "$PWD" ;;
 "build go")
   mkdir -p out/go
   if test -f out/go/package && test "$FAULT" = rebuild; then exit 40; fi
   echo result >out/go/package ;;
 *) exit 7 ;;
esac"#,
        ),
    );
    let runner = exe(
        "runner",
        r#"
test "$*" = '--package-name demo --protocol example out/go'
test "$(cat out/go/package)" = result
test "$GOENV" = off
test "$GOTOOLCHAIN" = local
test "$(go version)" = 'go version go1.27.987 test'
echo "$KIO_TEST_RUNNER_BUILD_CACHE_DIR" >"$TRACE"
if test -z "$OBSERVE"; then
   test "$KIO_TEST_RUNNER_BUILD_CACHE_SIZE" = 4096
   mkdir -p "$KIO_TEST_RUNNER_BUILD_CACHE_DIR"
   echo run >>"$KIO_TEST_RUNNER_BUILD_CACHE_DIR/runs"
fi
if test -n "$OBSERVE"; then
   echo run >>"$TRACE.count"
   root=$KIO_TEST_RUNNER_BUILD_CACHE_DIR/go/v1/go-test/bin/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
   if test -d "$root"; then
      case "$FAULT" in
        status) cat; exit 2 ;;
        stderr) echo unexpected >&2 ;;
        stdout) echo changed; exit ;;
      esac
   elif test -z "${KIO_TEST_RUNNER_CACHE_DISABLE:-}"; then
      mkdir -p "$root"
      : >"$root/meta.json"
      if test "$FAULT" != empty; then echo compiled >"$root/bin"; fi
   fi
fi
if test "$FAULT" = wrong; then echo wrong; else cat; fi
"#,
    );
    let trace = p.0.join("trace");
    let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
    cmd.env("KIO_BIN", kio)
        .env("KIO_RUNNER", runner)
        .env(
            "PATH",
            std::env::join_paths([
                p.0.as_path(),
                std::path::Path::new("/usr/bin"),
                std::path::Path::new("/bin"),
            ])
            .unwrap(),
        )
        .env("HOME", &p.0)
        .env("MISE_DATA_DIR", p.0.join("mise"))
        .env("GOENV", "must be overridden")
        .env("OBSERVE", "")
        .env("TRACE", &trace)
        .env("XDG_CACHE_HOME", p.0.join("xdg"))
        .env("KIO_TEST_RUNNER_BUILD_CACHE_SIZE", "4K")
        .args(["test", "run", name, "--impls=go@1.27.987"]);
    for (fault, status) in [("", 0), ("wrong", 1)] {
        let out = cmd.env("FAULT", fault).output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        let path = fs::read_to_string(&trace).unwrap();
        let partition = p.0.join("xdg/kio/goldens/go/v1_27/local/1.27.987");
        assert_eq!(std::path::Path::new(path.trim()), partition);
        let expected = if status == 0 { "run\n" } else { "run\nrun\n" };
        assert_eq!(
            fs::read_to_string(partition.join("runs")).unwrap(),
            expected
        );
        if status == 0 {
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("go 1.27.987 (v1_27)"),
                "{out:?}"
            );
        } else {
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("stdout mismatch"),
                "{out:?}"
            );
        }
    }
    let status = cmd
        .env("FAULT", "")
        .arg("--cache-base=custom store")
        .output()
        .unwrap();
    assert!(status.status.success(), "{status:?}");
    let custom = p.0.join("custom store/go/v1_27/local/1.27.987/runs");
    assert_eq!(fs::read_to_string(&custom).unwrap(), "run\n");
    put("CACHE_HIT_ON_RERUN", "");
    cmd.env("OBSERVE", "1")
        .env("KIO_TEST_RUNNER_CACHE_DISABLE", "1");
    for (fault, status, diagnostic) in [
        ("empty", 1, "no artifact"),
        ("rebuild", 1, "rebuild"),
        ("status", 1, "exit"),
        ("stdout", 1, "stdout"),
        ("stderr", 1, "stderr"),
        ("", 0, "warm"),
    ] {
        fs::write(trace.with_extension("count"), "").unwrap();
        let out = cmd.env("FAULT", fault).output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(status), "{fault}: {text}");
        assert!(text.contains(diagnostic), "{fault}: {text}");
        let path = fs::read_to_string(&trace).unwrap();
        let cache = std::path::Path::new(path.trim());
        assert!(!cache.exists(), "{path}");
        // All hosts for this case share an ordinal and can run concurrently.
        assert!(cache.ends_with("replay-go-0/cache"), "{path}");
        if status == 0 {
            assert_eq!(
                fs::read_to_string(trace.with_extension("count")).unwrap(),
                "run\nrun\nrun\n"
            );
        }
    }
    assert_eq!(fs::read_to_string(&custom).unwrap(), "run\n");
}

#[cfg(unix)]
#[test]
fn multiple_hosts_share_setup_and_retry_only_the_failed_assignment() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let name = "goldens/00_success/two";
    let put = |path: &str, data: &str| p.put(&format!("test-data/{name}/{path}"), data);
    put("run.args", "--protocol hello");
    put(
        "workdir/example.pkg.kio",
        "build {\n target js {\n }\n target go {\n }\n}\n",
    );
    put("workdir/foo.dep.kio", "");
    put("expected.stdout", "hi");
    put("expected.stderr", "");
    put("expected.exit", "0");
    let exe = |name: &str, body: &str| {
        let f = p.0.join(name);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
        f
    };
    exe("go", "echo 'go version go1.27.998 test'");
    let kio = exe(
        "demo-kio",
        &golden_compiler(
            "example",
            r#"
echo "$*" >> "$TRACE"
case "$*" in
 "debug build-output-plan "*)
   if test "$3" = go; then baseline=v1_27; else baseline=es2020; fi
   printf '[{"package_root":"%s","target":"%s","backend":"%s","baseline":"%s","output_dir":"%s/out/%s/","namespace":"example"}]\n' "$PWD" "$3" "$3" "$baseline" "$PWD" "$3" ;;
 "dep fetch"|"test") ;;
 "build "*) mkdir -p "out/$2"; echo data >"out/$2/result";;
 *) exit 3 ;;
esac
"#,
        ),
    );
    exe(
        "cargo",
        r#"test "$1 $2" = 'build --target-dir'
test "$4 $5" = '--no-default-features --features'
test "$KIO_CI_SCHEDULE_HELD" = work,cargo,compiler
test -x "$3/debug/kio-test-runner-$6"
"#,
    );
    for host in ["go", "js"] {
        let path = format!("ci/infra/kio-test-runner-rs/target/debug/kio-test-runner-{host}");
        exe(
            &path,
            &format!(
                "test -f out/{host}/result\necho {host} >> \"$TRACE\"\nif test \"$FAIL\" = {host}; then echo wrong; else echo hi; fi"
            ),
        );
    }
    let trace = p.0.join("calls");
    let trial = |args: &[&str], status: i32| {
        fs::write(&trace, "").unwrap();
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_BIN", &kio)
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .env("HOME", &p.0)
            .env("MISE_DATA_DIR", p.0.join("mise"))
            .env(
                "PATH",
                std::env::join_paths([
                    p.0.as_path(),
                    std::path::Path::new("/usr/bin"),
                    std::path::Path::new("/bin"),
                ])
                .unwrap(),
            )
            .env("TRACE", &trace)
            .env("FAIL", "go")
            .arg("test")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(status), "{result:?}");
        String::from_utf8(result.stdout).unwrap() + &String::from_utf8(result.stderr).unwrap()
    };
    let output = trial(
        &[
            "run",
            name,
            "--impls=go@1.27.998,js",
            "--all-impls",
            "--no-live",
        ],
        1,
    );
    let calls = fs::read_to_string(&trace).unwrap();
    for expected in ["dep fetch", "test", "build go", "build js", "js", "go"] {
        assert_eq!(
            calls.lines().filter(|line| *line == expected).count(),
            1,
            "{calls}"
        );
    }
    assert!(
        output.contains(&format!("kio-ci test run {name} --impls=go@1.27.998")),
        "{output}"
    );
    let preview = [
        "preview",
        name,
        "--impls=go@1.27.998,js",
        "--sample-impls",
        "--impl-seed=8",
    ];
    let pick = trial(&preview, 0);
    assert_eq!(pick.matches("kio build ").count(), 1, "{pick}");
    assert_eq!(pick, trial(&preview, 0));
    trial(&["preview", name, "--discover-impls", "--pinned-impls"], 2);
    trial(&["preview", name, "--sample-impls", "--all-impls"], 2);
    trial(&["preview", name, "--impls=js,go@1.27.997"], 2);
    assert!(fs::read_to_string(&trace).unwrap().is_empty());

    // A library reuses the selected targets without invoking either
    // runner, fetching a dependency, or comparing program output.
    fs::remove_dir_all(p.0.join("ci/infra/kio-test-runner-rs/target/debug")).unwrap();
    let missing = trial(&["run", name, "--impls=js"], 2);
    assert!(missing.contains("build the js runner"), "{missing}");
    fs::remove_file(p.0.join(format!("test-data/{name}/run.args"))).unwrap();
    put("COMPARE_KIO_PRIME", "");
    put("expected.stdout", "");
    fs::copy(&kio, p.0.join("kio-prime")).unwrap();
    let source = fs::read_to_string(&kio).unwrap();
    fs::write(
        &kio,
        source.replace(
            r#""dep fetch"|"test") ;;"#,
            r#""dep fetch"|"test") exit 50 ;;"#,
        ),
    )
    .unwrap();
    let failed = trial(&["run", name, "--impls=go@1.27.998,js", "--all-impls"], 1);
    assert!(failed.contains("2 checks finished, 2 failed"), "{failed}");
    assert_eq!(
        fs::read_to_string(&trace).unwrap(),
        "test
"
    );
    fs::write(&kio, &source).unwrap();
    for prime in [false, true] {
        if prime {
            fs::remove_file(p.0.join(format!("test-data/{name}/expected.stderr"))).unwrap();
            put("expected.stderr.ignore", "");
            put("IS_KIO_PRIME", "");
        }
        let log = trial(&["run", name, "--impls=go@1.27.998,js", "--all-impls"], 0);
        assert!(log.contains("2 checks finished, 0 failed"), "{log}");
        let calls = fs::read_to_string(&trace).unwrap();
        for target in ["js", "go"] {
            assert_eq!(
                calls
                    .lines()
                    .filter(|s| *s == format!("build {target}"))
                    .count(),
                1,
                "{calls}"
            );
        }
        assert_eq!(
            calls.lines().filter(|s| *s == "test").count(),
            usize::from(!prime),
            "{calls}"
        );
        assert!(
            !calls
                .lines()
                .any(|s| matches!(s, "dep fetch" | "go" | "js"))
        );
        assert!(!p.0.join(format!("test-data/{name}/workdir/out")).exists());
    }
    fs::write(&kio, source.replace("mkdir -p", "exit 40; mkdir -p")).unwrap();
    let failed = trial(&["run", name, "--impls=js"], 1);
    assert!(
        failed.contains("build js failed") && failed.contains("40"),
        "{failed}"
    );
}

#[test]
fn law_cases_need_no_host_and_verify_the_whole_report() {
    let p = Project::new();
    let name = "goldens/00_success/laws";
    let put = |file: &str, data: &str| p.put(&format!("test-data/{name}/{file}"), data);
    put("workdir/demo.pkg.kio", "pkg demo;\n");
    put(
        "workdir/src/laws.kio",
        "mod laws;\nequiv unit() { (); (); }\n",
    );
    put("run.test-only", "");
    put("expected.exit", "0");
    put("expected.stderr", "");
    put("expected.stdout", "pass equiv first\npass equiv second\n");
    let args = ["preview", name];
    let plan = p.test(&args, 0);
    assert_eq!(plan.matches("kio test").count(), 1, "{plan}");
    assert!(!plan.contains("kio build"), "{plan}");
    assert!(p.test(&["list", "goldens"], 0).lines().any(|s| s == name));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = p.0.join("compiler");
        let run = |script: &str, code| {
            fs::write(
                &fake,
                format!(
                    "#!/bin/sh\nset -eu\n{}",
                    golden_compiler("demo", &format!("test \"$*\" = test\n{script}\n"))
                ),
            )
            .unwrap();
            fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
            let out = p
                .command(env!("CARGO_BIN_EXE_kio-ci"))
                .env("KIO_BIN", &fake)
                .args(["test", "run", name, "--no-history"])
                .output()
                .unwrap();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.status.code(), Some(code), "{text}");
            text
        };
        run("echo pass equiv first; echo pass equiv second", 0);
        assert!(run("echo pass equiv first", 1).contains("stdout"));
        put("expected.stdout", "no equiv blocks found\n");
        assert!(run("echo no equiv blocks found", 1).contains("did not report"));
        assert!(run("echo boom >&2; exit 50", 1).contains("50"));
    }
    put("IS_KIO_PRIME", "");
    assert!(p.test(&args, 2).contains("IS_KIO_PRIME"));
    fs::remove_file(p.0.join(format!("test-data/{name}/IS_KIO_PRIME"))).unwrap();
    let compile = "golden-compile/laws";
    let listed = || p.test(&["list", "golden-compile"], 0);
    let manifest = "workdir/demo.pkg.kio";
    put(manifest, "build {\n target js {\n }\n}\n");
    assert_eq!(listed().trim(), format!("{compile}\tRun(Test)"));
    fs::remove_file(p.0.join("test-data/meta/goldens.toml")).unwrap();
    assert!(
        p.test(&["list", "golden-compile"], 2)
            .contains("goldens.toml")
    );
    p.put(
        "test-data/meta/goldens.toml",
        "loader-smoke = ['a']\ncache-isolation = 'b'\nrust-output = ['c']\n",
    );
    assert!(
        p.test(&["list", "golden-compile"], 2)
            .contains("compare-kio-prime")
    );
    p.comparison_index("missing");
    assert!(
        p.test(&["list", "golden-compile"], 2)
            .contains("missing compare-kio-prime input")
    );
    assert!(
        p.test(&["preview", "goldens", "--impls=js"], 2)
            .contains("missing compare-kio-prime input")
    );
    p.comparison_index("laws");
    assert_eq!(listed().trim(), format!("{compile}\tRun(TestAndBuild)"));
    let build = p.test(&["preview", compile], 0);
    assert!(
        build.contains("kio test then kio build js") && !build.contains("compare direct"),
        "{build}"
    );
    assert!(!p.test(&args, 0).contains("kio build"));
    put(manifest, "build {\n target rust {\n }\n}\n");
    assert_eq!(listed().trim(), format!("{compile}\tSkip(TargetAbsent)"));
    assert!(p.test(&["preview", compile], 2).contains("TargetAbsent"));
    let fallback = p.test(&["preview", "goldens", "--impls=js"], 0);
    assert!(
        fallback.contains("kio test") && !fallback.contains("compare direct"),
        "{fallback}"
    );
    p.test(&["preview", name, "--impls=js", "--compare-kio-prime"], 2);
    put(manifest, "pkg demo;\n");
    assert!(p.test(&["list", "golden-compile"], 2).contains("target"));
    fs::remove_file(p.0.join(format!("test-data/{name}/run.test-only"))).unwrap();
    put("COMPARE_KIO_PRIME", "");
    assert!(p.test(&args, 2).contains("target"));
}

#[test]
fn comparison_cases_select_builds_without_promising_host_execution() {
    let p = Project::new();
    let name = "goldens/00_success/lib";
    let put = |file: &str, data: &str| p.put(&format!("test-data/{name}/{file}"), data);
    put("COMPARE_KIO_PRIME", "");
    put(
        "workdir/demo.pkg.kio",
        "build {
 target js {
 }
}
",
    );
    put("expected.exit", "0");
    put("expected.stderr.ignore", "");
    put("expected.stdout", "");
    assert!(p.test(&["list", "goldens"], 0).lines().any(|s| s == name));
    let preview = || p.test(&["preview", name, "--impls=js"], 0);
    let plan = preview();
    assert!(plan.contains("kio test then kio build js"), "{plan}");
    assert!(plan.contains("compare direct and Kio′ output"), "{plan}");
    assert!(!plan.contains("QuickJS"));
    put("IS_KIO_PRIME", "");
    let prime = preview();
    assert!(
        !prime.contains("kio test") && prime.contains("compare direct"),
        "{prime}"
    );
    let direct = p.test(&["preview", "kio-prime/00_success/lib"], 0);
    assert!(
        direct.contains("kio-prime build js") && direct.contains("compare direct"),
        "{direct}"
    );
    let compile = p.test(&["preview", "golden-compile/lib"], 0);
    assert!(
        compile.contains("kio build js") && !compile.contains("compare direct"),
        "{compile}"
    );
    p.test(&["preview", name, "--impls=rust"], 2);
}

#[cfg(unix)]
#[test]
fn a_named_source_check_asserts_the_warning_report_in_one_pass() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let name = "goldens/00_success/demo";
    let put = |path: &str, data: &str| p.put(&format!("test-data/{name}/{path}"), data);
    put("workdir/demo.pkg.kio", "pkg demo;\n");
    put("run.check-only", "");
    put("expected.exit", "0");
    put("expected.stdout", "");
    put("expected.stderr.ignore", "");
    put(
        "expected.warnings.json",
        r#"{"demo":{"reason":"The example includes a private declaration.","source":[["src/main.kio","UnusedPrivateDeclaration",3,4,"f"]]}}"#,
    );
    let compiler = p.0.join("compiler");
    fs::write(
        &compiler,
        format!(
            "#!/bin/sh\nset -eu\necho invoked >> \"$TRACE\"\n{}",
            golden_compiler("demo", "exit 2")
        ),
    )
    .unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    let trace = p.0.join("trace");
    let result = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .args(["test", "run", "--no-history", name])
        .env("KIO_BIN", &compiler)
        .env("TRACE", &trace)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("warning set differs"),
        "{result:?}"
    );
    assert_eq!(fs::read_to_string(&trace).unwrap(), "invoked\n");

    // An error in the consumer cannot produce the library's warning report.
    put("expected.exit", "12");
    put("library/demo.pkg.kio", "pkg demo;\n");
    fs::rename(
        p.0.join(format!("test-data/{name}/workdir/demo.pkg.kio")),
        p.0.join(format!("test-data/{name}/workdir/app.pkg.kio")),
    )
    .unwrap();
    put("workdir/app.pkg.kio", "pkg app;\n");
    fs::write(&trace, "").unwrap();
    fs::write(&compiler,r#"#!/bin/sh
set -eu
echo "${PWD##*/}" >> "$TRACE"
if test "${PWD##*/}" = workdir; then exit 12; fi
printf '{"package":"demo","root":"%s","warnings":[{"path":"src/main.kio","kind":"UnusedPrivateDeclaration","span":{"start":3,"end":4},"declaration":"f"}],"operational":{}}\n' "$PWD" > "$KIO_DEBUG_CORPUS_WARNING_REPORT"
"#).unwrap();
    let output = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .args(["test", "run", "--no-history", name])
        .env("KIO_BIN", &compiler)
        .env("TRACE", &trace)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(trace).unwrap(), "workdir\nlibrary\n");
}

#[cfg(unix)]
#[test]
fn named_programs_and_indexed_laws_compare_once_when_requested_or_required() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let name = "goldens/00_success/demo";
    let put = |path: &str, text: &str| p.put(&format!("test-data/{name}/{path}"), text);
    put(
        "workdir/demo.pkg.kio",
        "pkg demo;\nbuild {\n target js {\n }\n}\n",
    );
    put(
        "workdir/src/demo.kio",
        "mod demo;\nequiv unit() { (); (); }\n",
    );
    put("run.args", "--protocol hello");
    put("expected.stdout", "hello\n");
    put("expected.stderr", "");
    put("expected.exit", "0");
    let executable = |file: &str, body: &str| {
        p.put(file, &format!("#!/bin/sh\nset -eu\n{body}\n"));
        let path = p.0.join(file);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let compiler = executable(
        "kio",
        &golden_compiler(
            "demo",
            r#"
case "$*" in
    'fmt --check workdir') echo fmt >>"$TRACE" ;;
    test) echo test >>"$TRACE"; echo pass equiv unit ;;
    'debug build-output-plan js')
        printf '[{"package_root":"%s","target":"js","backend":"js","baseline":"es2020","output_dir":"%s/out/js/"}]\n' "$PWD" "$PWD" ;;
    'build js') echo build >>"$TRACE"; mkdir -p out/js ;;
    *) echo "unexpected $*" >&2; exit 3 ;;
esac
"#,
        ),
    );
    let runner = executable("runner", r#"echo run >>"$TRACE"; echo hello"#);
    let prime = executable("prime", &golden_compiler("demo", "exit 19"));
    let trace = p.0.join("trace");
    let absent = p.0.join("not-installed");
    let trial = |args: &[&str], events: &str, mismatch: bool| {
        fs::write(&trace, "").unwrap();
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        if events.contains("prime") {
            cmd.env("KIO_PRIME_BIN", &prime);
        }
        let out = cmd
            .args(["test", "run", "--no-history"])
            .args(args)
            .env("TRACE", &trace)
            .env("KIO_FIXTURE_COMPARE_TRACE", &trace)
            .env(
                "KIO_FIXTURE_EMITTED_VALUE",
                if mismatch { "different" } else { "direct" },
            )
            .env("KIO_BIN", &compiler)
            .env(
                "KIO_RUNNER",
                if events.contains("run") {
                    &runner
                } else {
                    &absent
                },
            )
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(i32::from(mismatch)),
            "{args:?}: {out:?}"
        );
        let calls = fs::read_to_string(&trace).unwrap();
        assert_eq!(
            calls.lines().collect::<Vec<_>>().join(" "),
            events,
            "{args:?}: {out:?}"
        );
        String::from_utf8(out.stderr).unwrap()
    };
    let js = "--impls=js";
    let compare = "--compare-kio-prime";
    trial(&[name, js], "test build run", false);
    trial(&[name, js, "--also-lint"], "fmt test build run", false);
    trial(&[name, js, compare], "test build run direct prime", false);
    put("COMPARE_KIO_PRIME", "");
    let failure = trial(&[name, js], "test build run direct prime", true);
    assert!(failure.contains("Kio′ output differs"), "{failure}");
    trial(&[name, js, compare], "test build run direct prime", false);
    trial(&[name, "--lint-only"], "fmt", false);
    let case = p.0.join("test-data").join(name);
    fs::remove_file(case.join("run.args")).unwrap();
    put("expected.stdout", "pass equiv unit\n");
    trial(&[name, js], "test build direct prime", false);
    fs::remove_file(case.join("COMPARE_KIO_PRIME")).unwrap();
    put("run.test-only", "");
    trial(&["goldens", js], "fmt test", false);
    p.comparison_index("demo");
    trial(&[name], "test", false);
    trial(&["golden-compile/demo"], "test build", false);
    trial(&[name, js, compare], "test build direct prime", false);
    let failed = trial(&["goldens", js], "fmt test build direct prime", true);
    let retry = failed
        .lines()
        .find(|s| s.contains("kio-ci test run"))
        .unwrap();
    for arg in [name, "--also-lint", compare] {
        assert!(retry.split_whitespace().any(|s| s == arg), "{failed}");
    }
    assert!(
        !retry.contains("[suite]") && !retry.contains("[lint]"),
        "{failed}"
    );
    let args = retry
        .split_whitespace()
        .skip(3)
        .filter(|s| *s != "--no-history")
        .collect::<Vec<_>>();
    trial(&args, "fmt test build direct prime", false);
}

#[test]
fn negative_golden_plans_stop_at_the_verdict_phase() {
    let p = Project::new();
    for (bucket, code, prime, last) in [
        ("14_type_error", 14, true, "kio build js"),
        ("15_macro_error", 15, false, "kio test"),
        ("40_build_error", 40, false, "kio build js"),
        ("50_test_failure", 50, false, "kio test"),
        ("90_runtime_exit", 1, false, "QuickJS"),
    ] {
        let name = format!("goldens/{bucket}/bad");
        let put = |path: &str, value: &str| p.put(&format!("test-data/{name}/{path}"), value);
        put("run.args", "");
        put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
        put("expected.exit", &code.to_string());
        put("expected.stdout", "");
        put("expected.stderr.ignore", "");
        if prime {
            put("IS_KIO_PRIME", "");
        }
        let list = p.test(&["list", "goldens"], 0);
        assert!(list.lines().any(|s| s == name), "{list}");
        let plan = p.test(&["preview", &name, "--impls=js"], 0);
        assert!(plan.contains(last), "{plan}");
        assert_eq!(plan.contains("QuickJS"), last == "QuickJS", "{plan}");
        assert_eq!(plan.contains("kio build js"), last != "kio test", "{plan}");
        assert_eq!(plan.contains("kio test"), !prime, "{plan}");
    }
}

#[cfg(unix)]
#[test]
fn negative_golden_checks_status_and_streams_of_the_right_process() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let exe = |name: &str, body: &str| {
        p.put(name, &format!("#!/bin/sh\nset -eu\n{body}\n"));
        let path = p.0.join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let compiler = exe(
        "compiler",
        &golden_compiler(
            "demo",
            r#"
echo "$1" >> "$TRACE"
case "$1" in
 debug)
   printf '[{"package_root":"%s","target":"js","backend":"js","baseline":"es2020","output_dir":"%s/out/js/"}]\n' "$PWD" "$PWD" ;;
 "$FAIL")
   printf 'first\n'
   printf 'second\n' >&2
   exit "$CODE" ;;
 build) mkdir -p out/js ;;
esac
"#,
        ),
    );
    let runner = exe(
        "runner",
        r#"
echo run >> "$TRACE"
printf 'first\n'
printf 'second\n' >&2
exit "$CODE"
"#,
    );
    let trace = p.0.join("trace");
    for (bucket, code, phase, expected) in [
        ("50_test_failure", "50", "test", "dep\ntest\n"),
        ("14_type_error", "14", "build", "dep\nbuild\n"),
        (
            "90_runtime_exit",
            "1",
            "run",
            "dep\ntest\ndebug\nbuild\nrun\n",
        ),
    ] {
        let name = format!("goldens/{bucket}/negative");
        let put = |path: &str, value: &str| p.put(&format!("test-data/{name}/{path}"), value);
        put("run.args", "");
        put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
        put("workdir/input.dep.kio", "");
        if phase == "build" {
            put("IS_KIO_PRIME", "");
        }
        put("expected.exit", code);
        let (stdout, stderr) = if phase == "test" {
            ("", "first\nsecond")
        } else {
            ("first", "second")
        };
        put("expected.stdout", stdout);
        put("expected.stderr", stderr);
        let trial = |fail: &str, actual: &str, status| {
            fs::write(&trace, "").unwrap();
            let result = p
                .command(env!("CARGO_BIN_EXE_kio-ci"))
                .env("KIO_BIN", &compiler)
                .env(
                    "KIO_RUNNER",
                    if phase == "run" {
                        runner.clone()
                    } else {
                        trace.with_extension("absent")
                    },
                )
                .env("TRACE", &trace)
                .env("FAIL", fail)
                .env("CODE", actual)
                .args(["test", "run", &name, "--impls=js", "--no-history"])
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(status), "{result:?}");
            fs::read_to_string(&trace).unwrap()
        };
        assert_eq!(trial(phase, code, 0), expected);
        assert_eq!(trial(phase, "2", 1), expected);
        put("expected.stdout", "wrong");
        assert_eq!(trial(phase, code, 1), expected);
        put("expected.stdout", stdout);
        put("expected.stderr", "wrong");
        assert_eq!(trial(phase, code, 1), expected);
        put("expected.stderr", stderr);
        assert_eq!(trial("dep", code, 1), "dep\n");
        if phase == "run" {
            assert_eq!(trial("build", code, 1), "dep\ntest\ndebug\nbuild\n");
        } else {
            assert_eq!(trial("never", code, 1), expected);
        }
    }
}

#[test]
fn poc_checks_the_library_separately_from_its_scripted_demo() {
    let p = Project::new();
    p.put(
        "test-data/meta/poc.tsv",
        "macro-library\tdemo1\ndynamic-loader\tdemo2\n",
    );
    p.put("test-data/poc/README.md", "");
    for i in 0..11 {
        let put = |path: &str, text: &str| p.put(&format!("test-data/poc/demo{i}/{path}"), text);
        put("workdir/library.pkg.kio", "build {\n target js {\n }\n}\n");
        put("workdir/demo/example.pkg.kio", "");
        put("expected.exit", if i == 0 { "0" } else { "0\n" });
        put("expected.stdout", "");
        put("expected.stderr", "");
        put("run.sh", "cd workdir/demo\ntrue\n");
    }
    let list = p.test(&["list", "poc"], 0);
    assert_eq!(list.lines().count(), 11);
    let preview = |args: &[&str]| {
        let mut command = vec!["preview", "poc", "--impls=js"];
        command.extend_from_slice(args);
        p.test(&command, 0)
    };
    let all = preview(&[]);
    assert_eq!(all.matches("Brush run.sh").count(), 11, "{all}");
    let draw = preview(&["--case-coverage=poc:1", "--case-seed=poc"]);
    for marker in [
        "Brush run.sh",
        "compare direct and Kio′ output",
        "kio build js",
    ] {
        assert_eq!(draw.matches(marker).count(), 1, "{draw}");
    }
    for marker in [
        "kio fmt --check",
        "check dependency trees",
        "check IS_KIO_PRIME",
    ] {
        assert_eq!(draw.matches(marker).count(), 11, "{draw}");
    }
    let source = p.test(&["preview", "poc/demo1", "--lint-only"], 0);
    assert!(source.contains("check compiler warnings") && !source.contains("Brush"));
    let one = ["preview", "poc/demo1", "--impls=js"];
    p.put("test-data/poc/demo0/expected.exit", "50\n");
    p.test(&one, 2);
    p.put("test-data/poc/demo0/expected.exit", "0\n");
    p.put("test-data/poc/demo1/workdir/ambiguous.pkg.kio", "");
    p.test(&one, 2);
    fs::remove_file(p.0.join("test-data/poc/demo1/workdir/ambiguous.pkg.kio")).unwrap();
    p.test(&one, 0);
    p.put("test-data/poc/orphan/run.sh", "");
    p.test(&one, 2);
}

#[test]
fn castle_and_compile_draws_keep_independent_limits_and_the_same_seed() {
    let p = Project::new();
    p.put("test-data/castles/README.md", "");
    for root in ["goldens/00_success", "castles"] {
        for i in 0..12 {
            let put =
                |file: &str, data: &str| p.put(&format!("test-data/{root}/demo{i}/{file}"), data);
            put("README.md", "");
            put("run.args", "");
            put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
            put("expected.exit", "0");
            put("expected.stdout", "");
            put("expected.stderr", "");
        }
    }
    let id = "castles/demo1";
    let list = p.test(&["list", "castles"], 0);
    assert_eq!(list.lines().count(), 12);
    assert!(list.lines().any(|l| l == id));
    let seed = "--case-seed=same";
    let preview = |args: &[&str]| {
        let mut cmd = vec!["preview", "--impls=js"];
        cmd.extend_from_slice(args);
        p.test(&cmd, 0)
    };
    let names = |s: &str, prefix: &str| {
        s.lines()
            .filter(|l| l.starts_with(prefix))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let castles = |s: &str| {
        names(s, "castles/")
            .into_iter()
            .filter(|l| !l.contains(" [lint]\t"))
            .collect::<Vec<_>>()
    };
    let shown = p.test(&["profile", "show", "macos-ci"], 0);
    assert_eq!(
        shown.trim(),
        "kio-ci test run scheduler-self-test scheduler-tests compiler-tests castle-contract-selftest kiodoc docs/package lsp-tests golden-compile --case-coverage=golden-compile:100 castles --case-coverage=castles:5 --impls=js,ts,rust,swift --all-impls --impl-version=upper"
    );
    for (file, text) in [
        ("expected.exit", "0"),
        ("expected.stdout", ""),
        ("expected.stderr", ""),
        ("run.doc-check", ""),
    ] {
        p.put(&format!("test-data/kiodoc-cases/one/{file}"), text);
    }
    let mac = "--profile=macos-ci";
    let expanded = p.test(
        &[
            "preview",
            "scheduler-self-test",
            "scheduler-tests",
            "compiler-tests",
            "castle-contract-selftest",
            "kiodoc",
            "docs/package",
            "lsp-tests",
            "golden-compile",
            "--case-coverage=golden-compile:100",
            "castles",
            "--case-coverage=castles:5",
            "--impls=js@es2020",
            "--all-impls",
            seed,
        ],
        0,
    );
    let inherited = p.test(&["preview", mac, seed, "--impls=js@es2020"], 0);
    assert_eq!(expanded, inherited);
    assert_eq!(castles(&inherited).len(), 5);
    assert_eq!(names(&inherited, "golden-compile/").len(), 12);
    assert_eq!(names(&inherited, "kiodoc/").len(), 1);
    assert_eq!(
        inherited
            .lines()
            .filter(|line| *line == "docs/package")
            .count(),
        1
    );
    let sweep = preview(&[mac, seed, "--case-coverage=golden-compile:all"]);
    assert_eq!(castles(&sweep).len(), 5);
    let override_both = preview(&[
        mac,
        seed,
        "--sample-cases=1",
        "--sample-impls",
        "--impl-version=any",
        "--impl-seed=7",
    ]);
    assert_eq!(castles(&override_both).len(), 1);
    assert_eq!(names(&override_both, "golden-compile/").len(), 1);
    assert!(castles(&p.test(&["preview", mac, seed, "--exclude=castles"], 0)).is_empty());
    let full = preview(&["castles", "--all-cases"]);
    assert_eq!(castles(&full).len(), 12);
    assert_eq!(castles(&preview(&["castles", seed])).len(), 10);
    assert_eq!(castles(&preview(&[id])).len(), 1);
    let cap = "--case-coverage=castles:3";
    let mixed = preview(&["golden-compile", "castles", seed, cap, "--sample-cases=2"]);
    assert_eq!(
        mixed,
        preview(&[seed, "--sample-cases=2", "castles", cap, "golden-compile"])
    );
    assert_eq!(names(&mixed, "golden-compile/").len(), 2);
    let selected = castles(&mixed);
    assert_eq!(selected.len(), 3);
    assert_eq!(
        selected,
        castles(&preview(&["castles", "--sample-cases=3", seed]))
    );
    assert!(selected.iter().all(|s| s.contains("QuickJS")));
    assert!(
        !names(&mixed, "golden-compile/")
            .iter()
            .any(|s| s.contains("QuickJS"))
    );
    let scoped = preview(&[
        "castles",
        "golden-compile",
        seed,
        "--sample-cases=1",
        "--case-coverage=golden-compile:all",
    ]);
    assert_eq!(castles(&scoped).len(), 1);
    assert_eq!(names(&scoped, "golden-compile/").len(), 12);
    for args in [
        vec!["castles", id],
        vec![id, seed],
        vec!["castles", cap, cap],
        vec!["castles", "--case-coverage=golden-compile:all"],
        vec!["castles", "--exclude=castles", cap, BUDGET],
        vec!["castles/missing"],
        vec!["castles", "--exclude=castles"],
    ] {
        let mut cmd = vec!["preview", "--impls=js"];
        cmd.extend_from_slice(&args);
        p.test(&cmd, 2);
    }
    // Even a case outside the sample must satisfy the castle contract.
    let omitted = list
        .lines()
        .find(|name| {
            !selected
                .iter()
                .any(|line| line.split_once('\t').unwrap().0 == *name)
        })
        .unwrap();
    let path = format!("test-data/{omitted}/expected.exit");
    p.put(&path, "1");
    let bad = p.test(&["preview", "castles", seed, cap, "--impls=js"], 2);
    assert!(bad.contains(omitted), "{bad}");
    p.put(&path, "0");
    fs::rename(
        p.0.join(format!("test-data/{id}/run.args")),
        p.0.join(format!("test-data/{id}/run.sh")),
    )
    .unwrap();
    p.test(&["list", "castles"], 2);
    p.test(&["preview", id, "--impls=js"], 2);
    p.test(&["preview", "castles", "--exclude=castles", BUDGET], 0);
}

#[test]
fn castle_contract_covers_missing_cases_and_consumer_input_before_sampling() {
    let p = Project::new();
    p.put("test-data/castles/README.md", "");
    let put = |file: &str, data: &str| p.put(&format!("test-data/castles/puzzle/{file}"), data);
    for name in ["puzzle", "other"] {
        for (file, data) in [
            ("README.md", ""),
            ("run.args", ""),
            ("expected.stdout", ""),
            ("expected.stderr.ignore", ""),
            ("expected.exit", "0\n"),
            ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
        ] {
            p.put(&format!("test-data/castles/{name}/{file}"), data);
        }
    }
    let preview = ["preview", "castles/other", "--impls=js"];
    let missing = |file: &str| {
        let path = p.0.join("test-data/castles").join(file);
        let old = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let text = p.test(&preview, 2);
        assert!(
            text.contains("castles") && text.contains(file.rsplit('/').next().unwrap()),
            "{text}"
        );
        fs::write(path, old).unwrap();
    };
    // Even without an exit file the directory must remain visible.
    missing("puzzle/expected.exit");
    missing("puzzle/expected.stdout");
    missing("puzzle/README.md");
    missing("README.md");
    put("expected.exit", "00");
    p.test(&preview, 2);
    put("expected.exit", "0");
    let reader = "host fn read_ascii_line  () -> ();\n";
    put("workdir/library.dep.kio", "");
    put("workdir/deps/orig/library/module.kio", reader);
    put("workdir/deps/remapped/library/module.kio", reader);
    put("workdir/example.kio", reader);
    put("workdir/out/temp.kio", reader);
    p.test(&preview, 0);
    put("workdir/src/nested/module.kio", reader);
    let text = p.test(&preview, 2);
    assert!(
        text.contains("puzzle") && text.contains("input.stdin"),
        "{text}"
    );
    put("input.stdin", "");
    p.test(&preview, 0);
    put("workdir/src/nested/module.kio", "// read_ascii_line()\n");
    let text = p.test(&preview, 2);
    assert!(
        text.contains("input.stdin") && text.contains("no read_ascii_line"),
        "{text}"
    );
    put("workdir/src/nested/module.kio", reader);
    put("expected.stderr", "");
    p.test(&preview, 2);
    fs::remove_file(p.0.join("test-data/castles/puzzle/expected.stderr")).unwrap();
    put("nested/expected.exit", "0");
    p.test(&preview, 2);
}

#[cfg(unix)]
#[test]
fn sources_outside_the_castle_sample_have_an_independent_verdict_and_retry() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    p.put("test-data/castles/README.md", "");
    for name in ["puzzle", "other", "third"] {
        for (file, data) in [
            ("README.md", ""),
            ("run.args", ""),
            ("expected.stdout", ""),
            ("expected.stderr.ignore", ""),
            ("expected.exit", "0\n"),
            ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
        ] {
            p.put(&format!("test-data/castles/{name}/{file}"), data);
        }
    }
    let exe = |name: &str, body: &str| {
        p.put(name, &format!("#!/bin/sh\nset -eu\n{body}\n"));
        let path = p.0.join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let compiler = exe(
        "kio",
        r#"
case "$1" in
 fmt)
  test "$*" = "fmt --check workdir"
  name=$(basename "$PWD")
  echo "fmt $name" >> "$TRACE"
  if test "$name" = "$DIRTY"; then
    echo workdir/file.kio
    exit "$STATUS"
  fi ;;
 debug)
  if test "$2" = kio-prime-roundtrip-package; then
    test "$4" = js
    cat "$3"
    exit
  fi
  printf '[{"package_root":"%s","target":"js","backend":"js","baseline":"es2020","output_dir":"%s/out/js/"}]\n' "$PWD" "$PWD" ;;
 check)
  if test "$DIRTY" = missing-report; then exit 0; fi
  if test "$DIRTY" = unexpected-warning; then
   printf '{"package":"demo","root":"%s","warnings":[],"operational":{"signature":true}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
   exit 90
  fi ;;
 test)
  echo test >> "$TRACE"
  if test "$DIRTY" = declared; then
   printf '{"package":"demo","root":"%s","warnings":[],"operational":{"signature":true}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
   exit 90
  fi ;;
 build) mkdir -p out/js ;;
 --no-cache)
  test "$*" = "--no-cache build __kio_roundtrip_target __kio_roundtrip_prime --package demo"
  mkdir -p __kio_roundtrip_target/sub __kio_roundtrip_prime/lib
  printf 'a\000b\r\n' >__kio_roundtrip_target/sub/file
  cp demo.pkg.kio __kio_roundtrip_prime/
  echo 'mod example;' >__kio_roundtrip_prime/lib/m.kio
  if test "$DIRTY" = invalid-prime; then echo bad >>__kio_roundtrip_prime/lib/m.kio; fi
  if test "$DIRTY" = link; then ln -s file __kio_roundtrip_target/sub/link; fi
  if test "$DIRTY" = combined; then exit 40; fi ;;
 *) exit 3 ;;
esac
case "$1" in
 check|test|build|--no-cache)
  test "$KIO_DEBUG_CORPUS_WARNING_SCOPE" = full
  printf '{"package":"demo","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT" ;;
esac
"#,
    );
    let prime = exe(
        "kio-prime",
        r#"
test "$KIO_DEBUG_CORPUS_WARNING_SCOPE" = operational-only
test "$*" = "--no-cache build --ignore-warning unused-binding --ignore-warning unused-import --ignore-warning unused-private-declaration --ignore-warning unused-scoped-declaration __kio_roundtrip_target --package demo"
echo reduced >>"$TRACE"
if test "$DIRTY" = reduced; then exit 40; fi
case "$DIRTY" in
 missing-emitted) ;;
 unexpected-emitted)
  printf '{"package":"demo","root":"%s","warnings":[],"operational":{"signature":true}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
  exit 90 ;;
 *) printf '{"package":"demo","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT" ;;
esac
mkdir -p __kio_roundtrip_target/sub
printf 'a\000b\r\n' >__kio_roundtrip_target/sub/file
case "$DIRTY" in
 mismatch) printf 'a\000b\n' >__kio_roundtrip_target/sub/file ;;
 extra) mkdir __kio_roundtrip_target/empty ;;
esac
"#,
    );
    let runner = exe("runner", "echo run >> \"$TRACE\"");
    let trace = p.0.join("trace");
    let trial = |args: &[&str], dirty: &str, status: &str, expected: i32| {
        fs::write(&trace, "").unwrap();
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("TRACE", &trace)
            .env("DIRTY", dirty)
            .env("KIO_PRIME_BIN", &prime)
            .env("STATUS", status)
            .env("KIO_BIN", &compiler)
            .env("KIO_RUNNER", &runner)
            .args(["test", "run", "--no-history"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(expected), "{result:?}");
        let text =
            String::from_utf8(result.stdout).unwrap() + &String::from_utf8(result.stderr).unwrap();
        (text, fs::read_to_string(&trace).unwrap())
    };
    let args = [
        "castles",
        "--case-seed=check",
        "--sample-cases=1",
        "--impls=js",
    ];
    let plan = p.test(&["preview", args[0], args[1], args[2], args[3]], 0);
    let omitted = ["puzzle", "other", "third"]
        .into_iter()
        .find(|name| !plan.contains(&format!("castles/{name}\t")))
        .unwrap();
    let id = format!("castles/{omitted}");
    let source = [id.as_str(), "--lint-only"];
    let (log, _) = trial(&source, "missing-report", "0", 1);
    assert!(log.contains("no warning report"), "{log}");
    let (log, _) = trial(&source, "unexpected-warning", "0", 1);
    assert!(log.contains("warning set differs"), "{log}");
    let (log, calls) = trial(&args, omitted, "60", 1);
    assert!(
        log.contains(&format!("FAIL {id} [lint]")) && log.contains("workdir/file.kio"),
        "{log}"
    );
    assert!(
        log.lines().any(|line| line.contains("kio-ci test run")
            && line.contains(&id)
            && line.contains("--lint-only")
            && line.contains("--no-history")
            && !line.contains("--impls")),
        "{log}"
    );
    assert_eq!(
        calls.lines().filter(|l| l.starts_with("fmt ")).count(),
        3,
        "{calls}"
    );
    assert_eq!(calls.lines().filter(|l| *l == "test").count(), 1, "{calls}");
    assert_eq!(calls.lines().filter(|l| *l == "run").count(), 1, "{calls}");
    for (status, want) in [
        ("0", 0),
        ("11", 1),
        ("60", 1),
        ("1", 1),
        ("2", 1),
        ("14", 1),
    ] {
        let (_, calls) = trial(&source, omitted, status, want);
        assert_eq!(calls, format!("fmt {omitted}\n"));
    }
    p.put(
        &format!("test-data/castles/{omitted}/SKIP_KIO_FMT_CHECK"),
        "",
    );
    let (_, calls) = trial(&source, omitted, "60", 0);
    assert!(calls.is_empty());
    p.test(&["preview", &id, "--lint-only", "--impls=js"], 2);
    let single = ["castles/puzzle", "--impls=js"];
    for (fault, msg, ran) in [
        ("mismatch", "sub", true),
        ("invalid-prime", "m.kio", false),
        ("link", "link", false),
        ("combined", "combined", false),
        ("reduced", "kio-prime build", true),
        ("extra", "empty", true),
        ("missing-emitted", "without a diagnostic report", true),
        ("unexpected-emitted", "warning set differs", true),
    ] {
        let (text, calls) = trial(&single, fault, "0", 1);
        assert!(text.contains(msg), "{fault}: {text}");
        assert_eq!(calls.contains("reduced"), ran, "{fault}: {calls}");
    }
    let (text, calls) = trial(&single, "clean", "0", 0);
    assert!(text.contains("Kio′"), "{text}");
    let expected = "test-data/castles/puzzle/expected.warnings.json";
    p.put(
        expected,
        r#"{"demo":{"reason":"test signature drift","operations":{"test":{"signature":true}}}}"#,
    );
    trial(&single, "declared", "0", 0);
    let (log, _) = trial(&single, "clean", "0", 1);
    assert!(log.contains("warning set differs"), "{log}");
    p.put(
        expected,
        r#"{"demo":{"reason":"unused expectation","operations":{"check":{"signature":true}}}}"#,
    );
    let (log, _) = trial(&single, "clean", "0", 1);
    assert!(log.contains("check never produced"), "{log}");
    assert_eq!(
        calls.lines().filter(|l| *l == "reduced").count(),
        1,
        "{calls}"
    );
}

#[cfg(unix)]
#[test]
fn dependency_verdict_requires_a_successful_refresh_and_clean_trees() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    p.put("test-data/castles/README.md", "");
    let put = |file: &str, data: &str| p.put(&format!("test-data/castles/example/{file}"), data);
    for (file, data) in [
        ("README.md", ""),
        ("run.args", ""),
        ("expected.stdout", ""),
        ("expected.stderr.ignore", ""),
        ("expected.exit", "0\n"),
        ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
        ("workdir/library.dep.kio", "dep library;\n"),
        ("workdir/deps/orig/library/widget.kio", "original"),
        ("workdir/deps/remapped/library/widget.kio", "original"),
    ] {
        put(file, data);
    }
    p.git(&["add", "test-data"]);
    p.git(&[
        "-c",
        "user.email=ci@example.invalid",
        "-c",
        "user.name=CI",
        "commit",
        "-qm",
        "fixtures",
    ]);
    p.put(
        "kio",
        r#"#!/bin/sh
set -eu
case "$*" in
  "fmt --check workdir") ;;
  "check") printf '{"package":"demo","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT" ;;
  "dep fetch")
    echo fetch >> "$TRACE"
    if test -e "$STAMP"; then
      case "$MODE" in
        fail) exit 30 ;;
        change) echo changed >deps/remapped/library/widget.kio ;;
        original) echo changed >deps/orig/library/widget.kio ;;
        extra) echo extra >deps/remapped/library/extra.kio ;;
        delete) rm deps/orig/library/widget.kio ;;
      esac
    fi
    touch "$STAMP" ;;
  *) exit 3 ;;
esac
"#,
    );
    let compiler = p.0.join("kio");
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    let trial = |mode: &str, status: i32, expected: &str| {
        let trace = p.0.join(format!("calls-{mode}"));
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("TRACE", &trace)
            .env("MODE", mode)
            .env("STAMP", p.0.join(format!("stamp-{mode}")))
            .env("KIO_BIN", &compiler)
            .args([
                "test",
                "run",
                "castles/example",
                "--lint-only",
                "--no-history",
            ])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(status), "{result:?}");
        let text =
            String::from_utf8(result.stdout).unwrap() + &String::from_utf8(result.stderr).unwrap();
        assert!(text.contains(expected), "{text}");
        fs::read_to_string(&trace).unwrap().lines().count()
    };
    assert_eq!(trial("clean", 0, "PASS"), 2);
    assert_eq!(trial("fail", 1, "30"), 2);
    for mode in ["change", "original", "extra", "delete"] {
        assert_eq!(trial(mode, 1, "library"), 2);
        put("workdir/deps/orig/library/widget.kio", "original");
        put("workdir/deps/remapped/library/widget.kio", "original");
        if mode == "extra" {
            fs::remove_file(
                p.0.join("test-data/castles/example/workdir/deps/remapped/library/extra.kio"),
            )
            .unwrap();
        }
    }
    put("SKIP_DEP_MATERIALIZED", "");
    assert_eq!(trial("skip", 0, "PASS"), 1);
}

#[test]
fn source_updates_share_formatting_marker_and_dependency_rules() {
    let p = Project::new();
    let compiler = p.compiler_probe();
    let log = p.0.join("record");
    let run = |args: &[&str], expected| {
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_BIN", &compiler)
            .env("SOURCE_PROBE", &log)
            .args(["test", "update-sources"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    let case = "goldens/00_success/fixture";
    let put = |file: &str, text: &str| p.put(&format!("test-data/{case}/{file}"), text);
    put("run.check-only", "");
    put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
    put("workdir/module.kio", "mod m;");
    put("expected.exit", "0\n");
    put("expected.stdout", "unchanged");
    put("expected.stderr.ignore", "");
    let marker = p.0.join(format!("test-data/{case}/IS_KIO_PRIME"));
    for args in [
        &[][..],
        &["goldens"],
        &[case, case],
        &[case, "goldens/no-such-case"],
        &[case, "--committed-deps"],
    ] {
        run(args, 2);
    }
    assert!(!log.exists());
    run(&[case], 0);
    assert_eq!(fs::read_to_string(&log).unwrap(), "fmt fixture\n");
    assert_eq!(fs::read(&marker).unwrap(), b"");
    put("SKIP_KIO_FMT_CHECK", "");
    put("workdir/module.kio", "mod m; invalid");
    run(&[case], 0);
    assert!(!marker.exists());
    assert_eq!(fs::read_to_string(&log).unwrap(), "fmt fixture\n");
    assert_eq!(
        fs::read(p.0.join(format!("test-data/{case}/expected.stdout"))).unwrap(),
        b"unchanged"
    );
    fs::remove_file(&log).unwrap();

    // An expected syntax error in a.kio must not hide its sibling.
    let broken = "goldens/11_parse_error/broken";
    let root = format!("test-data/{broken}");
    p.put(&format!("{root}/expected.exit"), "11\n");
    p.put(&format!("{root}/expected.stdout"), "");
    p.put(&format!("{root}/expected.stderr.ignore"), "");
    p.put(&format!("{root}/run.check-only"), "");
    p.put(&format!("{root}/workdir/a.kio"), "malformed");
    p.put(&format!("{root}/workdir/b.kio"), "uncanonical");
    run(&[broken], 0);
    assert_eq!(
        fs::read_to_string(p.0.join(format!("{root}/workdir/b.kio"))).unwrap(),
        "formatted"
    );

    // The host program can return 11 too. Its source must parse.
    let runtime = "goldens/90_runtime_exit/broken";
    let root = format!("test-data/{runtime}");
    p.put(&format!("{root}/expected.exit"), "11\n");
    p.put(&format!("{root}/expected.stdout"), "");
    p.put(&format!("{root}/expected.stderr.ignore"), "");
    p.put(&format!("{root}/run.args"), "");
    p.put(
        &format!("{root}/workdir/demo.pkg.kio"),
        "build {\n target js {\n }\n}\n",
    );
    p.put(&format!("{root}/workdir/a.kio"), "malformed");
    assert!(run(&[runtime], 2).contains("kio fmt workdir failed"));

    for name in ["a consumer", "z producer", "omit1", "omit2"] {
        p.put(&format!("test-data/{name}/workdir/demo.pkg.kio"), "");
        p.put(&format!("test-data/{name}/workdir/lib.dep.kio"), "");
    }
    p.put("test-data/omit1/SKIP_DEP_MATERIALIZED", "");
    p.put("test-data/omit2/workdir/SKIP_DEP_MATERIALIZED", "");
    p.put(
        "test-data/a consumer/workdir/lib.dep.kio",
        "path \"../../z producer/workdir/demo.pkg.kio\";",
    );
    p.git(&["add", "test-data"]);
    p.git(&[
        "-c",
        "user.name=CI",
        "-c",
        "user.email=ci@example.invalid",
        "commit",
        "-qm",
        "packages",
    ]);
    p.put("test-data/untracked/workdir/lib.dep.kio", "");
    run(&["--committed-deps"], 0);
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        "fetch z producer\nfetch a consumer\n"
    );
    fs::remove_file(&log).unwrap();
    p.put(
        "test-data/z producer/workdir/lib.dep.kio",
        "path \"../../a consumer/workdir/demo.pkg.kio\";",
    );
    assert!(run(&["--committed-deps"], 2).contains("cycle"));
    assert!(!log.exists());
}

#[test]
fn marker_uses_independent_grammar_and_exactly_the_asserted_sources() {
    let p = Project::new();
    let probe = p.compiler_probe();
    p.put("test-data/castles/README.md", "");
    let file = |name: &str| format!("test-data/castles/checker/{name}");
    let put = |name: &str, data: &str| p.put(&file(name), data);
    for (name, contents) in [
        ("README.md", ""),
        ("run.args", ""),
        ("expected.stdout", ""),
        ("expected.stderr.ignore", ""),
        ("expected.exit", "0\n"),
        ("SKIP_KIO_FMT_CHECK", ""),
        ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
        ("workdir/out/generated.kio", "mod x; invalid"),
        ("workdir/other.kio", "// comment\nmod_extra x;"),
    ] {
        put(name, contents);
    }
    let check = |expected| {
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_BIN", &probe)
            .args([
                "test",
                "run",
                "castles/checker",
                "--lint-only",
                "--no-history",
            ])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(expected), "{result:?}");
        String::from_utf8(result.stderr).unwrap()
    };
    check(0);
    assert_eq!(
        fs::read_to_string(p.0.join(file("workdir/observed"))).unwrap(),
        "check"
    );
    put(
        "expected.warnings.json",
        r#"{"unselected":{"reason":"commands only run in the selected sample","operations":{"build":{"signature":true}}}}"#,
    );
    check(0);
    fs::remove_file(p.0.join(file("expected.warnings.json"))).unwrap();
    put("IS_KIO_PRIME", "");
    assert!(check(1).contains("without any regular modules"));
    fs::remove_file(p.0.join(file("IS_KIO_PRIME"))).unwrap();
    put(
        "workdir/module.kio",
        "// header\n\nmod// another comment\n m;\n",
    );
    assert!(check(1).contains("IS_KIO_PRIME"));
    put("IS_KIO_PRIME", "");
    check(0);
    fs::write(p.0.join(file("workdir/malformed.kio")), b"mod m;\n\xff").unwrap();
    assert!(check(1).contains("malformed.kio"));
    fs::remove_file(p.0.join(file("workdir/malformed.kio"))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        put("workdir/extensionless", "mod alias; invalid");
        let path = p.0.join(file("workdir/link.kio"));
        symlink("extensionless", &path).unwrap();
        assert!(check(1).contains("link.kio"));
        fs::remove_file(path).unwrap();
    }
    put("workdir/sub folder/mód[2].kio", "mod m; not valid Prime");
    assert!(check(1).contains("IS_KIO_PRIME"));
    put("workdir/sub folder/mód[2].kio", "mod m;");
    p.git(&["add", "test-data"]);
    put("workdir/sub folder/mód[2].kio", "mod m; invalid");
    assert!(check(1).contains("IS_KIO_PRIME"));
    put("workdir/sub folder/mód[2].kio", "mod m;");
    // A partial untracked fetch does not participate in a tracked case.
    put("workdir/remainder.kio", "mod x; invalid");
    check(0);
    p.git(&["add", &file("workdir/remainder.kio")]);
    assert!(check(1).contains("IS_KIO_PRIME"));
    fs::remove_file(p.0.join(file("IS_KIO_PRIME"))).unwrap();
    check(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(".", p.0.join(file("workdir/cycle"))).unwrap();
        assert!(check(1).contains("cycle"));
    }
}

#[cfg(unix)]
#[test]
fn python_stubs_are_checked_before_executing_the_package_or_accepting_a_library() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let id = "goldens/00_success/py";
    let put = |name: &str, text: &str| p.put(&format!("test-data/{id}/{name}"), text);
    put("workdir/demo.pkg.kio", "build {\n target python {\n }\n}\n");
    put("run.args", "");
    put("expected.stdout", "hello\n");
    put("expected.exit", "0\n");
    put("expected.stderr", "");
    put("IS_KIO_PRIME", "");
    put("workdir/out/python/src/api/__init__.pyi", "stale");
    let script = |name: &str, body: &str| {
        let path = p.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    script("python3", "echo 'Python 3.11.777'");
    script("node", "echo v24.1.0");
    script(
        "pyright",
        r#"
if test "$1" = --version; then echo 'pyright 1.1.411'; exit; fi
test "$1" = --project
grep -q '"typeCheckingMode":"strict"' "$2"
grep -q '"pythonVersion":"3.10"' "$2"
grep -q 'out/python/src' "$2"
test "$#" = 5
test "$3" = "$PWD/out/python/src/api/__init__.pyi"
test "$4" = "$PWD/out/python/src/api/_kio_stub_0000.pyi"
test "$5" = "$PWD/out/python/src/api/_kio_stub_0001.pyi"
echo pyright >> "$TRACE"
if test "$FAULT" = checker; then echo 'wrong type in shard' >&2; exit 1; fi
"#,
    );
    let compiler = script(
        "kio",
        &golden_compiler(
            "demo",
            r#"
case "$*" in
  "debug build-output-plan python")
    printf '[{"package_root":"%s","target":"python","backend":"python","baseline":"v3_10","output_dir":"%s/out/python","namespace":"api"}]\n' "$PWD" "$PWD" ;;
  "build python")
    mkdir -p out/python/src/api
    cd out/python/src/api
    if test "$FAULT" != runtime; then : >__init__.py; fi
    if test "$FAULT" != missing; then
      echo 'from ._kio_stub_0000 import *' >__init__.pyi
      if test "$FAULT" != export; then echo 'from ._kio_stub_0001 import *' >>__init__.pyi; fi
    fi
    if test "$FAULT" != empty; then
      : >_kio_stub_0001.pyi
      : >_kio_stub_0000.pyi
    fi ;;
  *) exit 3 ;;
esac
"#,
        ),
    );
    let runner = script("runner", "echo runtime >> \"$TRACE\"\necho hello");
    let trace = p.0.join("events");
    let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
    cmd.env("KIO_BIN", compiler)
        .env("KIO_RUNNER", runner)
        .env(
            "PATH",
            std::env::join_paths([
                p.0.as_path(),
                std::path::Path::new("/usr/bin"),
                std::path::Path::new("/bin"),
            ])
            .unwrap(),
        )
        .env("HOME", &p.0)
        .env("MISE_DATA_DIR", p.0.join("mise"))
        .env("TRACE", &trace)
        .args(["test", "run", id, "--impls=python@3.11.777", "--no-history"]);
    let trial = |cmd: &mut Command, fault: &str, status: i32, diagnostic: &str, events: &str| {
        fs::write(&trace, "").unwrap();
        let output = cmd.env("FAULT", fault).output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(status), "{fault}: {text}");
        assert!(text.contains(diagnostic), "{fault}: {text}");
        assert_eq!(
            fs::read_to_string(&trace).unwrap(),
            events,
            "{fault}: {text}"
        );
    };
    trial(&mut cmd, "checker", 1, "wrong type in shard", "pyright\n");
    for (fault, error) in [
        ("missing", "__init__.pyi"),
        ("runtime", "__init__.py"),
        ("export", "_kio_stub_0001"),
        ("empty", "shard"),
    ] {
        trial(&mut cmd, fault, 1, error, "");
    }
    trial(&mut cmd, "", 0, "pyright", "pyright\nruntime\n");
    fs::remove_file(p.0.join("test-data").join(id).join("run.args")).unwrap();
    fs::remove_file(p.0.join("test-data").join(id).join("expected.stderr")).unwrap();
    put("expected.stderr.ignore", "");
    put("COMPARE_KIO_PRIME", "");
    put("expected.stdout", "");
    fs::copy(p.0.join("kio"), p.0.join("kio-prime")).unwrap();
    cmd.env_remove("KIO_RUNNER");
    trial(&mut cmd, "checker", 1, "wrong type in shard", "pyright\n");
    trial(&mut cmd, "", 0, "pyright", "pyright\n");
}

#[test]
fn dynamic_coverage_uses_the_runner_registry_and_only_success_cases() {
    let p = Project::new();
    let check = |status| {
        p.test(
            &["run", "repo-lint/dyn-load-prime-coverage", "--no-history"],
            status,
        )
    };
    let put = |name: &str, data: &str| {
        p.put(
            &format!("test-data/goldens/00_success/example/{name}"),
            data,
        )
    };
    let remove = |name: &str| {
        fs::remove_file(p.0.join(format!("test-data/goldens/00_success/example/{name}"))).unwrap()
    };
    let pkg = "workdir/example.pkg.kio";
    put(pkg, "build {\n  target kio-prime {\n  }\n}\n");
    put("expected.exit", "0\n");
    put("workdir/main.kio", "mod example;\n");
    put("run.args", "");
    assert!(check(1).contains("missing DYN_LOAD_PRIME"));
    put("DYN_LOAD_PRIME", "");
    for args in [
        "",
        "--protocol=compile-only",
        "--protocol construct-only",
        "--protocol\nempty-main",
    ] {
        put("run.args", args);
        check(0);
    }
    for args in [
        "--protocol not-a-runner-protocol",
        "--protocol testapi-array",
    ] {
        put("run.args", args);
        assert!(check(1).contains("stale marker"));
    }
    put("run.args", "");
    put("run.sh", "");
    assert!(check(1).contains("stale marker"));
    remove("run.sh");
    put(pkg, "build {\n}\n");
    assert!(check(1).contains("target kio-prime"));
    put("SKIP_DYN_LOAD_PRIME", " \n");
    assert!(check(1).contains("both DYN_LOAD_PRIME"));
    remove("DYN_LOAD_PRIME");
    assert!(check(1).contains("reason"));
    put("SKIP_DYN_LOAD_PRIME", "separate stress case");
    check(0);
    put("expected.exit", "11\n");
    assert!(check(1).contains("stale marker"));
    remove("SKIP_DYN_LOAD_PRIME");
    for marker in ["DYN_LOAD_PRIME", "SKIP_DYN_LOAD_PRIME", "DYN_LOAD_HOST"] {
        let file = format!("test-data/goldens/11_error/stray/{marker}");
        p.put(&file, "");
        assert!(check(1).contains("outside 00_success"));
        fs::remove_file(p.0.join(file)).unwrap();
    }
}

#[test]
fn scripted_host_lint_detects_changes_to_the_loader_and_bridge() {
    let p = Project::new();
    p.shared_pocs();
    let check = |status| {
        p.test(
            &["run", "repo-lint/dyn-load-host-surface", "--no-history"],
            status,
        )
    };
    let put = |name: &str, data: &str| {
        p.put(
            &format!("test-data/goldens/00_success/renamed/{name}"),
            data,
        )
    };
    let pkg = "workdir/demo.pkg.kio";
    let bridge = "bridge {\n testapi;\n testapi/arith;\n testapi/fmt;\n testapi/io;\n testapi/iter;\n testapi/main;\n testapi/scalar;\n testapi/text;\n}\n";
    put(pkg, bridge);
    p.put("test-data/goldens/00_success/other/run.sh", "unrelated");
    assert!(check(1).contains("no scripted"));
    let src = r#"PKG_SRC="$REPO_ROOT/test-data/poc/interpreter/workdir""#;
    let script = format!(
        "{src}\n\"$KIO_RUNNER\" --package-name demo \\\n  --protocol testapi-dyn-load out\n"
    );
    put("run.sh", &script);
    assert!(check(1).contains("missing DYN_LOAD_HOST"));
    put("DYN_LOAD_HOST", "invalid");
    assert!(check(1).contains("empty regular file"));
    put("DYN_LOAD_HOST", "");
    assert!(check(0).contains("checked 1 scripted host"));
    let copy = "test-data/goldens/00_success/second";
    p.put(&format!("{copy}/run.sh"), &script);
    p.put(&format!("{copy}/{pkg}"), bridge);
    assert!(check(1).contains("missing DYN_LOAD_HOST"));
    p.put(&format!("{copy}/DYN_LOAD_HOST"), "");
    assert!(check(0).contains("checked 2 scripted hosts"));
    put("run.sh", &script.replace("--protocol ", "--protocol="));
    put("workdir/nested/nested.pkg.kio", "pkg nested;");
    check(0);
    put("run.sh", &script.replace("interpreter", "wrong"));
    assert!(check(1).contains("PKG_SRC"));
    put(
        "run.sh",
        &format!(
            "{src}\n# \"$KIO_RUNNER\" --protocol testapi-dyn-load\n\"$KIO_RUNNER\" --protocol testapi-print"
        ),
    );
    assert!(check(1).contains("must invoke"));
    put("run.sh", &script);
    for replacement in [
        "",
        "loader;\n testapi/text;",
        "testapi/text;\n testapi/text;",
    ] {
        put(pkg, &bridge.replace("testapi/text;", replacement));
        assert!(check(1).contains("bridge surface"));
    }
    put(pkg, bridge);
    put("workdir/other.pkg.kio", "pkg other;");
    assert!(check(1).contains("found 2"));
}

#[cfg(unix)]
#[test]
fn warm_recheck_repeats_the_frontend_in_a_cold_copy_and_compares_all_results() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let id = "goldens/15_macro_error/warm";
    let put = |name: &str, value: &str| p.put(&format!("test-data/{id}/{name}"), value);
    put(
        "run.sh",
        "# ROUTING: case-binary\nset -u\ncd workdir || exit\n\"$KIO_BIN\" check\n",
    );
    put("expected.stdout", "");
    put("expected.exit", "15");
    put("expected.stderr.grep", "macro error");
    put("workdir/demo.pkg.kio", "");
    put("workdir/out/carried", "must not be copied");
    p.put(
        "kio",
        r#"#!/bin/sh
set -eu
if test -n "${KIO_DEBUG_TYPED_CACHE_ROOT-}"; then
  test "$*" = check || test "$*" = "--no-cache check"
  echo 'macro error' >&2
  exit 15
fi
test ! -e out/carried
test -f demo.pkg.kio
case "$*" in
  "cache info --help") exit 0 ;;
  "cache clear pkg")
    test "$FAULT" != clear
    touch cleared
    exit ;;
  check) test -e cleared ;;
  *) exit 3 ;;
esac
echo "$PWD" >>"$TRACE"
if test -f cached; then
  case "$FAULT" in
    status) exit 2 ;;
    stderr) echo unexpected >&2 ;;
    stdout) printf '\000unexpected' ;;
  esac
fi
touch cached
echo 'macro error' >&2
exit 15
"#,
    );
    let compiler = p.0.join("kio");
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    let trace = p.0.join("calls");
    let run = |fault: &str, status: i32| {
        fs::write(&trace, "").unwrap();
        let o = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("KIO_BIN", &compiler)
            .env("FAULT", fault)
            .env("TRACE", &trace)
            .args(["test", "run", id, "--no-history"])
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(status), "{o:?}");
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    };
    run("stderr", 0);
    assert_eq!(fs::read_to_string(&trace).unwrap(), "");
    put("WARM_REBUILD_STABLE", "");
    for fault in ["status", "stderr", "stdout", "clear"] {
        let log = run(fault, 1);
        assert!(log.contains(fault), "{fault}: {log}");
    }
    let log = run("clean", 0);
    assert!(log.contains("cold and warm"), "{log}");
    let paths = fs::read_to_string(trace).unwrap();
    let paths = paths.lines().collect::<Vec<_>>();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0], paths[1]);
    assert!(!PathBuf::from(paths[0]).exists());
}

#[cfg(unix)]
#[test]
fn linters_get_distinct_paths_and_release_checks_survive_a_tool_failure() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    for tool in [
        "actionlint",
        "zizmor",
        "node",
        "ryl",
        "shellcheck",
        "markdownlint-cli2",
    ] {
        let program = format!("helpers/{tool}");
        p.put(
            &program,
            r#"#!/bin/sh
set -eu
name=${0##*/}
printf '%s\n' "$@" >>"$TRACE/$name.calls"
if test "$name" = actionlint; then echo workflow-issue >&2; exit 2; fi
if test "$name" = node && test "$1" = ci/infra/release-container.cjs; then exit 3; fi
"#,
        );
        fs::set_permissions(p.0.join(program), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::join_paths(
        std::iter::once(p.0.join("helpers"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |name: &str, status: i32| {
        let output = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("PATH", &path)
            .env("TRACE", &p.0)
            .args(["test", "run", name, "--no-history"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    let calls = |name: &str| fs::read_to_string(p.0.join(format!("{name}.calls"))).unwrap();
    for path in [
        "test.yml",
        "release.yml",
        "new task.yaml",
        "release.yaml",
        "ignore.md",
    ] {
        p.put(&format!(".github/workflows/{path}"), "");
    }
    let log = run("repo-lint/github-lint", 1);
    assert!(
        log.contains("workflow-issue") && log.contains("release-container failed"),
        "{log}"
    );
    assert_eq!(
        calls("actionlint"),
        ".github/workflows/new task.yaml\n.github/workflows/release.yaml\n.github/workflows/test.yml\n"
    );
    assert_eq!(calls("actionlint"), calls("zizmor"));
    assert_eq!(
        calls("node"),
        "ci/infra/release-container.cjs\nselftest\nci/infra/release-container-selftest.cjs\nci/infra/release-credentials-inventory.cjs\nci/infra/release-credentials-selftest.cjs\nci/infra/release-workflow-selftest.cjs\nci/infra/contrib-run-selftest.cjs\nci/infra/pr-policy-selftest.cjs\n"
    );
    assert_eq!(
        calls("ryl"),
        "check\n--offline\n--no-cache\n-c\n.ryl.toml\n.github\n"
    );
    run("repo-lint/markdown-lint", 0);
    assert_eq!(
        calls("markdownlint-cli2"),
        "*.md\nai/**/*.md\nspecs/**/*.md\ndocs/**/*.md\nevidence/**/*.md\n"
    );
    let mut scripts = vec![
        ".devcontainer/build file.sh".to_string(),
        "test-data/case/run.sh".into(),
    ];
    for i in 0..160 {
        scripts.push(format!("ci/{i}-{}.sh", "x".repeat(160)));
    }
    for path in &scripts {
        p.put(path, "");
    }
    p.put("test-data/ignore.md", "");
    p.put("ci/target/debug/build/generated.sh", "");
    p.put("ci/infra/runner/target/release/build/generated.sh", "");
    p.put("ci/relocated/nested.sh", "");
    p.git(&["add", "--", "ci/relocated/nested.sh"]);
    fs::rename(p.0.join("ci/relocated"), p.0.join("external")).unwrap();
    std::os::unix::fs::symlink("../external", p.0.join("ci/relocated")).unwrap();
    p.put("ci/fixtures/tracked.sh", "");
    p.git(&["add", "--", "ci/fixtures/tracked.sh"]);
    p.put(".gitignore", "target/\nci/fixtures/\n");
    scripts.push("ci/fixtures/tracked.sh".into());
    scripts.sort();
    std::os::unix::fs::symlink("case/run.sh", p.0.join("test-data/alias.sh")).unwrap();
    run("repo-lint/sh-lint", 0);
    let calls = calls("shellcheck");
    assert!(calls.matches("--shell=sh\n").count() > 1);
    assert_eq!(
        calls
            .lines()
            .filter(|line| *line != "--shell=sh")
            .collect::<Vec<_>>(),
        scripts
    );
}

const CLIENT_SCRIPT: &str = r#"scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"#;

fn emission_project() -> Project {
    let p = Project::new();
    let put = |backend: &str, file: &str, data: &str| {
        p.put(&format!("test-data/emissions/{backend}/probe/{file}"), data)
    };
    for host in kio_ci::toolchain::CATALOG.0 {
        let id = host.name;
        p.put(&format!("specs/backends/{id}.md"), "");
        for (file, data) in [
            ("run.sh", CLIENT_SCRIPT),
            ("expected.exit", "0\n"),
            ("expected.stdout", ""),
            ("expected.stderr.ignore", ""),
            ("HOST_INTERFACE", ""),
            ("host/client", ""),
        ] {
            put(id, file, data)
        }
        put(
            id,
            "workdir/probe.pkg.kio",
            &format!("build {{\n target {id} {{\n }}\n}}\n"),
        );
    }
    p
}

#[cfg(unix)]
#[test]
fn java_memory_policy_is_reported_only_for_the_runner() {
    use std::os::unix::fs::PermissionsExt;
    let p = emission_project();
    let golden = "goldens/00_success/java";
    let client = "emissions/java/probe";
    for (file, text) in [
        ("expected.exit", "0\n"),
        ("expected.stdout", ""),
        ("expected.stderr.ignore", ""),
        ("run.args", "--protocol hello"),
        ("workdir/demo.pkg.kio", "build {\n target java {\n }\n}\n"),
    ] {
        p.put(&format!("test-data/{golden}/{file}"), text);
    }
    let bins = ["21.0.777", "21.0.888"].map(|version| {
        p.put(&format!("{version}/release"), "JVM_VARIANT=\"Hotspot\"\n");
        p.put(&format!("{version}/lib/modules"), "");
        let bin = p.0.join(version).join("bin");
        for name in ["java", "javac", "jar", "mvn"] {
            p.put(
                &format!("{version}/bin/{name}"),
                &format!("#!/bin/sh\necho '{name} {version}'\n"),
            );
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        bin
    });
    let preview = |cases: &[&str]| {
        let output = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args(["test", "preview", "--memory=low", "--impls=java@21.0.777"])
            .args(cases)
            .env(
                "PATH",
                std::env::join_paths([
                    bins[0].as_path(),
                    bins[1].as_path(),
                    std::path::Path::new("/usr/bin"),
                    std::path::Path::new("/bin"),
                ])
                .unwrap(),
            )
            .env("HOME", &p.0)
            .env_remove("JDK_JAVAC_OPTIONS")
            .env_remove("JDK_JAVA_OPTIONS")
            .env_remove("JAVA_TOOL_OPTIONS")
            .env_remove("_JAVA_OPTIONS")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "{text}");
        text
    };
    let only = preview(&[client]);
    assert!(
        only.contains("java 21.0.777")
            && !only.contains("With --memory")
            && !only.contains("javac Serial GC"),
        "{only}"
    );
    let both = preview(&[client, golden]);
    for (case, runner) in [(client, false), (golden, true)] {
        let line = both
            .lines()
            .find(|s| s.starts_with(case) && s.contains("java 21.0.777"))
            .unwrap_or_else(|| panic!("missing Java invocation for {case}: {both}"));
        assert_eq!(line.contains("javac Serial GC"), runner, "{both}");
    }
    assert_eq!(both.matches("With --memory=low").count(), 1, "{both}");
    assert!(!both.contains("21.0.888"), "{both}");
}

#[test]
fn emission_selection_is_independent_of_the_published_pages() {
    let p = emission_project();
    let list = p.test(&["list", "emissions"], 0);
    let args = [
        "preview",
        "emissions/js/probe",
        "--impls=js@es2020",
        "--impl-seed=4",
    ];
    let preview = p.test(&args, 0);
    fs::rename(p.0.join("specs"), p.0.join("relocated")).unwrap();
    assert_eq!(p.test(&["list", "emissions"], 0), list);
    assert_eq!(p.test(&args, 0), preview);
    fs::rename(p.0.join("relocated"), p.0.join("specs")).unwrap();
    fs::remove_file(p.0.join("specs/backends/js.md")).unwrap();
    let lint = p.test(&["run", "repo-lint/emissions-corpus", "--no-history"], 1);
    assert!(lint.contains("no backend spec: js"), "{lint}");
}

#[test]
fn emission_selection_checks_the_inventory_before_sampling_within_a_host() {
    let p = emission_project();
    let list = p.test(&["list", "emissions"], 0);
    assert_eq!(
        list.lines().count(),
        kio_ci::toolchain::CATALOG.hosts().count()
    );
    let one = "emissions/js/probe";
    let focused = p.test(&["preview", one, "--impls=js@es2020"], 0);
    assert!(
        focused.contains("Brush run.sh") && focused.contains("Node"),
        "{focused}"
    );
    assert!(
        focused.contains("kio fmt --check") && !focused.contains("IS_KIO_PRIME"),
        "{focused}"
    );
    assert!(!focused.contains("QuickJS") && !focused.contains("emissions/ts/"));
    let selected = p.test(&["preview", "emissions", "--impls=js"], 0);
    assert_eq!(selected.matches("Brush run.sh").count(), 1, "{selected}");
    assert!(!selected.contains("emissions/ts/probe [lint]"));
    let source = p.test(&["preview", "emissions/ts/probe", "--lint-only"], 0);
    assert!(
        source.contains("check compiler warnings") && !source.contains("Brush"),
        "{source}"
    );
    p.test(&["preview", "emissions/rust/probe", "--impls=js"], 2);
    p.test(&["preview", one, "--impls=js@24"], 2);
    p.put("test-data/emissions/js/second/run.sh", CLIENT_SCRIPT);
    p.test(&["preview", one, "--impls=js"], 2);
    for (file, data) in [
        ("expected.exit", "0"),
        ("expected.stdout", ""),
        ("expected.stderr.ignore", ""),
        ("ARTIFACT_SHAPE", ""),
        ("workdir/second.pkg.kio", "target js {\n"),
    ] {
        p.put(&format!("test-data/emissions/js/second/{file}"), data);
    }
    let limited = p.test(
        &[
            "preview",
            "emissions",
            "--impls=js",
            "--case-coverage=emissions:sample",
            "--case-seed=demo",
        ],
        0,
    );
    assert_eq!(limited.matches("Brush run.sh").count(), 1, "{limited}");
    assert_eq!(limited.matches("kio fmt --check").count(), 2, "{limited}");
}

#[test]
fn emission_comparisons_build_all_targets_of_one_backend() {
    let p = emission_project();
    let check = |code| p.test(&["run", "repo-lint/emissions-corpus", "--no-history"], code);
    let dir = "test-data/emissions/js/probe";
    let manifest = |text: &str| p.put(&format!("{dir}/workdir/probe.pkg.kio"), text);
    let build_all = CLIENT_SCRIPT.replace(r#" "${KIO_TARGET:?}""#, "");
    let script = |text: &str| p.put(&format!("{dir}/run.sh"), text);

    let pair = "target js {\n}\ntarget (js, \"instrumented\") {\n}\n";
    manifest(pair);
    script(&build_all);
    check(0);
    manifest(
        r#"target (js, "other, with \"quotes\"") {
}
target (js, "js") {
}
"#,
    );
    check(0);
    manifest(pair);
    script(CLIENT_SCRIPT);
    assert!(check(1).contains("build all targets"));
    script(&build_all);
    manifest(&pair.replace("(js,", "(ts,"));
    assert!(check(1).contains("target must be js"));
    manifest(&pair.replace("target js", "target (js, \"other\")"));
    assert!(check(1).contains("target name must match"));
    manifest(&pair.replace("instrumented", "js"));
    assert!(check(1).contains("duplicate"));
    manifest(pair);
    p.put(&format!("{dir}/workdir/child/child.pkg.kio"), pair);
    assert!(check(1).contains("nested manifest"));
    fs::remove_dir_all(p.0.join(dir).join("workdir/child")).unwrap();
    fs::remove_dir_all(p.0.join(dir).join("host")).unwrap();
    fs::remove_file(p.0.join(dir).join("HOST_INTERFACE")).unwrap();
    p.put(&format!("{dir}/ARTIFACT_SHAPE"), "");
    assert!(check(1).contains("only HOST_INTERFACE"));
}

#[test]
fn emission_lint_covers_all_buckets_and_nested_host_targets() {
    let script = CLIENT_SCRIPT;
    let p = emission_project();
    let check = |code| p.test(&["run", "repo-lint/emissions-corpus", "--no-history"], code);
    let put = |backend: &str, file: &str, data: &str| {
        p.put(&format!("test-data/emissions/{backend}/probe/{file}"), data)
    };
    check(0);
    put("js", "workdir/nested/demo.pkg.kio", "target (js, \"js\") {");
    check(0);
    put(
        "js",
        "workdir/nested/demo.pkg.kio",
        "target (js, \"web\") {",
    );
    assert!(check(1).contains("target name must match"));
    put("js", "workdir/nested/demo.pkg.kio", "target ts {");
    assert!(check(1).contains("target must be js"));
    put("js", "workdir/nested/demo.pkg.kio", "target js {");
    put("js", "run.sh", &format!("{script}trap cleanup EXIT\n"));
    assert!(check(1).contains("leave cleanup to the runner"));
    put(
        "js",
        "run.sh",
        &script.replace("scratch=$PWD", "scratch=/tmp"),
    );
    assert!(check(1).contains("private copy"));
    put("js", "run.sh", &script.replace("cd ", "#cd "));
    assert!(check(1).contains("enter the copied workdir"));
    put("js", "run.sh", &format!("{script}\"$KIO_RUNNER\"\n"));
    assert!(check(1).contains("KIO runner"));
    put("js", "run.sh", script);
    put("js", "ARTIFACT_SHAPE", "");
    assert!(check(1).contains("exactly one empty"));
    p.put("specs/backends/roster_probe.md", "");
    assert!(check(1).contains("no emissions roster entry"));
}

#[test]
fn dependency_lint_uses_head_for_trees_and_checks_ignore_rules_even_with_exemptions() {
    let p = Project::new();
    let run = |code| {
        p.test(
            &["run", "repo-lint/dep-materialization", "--no-history"],
            code,
        )
    };
    assert!(run(1).contains("ls-tree"));
    let case = "test-data/case with spaces";
    let put =
        |file: &str, contents: &str| p.put(&format!("{case}/workdir/nested/{file}"), contents);
    let commit = || {
        p.git(&["add", "-f", "."]);
        p.git(&[
            "-c",
            "user.email=ci@example.invalid",
            "-c",
            "user.name=CI",
            "commit",
            "-qm",
            "fixtures",
        ]);
    };
    p.put("outside/sample.dep.kio", "");
    put("lib.dep.kio", "");
    put("deps/remapped/lib-other/mod.kio", "");
    put("deps/orig/lib-other/mod.kio", "");
    put("deps/orig/lib", "");
    put(".gitignore", "lib-other/\n");
    commit();
    assert!(run(1).contains("no committed materialized tree"));
    p.put(&format!("{case}/SKIP_DEP_MATERIALIZED"), "");
    run(0);
    put(".gitignore", "/lib/\n/orig/\n");
    run(0);
    for rule in ["deps/remapped/lib/", "/deps/orig/", "deps/", "lib/"] {
        put(".gitignore", &format!("{rule}\r\n"));
        assert!(run(1).contains("still ignores"), "{rule}");
    }
    fs::remove_file(p.0.join(case).join("SKIP_DEP_MATERIALIZED")).unwrap();
    put(".gitignore", "");
    put("SKIP_DEP_MATERIALIZED", "");
    run(0);
    for f in ["SKIP_DEP_MATERIALIZED", "deps/orig/lib"] {
        fs::remove_file(p.0.join(case).join("workdir/nested").join(f)).unwrap();
    }
    put("deps/orig/lib/mod.kio", "");
    p.git(&["add", "-f", "."]);
    assert!(run(1).contains("no committed materialized tree"));
    commit();
    let missing = run(1).replace('\\', "/");
    assert!(
        missing.contains("deps/remapped/lib/") && !missing.contains("deps/orig/lib/"),
        "{missing}"
    );
    put("deps/remapped/lib/mod.kio", "");
    commit();
    assert!(run(0).contains("1 dependency-bearing"));
    put("other.dep.kio", "");
    assert!(run(1).contains("other/"));
}

#[test]
fn blog_lint_covers_untracked_posts_and_every_link_on_a_line() {
    let p = Project::new();
    let run = |code| p.test(&["run", "repo-lint/blog-lint", "--no-history"], code);
    run(0);
    let post = "docs/blog/2026-12-31-café.md";
    let header = "# Title\n_By [Test](https://github.com/user)_\n";
    let repo = "https://github.com/jdevuyst/kio";
    let raw = "https://raw.githubusercontent.com/jdevuyst/kio";
    let pin = "abcdef01".repeat(5);
    p.put(post,&format!("{header}[a]({repo}/blob/{pin}/a) [b]({repo}/tree/{pin}) [c]({raw}/{pin}/a) {repo}/issues/27\n"));
    assert!(run(0).contains("1 blog post"));
    for quote in ['‘', '’', '“', '”'] {
        p.put(post, &format!("{header}\n\n{quote}"));
        assert!(run(1).contains("md:5 use straight ASCII quotation marks"));
    }
    p.put(
        post,
        &format!(
            "{header}# Two\n“hi” [a]({repo}/blob/main/a) [b]({repo}/tree/abc) [c]({raw}/{}/a)\n",
            pin.to_uppercase()
        ),
    );
    let report = run(1);
    for issue in [
        "more than one H1",
        "straight ASCII quotation",
        "main",
        "abc",
        &pin.to_uppercase(),
    ] {
        assert!(report.contains(issue), "{report}");
    }
    p.put(post, "_By [Author](https://example.com/gh)_\n");
    p.put("docs/blog/2026-13-01-x.md", header);
    p.put("docs/blog/2026-01-01-.md", header);
    p.put("docs/blog/2026-01-00-x.md", header);
    let report = run(1);
    for issue in ["no H1", "byline", "13-01-x", "01-01-.md", "01-00-x"] {
        assert!(report.contains(issue), "{report}");
    }
}

#[test]
fn handbook_requires_a_compiling_test_and_an_inventory_result() {
    let p = Project::new();
    let file = "kio-rs/handbook_test.rs";
    let run = |status| {
        p.test(
            &["run", "repo-lint/handbook-inventory", "--no-history"],
            status,
        )
    };
    p.put(file, "compile_error!(\"broken registry\");");
    assert!(run(1).contains("broken registry"));
    p.put(file, "#[test] fn check(){panic!(\"wrong keyword\");}");
    assert!(run(1).contains("wrong keyword"));
    p.put(file, "#[test] fn controls(){}");
    assert!(run(1).contains("missing handbook inventory result"));
    p.put(
        file,
        r#"#[test] fn check(){println!("handbook-inventory\t2\t2");}"#,
    );
    assert!(run(0).contains("2 diagnostic articles"));
}

#[test]
fn documentation_checks_run_complete_scripts_and_compare_expected_diagnostics() {
    let p = Project::new();
    let id = "kiodoc/00_success/tutorial";
    let put = |name: &str, value: &str| {
        p.put(
            &format!("test-data/kiodoc-cases/00_success/tutorial/{name}"),
            value,
        )
    };
    let script = "set -u\n\"$KIO_BIN\" doc check\n";
    put("run.sh", script);
    put("expected.stdout", "");
    put("expected.exit", "2");
    put("expected.stderr.grep", "unknown command.*doc");
    assert_eq!(p.test(&["list", "kiodoc"], 0).trim(), id);
    assert!(p.test(&["preview", id], 0).contains("Brush run.sh"));
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let run = || {
        p.command(bin)
            .args(["test", "run", "--no-history", id])
            .env("KIO_BIN", bin)
            .output()
            .unwrap()
    };
    let out = run();
    assert!(out.status.success(), "{out:?}");
    put("expected.stderr.grep", "missing from the actual diagnostic");
    assert_eq!(run().status.code(), Some(1));
    put("expected.stderr.grep", "failure at end");
    put("expected.stdout", "two words\n");
    put("expected.exit", "19");
    put(
        "run.sh",
        r#"set -eu
test "$TMPDIR" = "$TEMP" && test "$TEMP" = "$TMP"
test -d "$TMPDIR"
printf '%s\n' 'two words' > "$TMPDIR/input"
read -r line < "$TMPDIR/input"
printf '%s\n' "$line"
printf 'failure at end\n' >&2
exit 19
"#,
    );
    assert!(p.test(&["preview", "kiodoc"], 0).contains("Brush"));
    let out = run();
    assert!(out.status.success(), "{out:?}");
    put("expected.exit", "0");
    assert_eq!(run().status.code(), Some(1));
    put("run.sh", "if malformed\n");
    p.test(&["preview", id], 2);
}

#[cfg(unix)]
#[test]
fn private_typed_caches_end_with_their_last_case_even_on_failure() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    for name in ["first", "second"] {
        let put = |file, text| {
            p.put(
                &format!("test-data/kiodoc-cases/00_success/{name}/{file}"),
                text,
            )
        };
        put("run.sh", "set -u\n\"$KIO_BIN\" doc check\n");
        put("expected.stdout", "");
        put("expected.stderr", "");
        put("expected.exit", "0");
    }
    p.put(
        "compiler",
        r#"#!/bin/sh
set -eu
if test -f "$TRACE"; then
    IFS= read -r previous < "$TRACE"
    test ! -e "$previous" || { echo "previous case is still present" >&2; exit 19; }
else
    mkdir -p "$KIO_DEBUG_TYPED_CACHE_ROOT"
    touch "$KIO_DEBUG_TYPED_CACHE_ROOT/entry"
    printf '%s\n' "$KIO_DEBUG_TYPED_CACHE_ROOT" > "$TRACE"
    exit "$FIRST"
fi
"#,
    );
    let compiler = p.0.join("compiler");
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    for status in [0, 1] {
        let trace = p.0.join(format!("trace-{status}"));
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args([
                "test",
                "run",
                "--jobs=1",
                "--no-history",
                "kiodoc/00_success/first",
                "kiodoc/00_success/second",
            ])
            .env("TRACE", &trace)
            .env("FIRST", status.to_string())
            .env("KIO_BIN", &compiler)
            .output()
            .unwrap();
        assert!(trace.is_file());
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("PASS kiodoc/00_success/second"),
            "{result:?}"
        );
        assert_eq!(result.status.code(), Some(status), "{result:?}");
    }
}

#[test]
fn retained_statistics_identify_completed_work_without_persistent_history() {
    let p = Project::new();
    p.put("AGENTS.md", "instructions");
    let out = p.test(
        &[
            "run",
            "--no-history",
            "--no-live",
            "--scheduler-stats",
            "--keep-logs=timed",
            BUDGET,
            SKILLS,
        ],
        1,
    );
    let text = fs::read_to_string(p.0.join("timed/run.log")).unwrap();
    let samples = text
        .lines()
        .filter_map(|line| line.strip_prefix("TIMING "))
        .map(|json| serde_json::from_str::<serde_json::Value>(json).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(samples.len(), 1, "{text}");
    let row = &samples[0];
    assert_eq!(row["id"], BUDGET);
    assert_eq!(row["long"], false);
    assert_eq!(row["high_memory"], false);
    assert!(row["service_us"].as_u64().unwrap() > 0);
    assert!(row["occupied_us"].as_u64().unwrap() > 0);
    assert!(row["queue_us"].is_u64());
    assert!(row["start_us"].is_u64());
    assert_eq!(row["peak_bytes"].is_null(), row["samples"] == 0);
    assert!(!out.contains("Finished last"));
    assert!(!p.machine().join("scheduling").exists());
}

#[test]
fn retained_run_records_live_results_and_never_reuses_a_destination() {
    let p = Project::new();
    p.put("AGENTS.md", "instructions");
    let flag = "--keep-logs=logs with spaces";
    let dir = p.0.join("logs with spaces");
    let args = ["run", flag, "--no-live", "--no-history", BUDGET, SKILLS];
    let out = p.test(&args, 1);
    assert!(out.contains("logs with spaces"));
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    let log = read("run.log");
    assert!(!log.contains("TIMING "));
    for msg in [
        "START",
        &format!("PASS {BUDGET}"),
        &format!("FAIL {SKILLS}"),
        "no skill files",
    ] {
        assert!(log.contains(msg), "{log}");
    }
    assert_eq!(read("exit"), "1\n");
    assert_eq!(fs::read_dir(dir.join("checks")).unwrap().count(), 2);
    assert!(!dir.join("work").exists());
    p.test(&args, 2);
    assert_eq!(read("run.log"), log);
    assert_eq!(read("exit"), "1\n");

    let failed = p.test(&["run", "--keep-logs=failed", SKILLS], 1);
    assert!(failed.contains("kio-ci test run --keep-logs "), "{failed}");
    assert!(!failed.contains("kio-ci test run --keep-logs=failed"));
    p.test(&["run", "--keep-logs=bad", "missing-check"], 2);
    assert_eq!(fs::read_to_string(p.0.join("bad/exit")).unwrap(), "2\n");
    p.test(&["preview", BUDGET, "--keep-logs=preview"], 2);
    assert!(!p.0.join("preview").exists());
    p.test(&["run", BUDGET, "--keep-logs="], 2);
    p.test(&["run", BUDGET, "--keep-logs", "--keep-logs=repeat"], 2);
    assert!(!p.0.join("repeat").exists());
}

#[test]
fn default_logs_are_distinct_from_disposable_work_and_history() {
    let p = Project::new();
    p.put("AGENTS.md", "instructions");
    let run = || {
        let output = p.test(&["run", BUDGET, "--keep-logs", "--no-history"], 0);
        let path = PathBuf::from(
            output
                .lines()
                .find_map(|s| s.strip_prefix("Logs: "))
                .unwrap(),
        );
        assert_eq!(path.parent().unwrap().file_name().unwrap(), "runs");
        let machine = path.parent().unwrap().parent().unwrap();
        assert!(machine.parent().unwrap().ends_with("scratchpad/ci"));
        assert!(!machine.join("scheduling").exists());
        assert_eq!(fs::read_to_string(path.join("exit")).unwrap(), "0\n");
        path
    };
    let first = run();
    assert_ne!(first, run());
    assert!(first.join("run.log").is_file());
}

#[cfg(unix)]
#[test]
fn log_destinations_reject_links_and_preserve_unknown_files() {
    let p = Project::new();
    p.put("AGENTS.md", "instructions");
    fs::create_dir(p.0.join("user")).unwrap();
    std::os::unix::fs::symlink("user", p.0.join("alias")).unwrap();
    p.test(&["run", BUDGET, "--keep-logs=alias"], 2);
    assert_eq!(fs::read_dir(p.0.join("user")).unwrap().count(), 0);
    p.put("user/notes", "keep");
    p.test(&["run", BUDGET, "--keep-logs=user"], 2);
    assert_eq!(fs::read_to_string(p.0.join("user/notes")).unwrap(), "keep");
}

#[test]
fn castle_probe_runs_without_a_checkout_corpus_or_host_and_retires_its_fixtures() {
    let p = Project::new();
    let probe = "castle-contract-selftest";
    let preview = p.test(&["preview", probe], 0);
    assert!(preview.lines().any(|row| row == probe), "{preview}");
    assert!(!p.0.join("scratchpad").exists());
    let output = p.test(&["run", probe, "--no-history"], 0);
    assert!(
        output.contains("PASS castle-contract-selftest:"),
        "{output}"
    );
    assert!(!p.0.join("test-data").exists());
    for machine in fs::read_dir(p.0.join("scratchpad/ci")).unwrap() {
        let runs = machine.unwrap().path().join("runs");
        assert!(runs.read_dir().unwrap().next().is_none());
    }
}

#[test]
fn closed_cache_report_pipe_is_an_output_error() {
    let p = Project::new();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .args(["cache", "info"])
        .env("XDG_CACHE_HOME", p.0.join("empty"))
        .stdout(writer)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{error}");
    assert!(error.contains("writing cache output"), "{error}");
    assert!(!error.contains("panicked"), "{error}");
}

#[test]
fn inspect_shared_runner_artifacts_without_writes_or_following_links() {
    let p = Project::new();
    let cache = p.0.join("cache area");
    let run = |args: &[&str], status| {
        let output = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .arg("cache")
            .args(args)
            .env("XDG_CACHE_HOME", &cache)
            .env_remove("KIO_TEST_RUNNER_BUILD_CACHE_SIZE")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(status), "{text}");
        text
    };
    let suite = "--suite=goldens";
    let rust = "--backend=rust";
    let shared = cache.join("kio/goldens/rust");
    assert_eq!(
        run(&["path", suite, rust], 0).trim(),
        shared.to_str().unwrap()
    );
    assert!(run(&["info"], 0).contains("worktrees"));
    assert!(!cache.exists());
    let base = shared.join("v1_85/pinned/key/rlib/v1/rustc-12345678/aarch64-apple-darwin");
    let put = |bucket: &str, file: &str, len: usize| {
        let dir = base.join(bucket).join("f".repeat(64));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(file), vec![1; len]).unwrap();
        fs::write(dir.join("meta.json"), "{}").unwrap();
    };
    put("rlibs", "lib.rlib", 181);
    put("bins", "bin", 75);
    put("tmp", "bin", 91);
    let tmp = base.join("tmp/rlibs").join("1".repeat(64));
    fs::create_dir_all(&tmp).unwrap();
    fs::write(tmp.join("lib.rlib"), "partial").unwrap();
    p.put("cache area/kio/git-deps/repository", "only offline copy");
    p.put("cache area/kio/goldens/rust/unrelated", "keep");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&base, shared.join("link")).unwrap();
    let summary = run(&["info", suite, rust], 0);
    for want in [
        "goldens/rust",
        "libraries 181 B",
        "drivers 75 B",
        "other 108 B",
    ] {
        assert!(summary.contains(want), "{summary}");
    }
    assert!(!summary.contains("git-deps"));
    for (kind, namespace, file) in [
        ("go", "bin", "bin"),
        ("haskell", "bin", "bin"),
        ("swift", "bin", "bin"),
        ("java", "classes", "classes.jar"),
    ] {
        let key =
            p.0.join("custom cache")
                .join(kind)
                .join(kind)
                .join("v1/tool")
                .join(namespace)
                .join("0".repeat(64));
        fs::create_dir_all(&key).unwrap();
        fs::write(key.join(file), "artifact").unwrap();
        let text = run(
            &[
                "info",
                suite,
                &format!("--backend={kind}"),
                "--cache-base=custom cache",
            ],
            0,
        );
        assert!(text.contains("artifacts 8 B"), "{text}");
    }
    #[cfg(unix)]
    {
        assert!(summary.contains("skipped 1 links"));
        std::os::unix::fs::symlink(&cache, p.0.join("linked")).unwrap();
        run(&["info", suite, rust, "--cache-base=linked"], 2);
    }
    assert_eq!(
        run(&["path", suite, rust, "--cache-base=custom cache"], 0).trim(),
        PathBuf::from("custom cache").join("rust").to_str().unwrap()
    );
    for invalid in [
        vec!["path"],
        vec!["path", suite],
        vec!["info", "--suite=../git-deps"],
        vec!["info", "--backend=js"],
        vec!["info", suite, suite],
        vec!["info", rust, rust],
        vec!["info", "--cache-base="],
        vec!["info", "--cache-base=other"],
    ] {
        run(&invalid, 2);
    }
    assert!(run(&["--help"], 0).contains("free-disk-space"));
}

#[test]
fn sweep_shared_runner_artifacts_in_one_explicit_scope() {
    use std::time::{Duration, UNIX_EPOCH};
    let p = Project::new();
    let cache = p.0.join("cache area");
    let base = cache.join("kio/goldens/rust");
    let run = |args: &[&str], budget: &str, status| {
        let output = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .arg("cache")
            .args(args)
            .env("XDG_CACHE_HOME", &cache)
            .env("KIO_TEST_RUNNER_BUILD_CACHE_SIZE", budget)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(status), "{text}");
        text
    };
    let suite = "--suite=goldens";
    let rust = "--backend=rust";
    let gc = ["gc", suite, rust];
    let clear = ["clear", suite, rust];
    let preview = ["clear", suite, rust, "--dry-run"];
    assert!(run(&clear, "8G", 0).contains("Removed 0 entries"));
    assert!(!cache.exists());
    let plant = |partition: &str, bucket: &str, name: &str, time| {
        let ns = base
            .join(partition)
            .join("rlib/v1/rustc-id/target")
            .join(bucket);
        let key = ns.join(name.repeat(64));
        fs::create_dir_all(&key).unwrap();
        fs::write(ns.join(".access"), "").unwrap();
        fs::write(key.join(".lock"), "").unwrap();
        fs::File::create(key.join(".last_used"))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(time))
            .unwrap();
        fs::write(
            key.join(if bucket == "bins" { "bin" } else { "lib.rlib" }),
            [1; 100],
        )
        .unwrap();
        key
    };
    let old = plant("v1/pinned/compiler", "rlibs", "a", 80);
    let driver = plant("v1/pinned/compiler", "bins", "b", 90);
    let second = plant("", "rlibs", "c", 70);
    let mixed = plant("", "bins", "d", 60);
    fs::write(mixed.join("other"), "mine").unwrap();
    let outside = cache.join("kio/git-deps/remote");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("saved"), "only copy").unwrap();
    for bad in [
        vec!["clear"],
        vec!["gc", suite],
        vec!["clear", rust],
        vec!["gc", suite, rust, "--dry-run", "--dry-run"],
        vec!["clear", "--suite=git-deps", rust],
        vec!["info", suite, rust, "--dry-run"],
    ] {
        run(&bad, "8G", 2);
    }
    run(&gc, "0", 2);
    let output = run(&["gc", suite, rust, "--dry-run"], "128", 0);
    assert!(output.contains("Would remove 1 entry (100 B)"), "{output}");
    assert!(old.is_dir() && driver.is_dir() && second.is_dir());
    run(&gc, "128", 0);
    assert!(!old.exists() && driver.is_dir() && second.is_dir());
    let reader = fs::File::open(driver.join(".last_used")).unwrap();
    reader.lock_shared().unwrap();
    let partial = run(&preview, "", 1);
    assert!(
        partial.contains("unavailable entries skipped: 1") && second.is_dir(),
        "{partial}"
    );
    run(&clear, "", 1);
    assert!(driver.is_dir() && !second.exists());
    drop(reader);
    run(&clear, "", 0);
    assert!(!driver.exists());
    assert!(mixed.join("bin").is_file() && mixed.join("other").is_file());
    assert_eq!(
        fs::read_to_string(outside.join("saved")).unwrap(),
        "only copy"
    );
    let custom = plant("", "bins", "e", 60);
    let alt = format!("--cache-base={}", base.parent().unwrap().display());
    run(&["clear", suite, rust, &alt], "", 0);
    assert!(!custom.exists());

    let compiler = plant("", "bins", "e", 61);
    let second = plant("", "bins", "f", 62);
    let peer = cache
        .join("kio/poc/rust")
        .join(second.strip_prefix(&base).unwrap());
    fs::create_dir_all(peer.parent().unwrap()).unwrap();
    fs::rename(&second, &peer).unwrap();
    fs::write(peer.parent().unwrap().join(".access"), "").unwrap();
    for args in [
        &["clear", "runners", "--backend=rust"][..],
        &["clear", "runners", "--suite=poc"],
        &["clear", "runner"],
        &["clear", "runners", "runners"],
    ] {
        run(args, "", 2);
    }
    let preview = run(&["clear", "runners", "--dry-run"], "", 0);
    assert!(
        preview.contains("goldens") && preview.contains("poc"),
        "{preview}"
    );
    assert!(compiler.is_dir() && peer.is_dir());
    let reader = fs::File::open(peer.join(".last_used")).unwrap();
    reader.lock_shared().unwrap();
    run(&["clear", "runners"], "", 1);
    assert!(!compiler.exists() && peer.is_dir());
    drop(reader);
    run(&["clear", "runners"], "", 0);
    assert!(!peer.exists());
    assert!(mixed.join("other").is_file() && outside.join("saved").is_file());
}

#[test]
fn grouped_goldens_draw_per_bucket_and_keep_every_source_check() {
    let p = Project::new();
    for bucket in ["00_success", "10_rejected"] {
        for name in ["first", "second", "third"] {
            let path = format!("test-data/goldens/{bucket}/{name}");
            for (file, data) in [
                (
                    "expected.exit",
                    if bucket == "00_success" {
                        "0\n"
                    } else {
                        "10\n"
                    },
                ),
                ("expected.stdout", ""),
                ("expected.stderr.ignore", ""),
                ("run.check-only", ""),
                ("workdir/a.pkg.kio", ""),
            ] {
                p.put(&format!("{path}/{file}"), data);
            }
        }
    }
    let rejection = "goldens/10_rejected/second";
    let direct = p.test(&["preview", rejection], 0);
    for flag in ["--profile=linux-ci", "--profile=exhaustive"] {
        assert_eq!(p.test(&["preview", flag, rejection], 0), direct);
        p.test(&["preview", flag, rejection, "--impls=js"], 2);
        let bin = env!("CARGO_BIN_EXE_kio-ci");
        let bad = p
            .command(bin)
            .env("KIO_BIN", bin)
            .args(["test", "run", flag, "--no-history", rejection])
            .output()
            .unwrap();
        assert_eq!(bad.status.code(), Some(1), "{bad:?}");
        let log = String::from_utf8(bad.stderr).unwrap();
        assert_eq!(
            log.lines().last().unwrap().trim(),
            format!("kio-ci test run --no-history {rejection}"),
            "{log}"
        );
    }
    let first = "test-data/goldens/00_success/first";
    fs::remove_file(p.0.join(first).join("run.check-only")).unwrap();
    p.put(&format!("{first}/run.args"), "--protocol testapi-print\n");
    p.put(
        &format!("{first}/workdir/a.pkg.kio"),
        "pkg a;\n\nbuild {\n  target js {\n  };\n  target kio-prime {\n  };\n}\n",
    );
    p.put(&format!("{first}/IS_KIO_PRIME"), "");
    p.put(&format!("{first}/DYN_LOAD_PRIME"), "");
    let counts = |args: &[&str]| {
        let out = p.test(args, 0);
        let ids = out
            .lines()
            .filter_map(|line| line.split_once('\t').map(|p| p.0))
            .filter(|id| id.starts_with("goldens/"))
            .collect::<Vec<_>>();
        let (sources, bodies): (Vec<_>, Vec<_>) =
            ids.into_iter().partition(|name| name.ends_with(" [lint]"));
        (
            sources.len(),
            bodies.into_iter().map(str::to_owned).collect::<Vec<_>>(),
        )
    };
    let whole = counts(&["preview", "goldens"]);
    assert_eq!((whole.0, whole.1.len()), (6, 6));
    let draw = counts(&[
        "preview",
        "goldens",
        "--sample-cases=1",
        "--case-seed=example",
    ]);
    assert_eq!((draw.0, draw.1.len()), (6, 2));
    assert!(draw.1[0].starts_with("goldens/00_success/"));
    assert!(draw.1[1].starts_with("goldens/10_rejected/"));
    assert_eq!(
        draw,
        counts(&[
            "preview",
            "--case-coverage=goldens:1",
            "goldens",
            "--case-seed=example"
        ])
    );
    assert_eq!(
        counts(&["preview", "goldens/00_success/first", "--lint-only"]),
        (1, vec![])
    );
    for job in &draw.1 {
        let id = job.strip_suffix(" [suite]").unwrap();
        assert_eq!(counts(&["preview", id]), (0, vec![id.to_owned()]));
        assert_eq!(
            counts(&["preview", id, "--also-lint"]),
            (1, vec![id.to_owned()])
        );
    }
    assert_eq!(counts(&["preview", "goldens/00_success/first"]).0, 0);
    assert_eq!(counts(&["preview", "goldens", "--impls=js"]), whole);
    p.test(&["preview", "goldens", "goldens/00_success/first"], 2);
    let first = "goldens/00_success/first";
    for flag in ["--also-lint", "--compare-kio-prime"] {
        p.test(&["preview", first, "--lint-only", flag], 2);
    }
    for name in ["full", "source", "source [lint]"] {
        p.test(&["preview", &format!("{first}/{name}")], 2);
        let id = format!("goldens/00_success/{name}");
        for file in [
            "expected.exit",
            "expected.stdout",
            "expected.stderr.ignore",
            "run.check-only",
            "workdir/a.pkg.kio",
        ] {
            p.put(
                &format!("test-data/{id}/{file}"),
                if file == "expected.exit" { "0\n" } else { "" },
            );
        }
        assert!(
            p.test(&["preview", &id], 0)
                .contains(&format!("{id}\tkio check"))
        );
    }
    let duplicate = p.test(
        &[
            "preview",
            "goldens/00_success/source",
            "goldens/00_success/source [lint]",
            "--also-lint",
        ],
        2,
    );
    assert!(duplicate.contains("duplicate task"), "{duplicate}");
}

#[test]
fn golden_host_exclusions_preserve_the_source_plan_and_counts() {
    let p = Project::new();
    let case = "goldens/00_success/rust";
    for (file, text) in [
        ("expected.exit", "0\n"),
        ("expected.stdout", ""),
        ("expected.stderr.ignore", ""),
        ("run.args", "--protocol hello"),
        ("workdir/demo.pkg.kio", "build {\n target rust {\n }\n}\n"),
    ] {
        p.put(&format!("test-data/{case}/{file}"), text);
    }
    let output = p.test(&["preview", "goldens", "--impls=js"], 0);
    assert!(
        output.contains("1/1 selected, 0 runnable, 1 excluded, 0 outside selection"),
        "{output}"
    );
    assert!(output.contains("1 lint checks, 1 without a program run"));
    assert!(output.contains(&format!("{case} [lint]\t")));
    assert!(!output.contains(&format!("{case} [suite]\t")));
    p.test(&["preview", case, "--also-lint", "--impls=js"], 2);
}

#[test]
fn failed_frontend_retries_keep_the_comparison_pool_and_source_checks() {
    let p = Project::new();
    let case = "goldens/00_success/frontend";
    for (file, data) in [
        (
            "workdir/app.pkg.kio",
            "pkg app;\nbuild {\n target js {\n }\n}\n",
        ),
        ("run.check-only", ""),
        ("expected.stderr.ignore", ""),
        ("expected.stdout", "intentionally different"),
        ("expected.exit", "0"),
    ] {
        p.put(&format!("test-data/{case}/{file}"), data);
    }
    let bin = env!("CARGO_BIN_EXE_kio-ci");
    let output = p
        .command(bin)
        .env("KIO_BIN", bin)
        .env("KIO_PRIME_BIN", p.compiler_probe())
        .args([
            "test",
            "run",
            case,
            "--also-lint",
            "--compare-kio-prime",
            BUDGET,
            "--impls=js",
            "--all-impls",
            "--impl-seed=17",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{log}");
    let command = log
        .lines()
        .find(|s| {
            s.starts_with("  kio-ci test run ") && s.contains(case) && s.contains("--all-impls")
        })
        .unwrap_or_else(|| panic!("{log}"));
    for option in [
        "--also-lint",
        "--compare-kio-prime",
        "--impls=js",
        "--all-impls",
        "--impl-seed=17",
    ] {
        assert!(command.split_whitespace().any(|arg| arg == option), "{log}");
    }
}

#[test]
fn frontend_verdict_is_independent_of_generated_code_checks() {
    let p = Project::new();
    let id = "goldens/00_success/standalone";
    let put = |file: &str, data: &str| p.put(&format!("test-data/{id}/{file}"), data);
    put(
        "workdir/demo.pkg.kio",
        "pkg demo;\nbuild {\n target js {\n }\n target ts {\n }\n}\n",
    );
    put("expected.stdout", "");
    put("expected.stderr", "");
    put("expected.exit", "0");
    let compare = "--compare-kio-prime";
    for (marker, text, body) in [
        ("run.check-only", "", "kio check"),
        (
            "run.sh",
            "# ROUTING: case-binary\necho ok\n",
            "Brush run.sh",
        ),
    ] {
        put(marker, text);
        for selection in [&["goldens"][..], &[id, compare]] {
            let both = p.test(
                &[&["preview", "--impls=js,ts", "--all-impls"][..], selection].concat(),
                0,
            );
            assert_eq!(both.matches(body).count(), 1, "{both}");
            assert_eq!(
                both.matches("compare direct and Kio′ output").count(),
                2,
                "{both}"
            );
            assert!(both.contains("tsc "), "{both}");
            assert!(!both.contains("QuickJS"), "{both}");
        }
        let other = p.test(&["preview", "goldens", "--impls=swift"], 0);
        assert!(
            other.contains(body) && !other.contains("compare direct"),
            "{other}"
        );
        p.test(&["preview", id, compare, "--impls=swift"], 2);
        for args in [
            vec!["preview", id],
            vec!["preview", id, "--lint-only"],
            vec!["preview", id, "--also-lint"],
        ] {
            assert!(!p.test(&args, 0).contains("compare direct"));
        }
        put("expected.exit", "14");
        // A script may reject a different package from the original.
        let negative = p.test(&["preview", "goldens", "--impls=js"], 0);
        assert_eq!(
            negative.contains("compare direct"),
            marker == "run.sh",
            "{negative}"
        );
        put("expected.exit", "0");
        fs::remove_file(p.0.join(format!("test-data/{id}/{marker}"))).unwrap();
    }
    put("run.check-only", "");
    put("IS_KIO_PRIME", "");
    let direct = p.test(&["preview", "kio-prime"], 0);
    assert!(
        direct.contains("kio-prime check") && direct.contains("compare direct"),
        "{direct}"
    );
    put("workdir/demo.pkg.kio", "pkg demo;\n");
    assert!(
        !p.test(&["preview", "goldens", "--impls=js"], 0)
            .contains("compare direct")
    );
}

#[test]
fn golden_scripts_compare_the_original_package_when_it_has_a_target() {
    let p = Project::new();
    let case = "goldens/00_success/script";
    for (file, text) in [
        ("expected.exit", "0\n"),
        ("expected.stdout", ""),
        ("expected.stderr.ignore", ""),
        ("run.sh", "#!/bin/sh\ntrue\n"),
        ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
    ] {
        p.put(&format!("test-data/{case}/{file}"), text);
    }
    let description = |name: &str| p.test(&["preview", name, "--impls=js"], 0);
    let full = description("goldens");
    assert!(full.contains("Brush run.sh"), "{full}");
    assert!(full.contains("compare direct and Kio′ output"), "{full}");
    assert!(!description(case).contains("compare direct and Kio′ output"));
    p.put(
        &format!("test-data/{case}/workdir/guest/guest.pkg.kio"),
        "pkg guest;\n",
    );
    let retry = p.test(
        &[
            "preview",
            case,
            "--impls=js",
            "--also-lint",
            "--compare-kio-prime",
        ],
        0,
    );
    assert!(
        retry.contains("compare direct and Kio′ output if buildable"),
        "{retry}"
    );
    fs::remove_file(p.0.join(format!("test-data/{case}/workdir/guest/guest.pkg.kio"))).unwrap();
    fs::remove_file(p.0.join(format!("test-data/{case}/workdir/demo.pkg.kio"))).unwrap();
    assert!(!description("goldens").contains("compare direct and Kio′ output"));
}

#[test]
fn prime_frontend_selects_eligible_goldens_independently() {
    let p = Project::new();
    for case in ["direct", "surface", "optout", "second"] {
        let prefix = format!("test-data/goldens/00_success/{case}");
        let put = |file: &str, text: &str| p.put(&format!("{prefix}/{file}"), text);
        put("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n");
        put("expected.exit", "0\n");
        put("expected.stdout", "");
        put("expected.stderr.ignore", "");
        put("run.args", "--protocol basic");
        if case != "surface" {
            put("IS_KIO_PRIME", "");
        }
        if case == "optout" {
            put("SKIP_KIO_PRIME_RUN", "reason");
        }
    }
    let eligible = p.test(&["list", "kio-prime"], 0);
    assert_eq!(
        eligible.trim(),
        "kio-prime/00_success/direct\nkio-prime/00_success/second"
    );
    let selected = p.test(
        &[
            "preview",
            "kio-prime",
            "--sample-cases=1",
            "--case-seed=review",
        ],
        0,
    );
    assert_eq!(
        selected.matches("kio-prime build js").count(),
        1,
        "{selected}"
    );
    assert_eq!(selected.matches(" [lint]\t").count(), 2, "{selected}");
    assert!(!selected.contains("kio test"));
    let single = p.test(&["preview", "kio-prime/00_success/direct"], 0);
    assert!(
        single.contains("kio-prime build js") && !single.contains("--impls="),
        "{single}"
    );
    for case in ["surface", "optout"] {
        p.test(&["preview", &format!("kio-prime/00_success/{case}")], 2);
    }
    p.test(&["preview", "kio-prime", "--impls=rust"], 2);
    let script = "test-data/goldens/00_success/direct";
    fs::remove_file(p.0.join(script).join("run.args")).unwrap();
    p.put(&format!("{script}/run.sh"), "#!/bin/sh\ntrue\n");
    let out = p.test(
        &[
            "preview",
            "kio-prime/00_success/direct",
            "--also-lint",
            "--compare-kio-prime",
        ],
        0,
    );
    assert!(
        out.contains("Brush run.sh") && out.contains("compare direct and Kio′ output"),
        "{out}"
    );
}

#[cfg(unix)]
#[test]
fn direct_prime_reuses_its_selected_executable_for_round_trips() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let p = Project::new();
    let dir = "test-data/goldens/00_success/direct";
    for (file, text) in [
        ("workdir/demo.pkg.kio", "build {\n target js {\n }\n}\n"),
        ("workdir/demo.kio", "mod demo;\n"),
        ("IS_KIO_PRIME", ""),
        ("expected.exit", "0\n"),
        ("expected.stdout", ""),
        ("expected.stderr", ""),
        ("run.sh", "\"$KIO_BIN\" --version\n"),
    ] {
        p.put(&format!("{dir}/{file}"), text);
    }
    let script = r#"#!/bin/sh
set -eu
case "$*" in
    'fmt --check workdir'|--version) exit 0 ;;
    'debug kio-prime-roundtrip-package '*) cat "$3"; exit 0 ;;
    '--no-cache build __kio_roundtrip_target __kio_roundtrip_prime '*)
        mkdir __kio_roundtrip_target __kio_roundtrip_prime
        cp demo.* __kio_roundtrip_prime/
        printf '%s\n' "$0" >> "$TRACE" ;;
    '--no-cache build --ignore-warning '*)
        mkdir __kio_roundtrip_target
        printf '%s\n' "$0" >> "$TRACE" ;;
    check|'--no-cache check') ;;
    *) echo "unexpected: $*" >&2; exit 42 ;;
esac
printf '{"package":"demo","root":"%s","warnings":[],"operational":{}}\n' "$PWD" >"$KIO_DEBUG_CORPUS_WARNING_REPORT"
"#;
    let exe = |name| {
        p.put(name, script);
        let path = p.0.join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let prime = exe("separate-prime");
    let kio = exe("kio");
    let sibling = exe("kio-prime");
    let linked = p.0.join("selection/kio");
    fs::create_dir(linked.parent().unwrap()).unwrap();
    symlink(&kio, &linked).unwrap();
    symlink(&prime, linked.with_file_name("kio-prime")).unwrap();
    let run = |full: Option<&std::path::Path>, explicit: bool, expected: &std::path::Path| {
        let mut cmd = p.command(env!("CARGO_BIN_EXE_kio-ci"));
        if let Some(path) = full {
            cmd.env("KIO_BIN", path);
        }
        if explicit {
            cmd.env("KIO_PRIME_BIN", &prime);
        }
        let trace = p.0.join("trace");
        fs::write(&trace, "").unwrap();
        let out = cmd
            .args([
                "test",
                "run",
                "--no-history",
                "kio-prime/00_success/direct",
                "--also-lint",
                "--compare-kio-prime",
            ])
            .env("KIO_RUNNER", &kio)
            .env("TRACE", &trace)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let expected = expected.canonicalize().unwrap();
        let trace = fs::read_to_string(trace).unwrap();
        assert_eq!(
            trace.lines().map(PathBuf::from).collect::<Vec<_>>(),
            [expected.clone(), expected]
        );
    };
    run(None, true, &prime);
    run(Some(&kio), true, &prime);
    run(Some(&kio), false, &sibling);
    run(Some(&linked), false, &prime);

    // An internal compiler error cannot establish that a direct build is
    // unsupported, even if a separate direct invocation would reject it.
    let broken = script.replace(
        "mkdir __kio_roundtrip_target __kio_roundtrip_prime",
        "exit 1",
    ).replace(
        "    check|'--no-cache check')",
        "    '--no-cache build __kio_roundtrip_target --package '*) exit 40 ;;\n    check|'--no-cache check')",
    );
    fs::write(&prime, broken).unwrap();
    let out = p
        .command(env!("CARGO_BIN_EXE_kio-ci"))
        .args([
            "test",
            "run",
            "--no-history",
            "kio-prime/00_success/direct",
            "--also-lint",
            "--compare-kio-prime",
        ])
        .env("KIO_BIN", &kio)
        .env("KIO_PRIME_BIN", &prime)
        .env("KIO_RUNNER", &kio)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && error.contains("combined direct"),
        "{out:?}"
    );
}

#[test]
fn dynamic_loader_uses_the_marked_guest_and_its_own_runner() {
    let p = Project::new();
    for name in ["marked", "ordinary"] {
        let dir = format!("test-data/goldens/00_success/{name}");
        let put = |file: &str, text: &str| p.put(&format!("{dir}/{file}"), text);
        put("expected.exit", "0\n");
        put("expected.stdout", "hello\n");
        put("expected.stderr.ignore", "");
        put("run.args", "--protocol testapi-print\n");
        put(
            "workdir/hello.pkg.kio",
            "pkg hello;\n\nbuild {\n  target js {\n  };\n  target kio-prime {\n    out \"out/kio-prime/\";\n  };\n}\n",
        );
        if name == "marked" {
            put("DYN_LOAD_PRIME", "");
        }
    }
    let name = "dyn-load-prime/00_success/marked";
    assert_eq!(p.test(&["list", "dyn-load-prime"], 0).trim(), name);
    let out = p.test(&["preview", "dyn-load-prime"], 0);
    for part in [
        "kio test then kio build kio-prime",
        "dyn_load_prime",
        "--protocol testapi-print out/kio-prime",
        " [lint]\t",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    assert!(!out.contains("compare direct") && !out.contains("kio build js"));
    p.test(&["preview", "dyn-load-prime/00_success/ordinary"], 2);
    p.test(&["preview", name, "--impls=js"], 2);
    p.put(
        "test-data/goldens/00_success/marked/SKIP_DYN_LOAD_PRIME",
        "conflict",
    );
    assert!(
        p.test(&["preview", name], 2)
            .contains("both DYN_LOAD_PRIME and SKIP_DYN_LOAD_PRIME")
    );
}

#[test]
fn verifier_scope_activation_and_finite_smoke_set_are_independent_of_the_host_draw() {
    let p = Project::new();
    for name in ["a", "b", "c"] {
        let path = format!("test-data/goldens/00_success/{name}");
        for (file, data) in [
            ("expected.exit", "0\n"),
            ("expected.stdout", ""),
            ("expected.stderr.ignore", ""),
            ("run.args", "--protocol testapi-print\n"),
            (
                "workdir/demo.pkg.kio",
                "pkg demo;\n\nbuild {\n  target js {\n  };\n  target kio-prime {\n  };\n}\n",
            ),
            ("IS_KIO_PRIME", ""),
            ("DYN_LOAD_PRIME", ""),
        ] {
            p.put(&format!("{path}/{file}"), data);
        }
    }
    let set_smoke = |cases: &str| {
        p.put(
            "test-data/meta/goldens.toml",
            &format!("loader-smoke = [{cases}]\ncache-isolation = 'a'\nrust-output = ['c']\ncompare-kio-prime = []\n"),
        );
    };
    set_smoke("'b'");
    let counts = |args: &[&str]| {
        let out = p.test(
            &[&["preview", "goldens", "--case-seed=review"][..], args].concat(),
            0,
        );
        let count = |suite: &str, suffix: &str| {
            out.lines()
                .filter_map(|line| line.split_once('\t'))
                .filter(|(name, _)| name.starts_with(suite) && name.ends_with(suffix))
                .count()
        };
        (
            count("goldens/", " [suite]"),
            count("kio-prime/", " [suite]"),
            count("dyn-load-prime/", " [suite]"),
            count("dyn-load-prime/", " [lint]"),
        )
    };
    let parent = "--case-coverage=goldens:1";
    let direct = "--case-coverage=kio-prime:2";
    let dynamic = "--case-coverage=dyn-load-prime:smoke";
    let add = "--impl-verification=dyn-load-prime";
    for profile in ["--profile=linux-ci", "--profile=exhaustive"] {
        assert_eq!(counts(&[profile, "--impls=js", add, parent]), (1, 0, 1, 3));
        assert_eq!(
            counts(&[profile, "--impls=js@es2020", "--all-cases"]),
            (3, 0, 0, 0)
        );
        assert_eq!(
            counts(&[profile, "--discover-impls", "--sample-cases=2"]),
            (2, 2, 2, 3)
        );
    }
    assert_eq!(counts(&[parent]), (1, 1, 1, 3));
    assert_eq!(counts(&[direct, parent, dynamic]), (1, 2, 1, 3));
    assert_eq!(counts(&[dynamic, parent, direct]), (1, 2, 1, 3));
    assert_eq!(counts(&["--all-cases"]), (3, 3, 3, 3));
    assert_eq!(counts(&["--impls=js"]), (3, 0, 0, 0));
    assert_eq!(counts(&["--impls=js", add, dynamic]), (3, 0, 1, 3));
    assert_eq!(
        counts(&["--impls=js", "--impl-verification=kio-prime"]),
        (3, 3, 0, 0)
    );
    assert_eq!(counts(&["--exclude=kio-prime"]), (3, 0, 3, 3));
    let smoke = p.test(&["preview", "dyn-load-prime", dynamic], 0);
    assert!(
        smoke.contains("dyn-load-prime/00_success/b [suite]\t") && !smoke.contains("/a [suite]\t"),
        "{smoke}"
    );
    for invalid in [
        vec!["--impls=js", direct],
        vec![add, add],
        vec![add, "--exclude=dyn-load-prime"],
        vec!["--impl-verification=js"],
        vec!["--case-coverage=kio-prime:smoke"],
    ] {
        p.test(&[&["preview", "goldens"][..], &invalid].concat(), 2);
    }
    p.test(&["preview", "kio-prime", add], 2);
    set_smoke("'c'");
    let changed = p.test(&["preview", "dyn-load-prime", dynamic], 0);
    assert!(
        changed.contains("dyn-load-prime/00_success/c [suite]\t")
            && !changed.contains("/b [suite]\t"),
        "{changed}"
    );
    let rejected = |reason: &str| {
        for action in ["preview", "run"] {
            let error = p.test(&[action, "dyn-load-prime", dynamic], 2);
            assert!(error.contains(reason), "{error}");
        }
    };
    set_smoke("");
    rejected("loader-smoke needs at least one success case");
    set_smoke("'a', 'a'");
    rejected("duplicate loader-smoke case");
    set_smoke("'a', 'missing'");
    rejected("case outside the selected cohort: 00_success/missing");
    set_smoke("'c'");
    fs::remove_file(p.0.join("test-data/goldens/00_success/c/DYN_LOAD_PRIME")).unwrap();
    rejected("case outside the selected cohort: 00_success/c");
    set_smoke("'a', 'c'");
    rejected("case outside the selected cohort: 00_success/c");
}

#[test]
fn fresh_installer_rejects_reuse_and_preserves_failure_evidence() {
    let project = Project::new();
    let receipt = project.0.join("receipt dir");
    let root = project.0.join("new empty store");
    let command = |dir: &std::path::Path| {
        let mut cmd = project.command(env!("CARGO_BIN_EXE_kio-ci"));
        cmd.args(["toolchain", "test-install"]).arg(dir);
        cmd
    };
    assert!(!command(&receipt).output().unwrap().status.success());
    assert!(!receipt.exists());
    let invoke = |dir: &std::path::Path| {
        let out = command(dir)
            .env("KIO_TOOLCHAINS_ROOT", &root)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    assert!(invoke("relative".as_ref()).contains("absolute"));
    assert!(!root.exists());
    assert!(invoke(&root.join("receipt")).contains("outside"));
    assert!(!root.exists());
    // A real commit with an incomplete configuration fails before any download.
    project.put("ci/bootstrap.sh", "fixture");
    project.git(&["add", "ci/bootstrap.sh"]);
    project.git(&[
        "-c",
        "user.name=CI",
        "-c",
        "user.email=ci@example.invalid",
        "commit",
        "-qm",
        "installer",
    ]);

    invoke(&receipt);
    let before = fs::read_to_string(receipt.join("receipt.txt")).unwrap();
    assert!(
        before.contains("failure:")
            && before.contains("exit: 2")
            && before.contains("elapsed-seconds:"),
        "{before}"
    );
    assert!(root.is_dir());
    assert!(
        before.contains("source: ") && before.contains("platform: "),
        "{before}"
    );
    let hashes = fs::read_to_string(receipt.join("inputs.sha256")).unwrap();
    assert!(hashes.ends_with("  ci/bootstrap.sh\n"), "{hashes}");
    assert_eq!(hashes.split_once(' ').unwrap().0.len(), 64);
    let second = project.0.join("second");
    assert!(invoke(&second).contains("requires a new store"));
    fs::write(root.join("keep"), "existing").unwrap();
    assert!(invoke(&project.0.join("third")).contains("requires a new store"));
    assert_eq!(fs::read_to_string(root.join("keep")).unwrap(), "existing");
    invoke(&receipt);
    assert_eq!(
        fs::read_to_string(receipt.join("receipt.txt")).unwrap(),
        before
    );
}
