use super::*;

#[test]
fn budgets_and_selection() {
    let options_for = |args: &[&str]| {
        options(&args.iter().map(OsString::from).collect::<Vec<_>>())
            .unwrap()
            .unwrap()
    };
    let all = options_for(&[]);
    assert_eq!((all.target, all.budget), (None, 180));
    let one = options_for(&["--timeout", "45", "--target=lex"]);
    assert_eq!((one.target.as_deref(), one.budget), (Some("lex"), 45));
    let one = options_for(&["--timeout=9", "--target", "parse"]);
    assert_eq!((one.target.as_deref(), one.budget), (Some("parse"), 9));
}

#[test]
fn only_matching_fresh_artifacts_count() {
    self_test().unwrap();
    let root = crate::scratch::new_directory(&env::temp_dir(), "fuzz evidence ").unwrap();
    let artifacts = root.join("scratchpad/reports/fuzz");
    fs::create_dir_all(&artifacts).unwrap();
    let earlier = artifacts.join("crash-prior");
    fs::write(&earlier, "earlier").unwrap();
    let mut retained = 1;
    for (status, file, accepted) in [
        (Some(0), None, true),
        (Some(77), Some("crash-control"), true),
        (Some(70), Some("timeout-control"), true),
        (Some(71), Some("oom-control"), true),
        (Some(77), None, false),
        (Some(1), Some("crash-other"), false),
        (Some(0), Some("crash-other"), false),
        (Some(77), Some("oom-control"), false),
        (None, None, false),
        (None, Some("timeout-control"), false),
    ] {
        let evidence = crate::scratch::new_report(&root, "fuzz").unwrap();
        assert_eq!(evidence.parent(), Some(artifacts.as_path()));
        let result = run_target(
            &root,
            &evidence,
            "lex",
            2,
            Command::new("unused"),
            |cmd, limit| {
                assert_eq!(limit, 6);
                let args = cmd.get_args().collect::<Vec<_>>();
                assert_eq!(args[0], root.join("corpus/lex"));
                assert_eq!(args[2..], ["-max_total_time=2", "-timeout=2"]);
                let prefix = args[1]
                    .to_str()
                    .unwrap()
                    .strip_prefix("-artifact_prefix=")
                    .unwrap();
                assert!(prefix.ends_with(std::path::MAIN_SEPARATOR));
                let run = Path::new(prefix);
                assert_eq!(run, evidence.join("lex"));
                assert_eq!(fs::read_dir(run)?.count(), 0);
                if let Some(file) = file {
                    fs::write(run.join(file), "control")?;
                    retained += 1;
                }
                status
                    .map(exit_status)
                    .ok_or(io::ErrorKind::TimedOut.into())
            },
        );
        assert_eq!(result.is_ok(), accepted, "{status:?} {file:?}");
        if status.is_none() {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        }
        if file.is_none() {
            fs::remove_dir(&evidence).unwrap();
        }
        assert_eq!(fs::read_dir(&artifacts).unwrap().count(), retained);
        assert_eq!(fs::read_to_string(&earlier).unwrap(), "earlier");
    }
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
fn exit_status(code: i32) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    ExitStatus::from_raw(code << 8)
}

#[cfg(windows)]
fn exit_status(code: i32) -> ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    ExitStatus::from_raw(code as u32)
}

#[test]
fn watchdog_reaps_an_unresponsive_child() {
    const CHILD: &str = "KIO_TEST_FUZZ_WATCHDOG";
    if env::var_os(CHILD).is_some() {
        std::thread::sleep(Duration::from_secs(10));
        return;
    }
    let mut child = Command::new(env::current_exe().unwrap());
    child.env(CHILD, "1").args([
        "--exact",
        "reports::fuzz::tests::watchdog_reaps_an_unresponsive_child",
    ]);
    assert_eq!(
        watchdog(child, 1).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
}
