//! Record the scheduler state and the exact compiler calls made by a test.
use std::fs;

fn main() {
    use std::io::Write;
    let argv = std::env::args().skip(1).collect::<Vec<_>>();
    if let Some(log) = std::env::var_os("PROXY_PROBE").filter(|_| argv == ["check"]) {
        let root = std::path::PathBuf::from(std::env::var_os("KIO_DEBUG_TYPED_CACHE_ROOT").unwrap());
        let bin = root.with_file_name("bin");
        let exe = |name| format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let present = if !bin.join(exe("kio")).is_file() {
            "none"
        } else if fs::read_dir(bin).unwrap().any(|entry| entry.unwrap().path().join(exe("kio-runner")).is_file()) {
            "host"
        } else {
            "compiler"
        };
        fs::write(log, present).unwrap();
        return;
    }
    if let Some(log) = std::env::var_os("CLEAN_PROBE"){
        if argv.starts_with(&["debug".into(),"package-paths".into()]){
            assert_eq!(argv.len(),3);
            let cache=std::env::var("PROBE_CACHE").unwrap();
            println!(r#"[[{{"dir":"","cache":"{cache}","build":["out/js"],"doc":["out/docs"]}}]]"#);
        }else{
            let mut log=fs::OpenOptions::new().append(true).open(log).unwrap();
            writeln!(log,"{}",argv.join(" ")).unwrap();
        }
        return;
    }
    if let Some(log) = std::env::var_os("SOURCE_PROBE") {
        let cwd = std::env::current_dir().unwrap();
        let held = std::env::var("KIO_CI_SCHEDULE_HELD").unwrap();
        if argv.first().is_some_and(|s| s == "fmt") && cwd.ends_with("broken") {
            assert_eq!(held, "work,compiler");
            let path = std::path::Path::new(&argv[1]);
            if path == std::path::Path::new("workdir") || path.ends_with("a.kio") {
                std::process::exit(11);
            }
            if path.ends_with("demo.pkg.kio") {
                return;
            }
            assert!(path.ends_with("b.kio"));
            fs::write(path, "formatted").unwrap();
            return;
        }
        let (op, case) = if argv == ["fmt", "workdir"] {
            assert_eq!(held, "work,compiler");
            ("fmt", cwd.as_path())
        } else {
            assert_eq!(argv, ["dep", "fetch"]);
            assert_eq!(held, "work");
            ("fetch", cwd.parent().unwrap())
        };
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .unwrap();
        writeln!(log, "{op} {}", case.file_name().unwrap().to_str().unwrap()).unwrap();
        return;
    }
    if let Ok(mode) = std::env::var("WATCH_PROBE") {
        assert_eq!(argv, ["build"]);
        assert_eq!(
            std::env::var("KIO_CI_SCHEDULE_HELD").unwrap(),
            "cargo,compiler"
        );
        let file = "src/nested/file.rs";
        let previous = fs::read_to_string(file).unwrap();
        if mode == "once" {
            std::process::exit(17)
        }
        let mut builds = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("builds")
            .unwrap();
        writeln!(builds, "{previous}").unwrap();
        if previous == "original" {
            fs::write(file, "changed").unwrap();
        } else {
            fs::remove_file("Cargo.toml").unwrap();
        }
        std::thread::sleep(std::time::Duration::from_secs(30));
        fs::write("undrained", "late").unwrap();
        std::process::exit(99);
    }
    if argv == ["--version"] {
        let exe = std::env::current_exe().unwrap();
        println!("{}", exe.file_stem().unwrap().to_str().unwrap());
        return;
    }
    if argv == ["check"] || argv == ["--no-cache", "check"] {
        assert_eq!(
            std::env::var("KIO_DEBUG_CORPUS_WARNING_SCOPE").unwrap(),
            "full"
        );
        assert_eq!(
            std::env::var("KIO_CI_SCHEDULE_HELD").unwrap(),
            "work,compiler"
        );
        let report = std::env::var_os("KIO_DEBUG_CORPUS_WARNING_REPORT").unwrap();
        let dir = std::env::current_dir().unwrap();
        let name = if dir.join("greeter.pkg.kio").is_file() {
            "greeter"
        } else {
            "demo"
        };
        fs::write("observed", argv.join(" ")).unwrap();
        fs::write(
            report,
            format!(r#"{{"root":{dir:?},"package":"{name}","warnings":[],"operational":{{}}}}"#),
        )
        .unwrap();
        return;
    }
    let expected_jobs = std::env::var("KIO_CI_EXPECTED_SHARED_JOBS").unwrap();
    let args = match argv
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["dep", "fetch"] => "dep fetch",
        ["test"] => "test",
        ["build", "js"] => "build js",
        _ => panic!("unexpected compiler arguments: {argv:?}"),
    };
    let root = std::env::var_os("KIO_DEBUG_TYPED_CACHE_ROOT").unwrap();
    assert!(std::path::Path::new(&root).is_absolute());
    let held = std::env::var("KIO_CI_SCHEDULE_HELD").unwrap();
    assert_eq!(
        held,
        if args == "dep fetch" {
            "work"
        } else {
            "work,compiler"
        }
    );
    assert_eq!(
        std::env::var("KIO_CI_SCHEDULE_JOBS").unwrap(),
        expected_jobs
    );
    let inherited = if std::env::var_os("FETCH_READY").is_some() {
        "3"
    } else {
        "1"
    };
    assert_eq!(
        std::env::var("KIO_CI_SCHEDULE_COMPILER_JOBS").unwrap(),
        inherited
    );
    if args == "dep fetch"
        && let Some(marker) = std::env::var_os("FETCH_READY")
    {
        let peer = std::path::PathBuf::from(std::env::var_os("PEER_READY").unwrap());
        fs::write(marker, []).unwrap();
        let start = std::time::Instant::now();
        while !peer.is_file() {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(60),
                "other fetch never started"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let mut log = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("actions")
        .unwrap();
    writeln!(log, "{args}").unwrap();
    if args == "test" && std::path::Path::new("reject").is_file() {
        std::process::exit(50)
    }
}
