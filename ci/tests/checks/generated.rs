use super::{BUCKETS, Project};

const CHECK: &str = "fmt-comment-conservation";

#[test]
fn preview_resolves_the_generator_once_without_building() {
    let p = Project::new();
    let preview = p.test(&["preview", CHECK], 0);
    let n = preview
        .trim()
        .strip_prefix("fmt-comment-conservation\tcount=8 seed=")
        .unwrap();
    assert_eq!(
        p.test(&["preview", CHECK, &format!("--gen-seed={n}")], 0),
        preview
    );
    for args in [
        vec!["preview", CHECK, "--gen-count=0"],
        vec!["preview", BUCKETS, "--gen-seed=4"],
        vec!["preview", CHECK, "--gen-seed=-1"],
        vec!["preview", CHECK, "--gen-seed=0", "--gen-seed=4"],
        vec![
            "preview",
            CHECK,
            BUCKETS,
            "--exclude=fmt-comment-conservation",
            "--gen-count=4",
        ],
    ] {
        p.test(&args, 2);
    }
}

#[cfg(unix)]
#[test]
fn raw_and_canonical_comment_failures_replay_the_original_batch() {
    use std::{env, fs, os::unix::fs::PermissionsExt};
    let p = Project::new();
    p.distribution();
    p.put("test-data/goldens/00_success/demo/expected.exit", "0\n");
    p.git(&["add", "test-data"]);
    p.put(
        "bin/cargo",
        r#"#!/bin/sh
set -eu
if [ ! -f generator ]; then . ./fixture-cargo.sh; fi
if [ "$1" = test ]; then
  test "$*" = 'test --all-features --test fmt_comment_conservation'
  test "$KIO_DEBUG_FMT_RAW_SEED" = 42
  grep -q second "$KIO_DEBUG_FMT_RAW_GENERATED_DIR/sub dir/b.kio"
  if [ "$FAULT" = raw ]; then echo 'raw input rejected' >&2; exit 1; fi
  exit 0
fi
test "$1 $2" = 'build --target-dir'
mkdir -p "$3/debug"
if [ -f generator ]; then
  cp generator "$3/debug/kio-gen"
  chmod +x "$3/debug/kio-gen"
else
  for name in kio kio-prime; do cp kio "$3/debug/$name"; chmod +x "$3/debug/$name"; done
fi
"#,
    );
    fs::set_permissions(p.0.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    p.put(
        "ci/infra/kio-gen-rs/generator",
        r#"#!/bin/sh
set -eu
test "$1" = --output
dir=$2
shift 2
test "$*" = '--count 2 --seed 42 --valid-fraction 1.0 --jobs 1'
mkdir -p "$dir/sub dir"
printf 'first\n\nline\n' >"$dir/a.kio"
echo second >"$dir/sub dir/b.kio"
echo invalid >"$dir/not-valid.kio"
"#,
    );
    p.put(
        "kio-rs/kio",
        r#"#!/bin/sh
set -eu
test "$*" = 'fmt -'
text=$(cat)
case "$text" in
  invalid) exit 11 ;;
  *comment*)
    case "$FAULT" in
      lost) exit 0 ;;
      parse) exit 11 ;;
    esac
    if [ "$text" = 'second // comment3' ]; then :; elif [ "$text" != 'first // comment1

line // comment2' ]; then exit 9; fi ;;
  *) case "$FAULT" in empty) exit 11 ;; first) exit 7 ;; esac ;;
esac
printf '%s\n' "$text"
"#,
    );
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for (fault, detail) in [
        ("", "3 markers across 2 files"),
        ("raw", "raw input rejected"),
        ("lost", "missing marker"),
        ("parse", "formatter after injection failed"),
        ("first", "initial formatter failed"),
        ("empty", "no formattable files"),
    ] {
        let result = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .env("FAULT", fault)
            .env("PATH", &path)
            .args([
                "test",
                "run",
                CHECK,
                BUCKETS,
                "--gen-count=2",
                "--gen-seed=42",
                "--no-history",
                "--no-live",
            ])
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            result.status.code(),
            Some(i32::from(!fault.is_empty())),
            "{log}"
        );
        assert!(log.contains(detail), "{log}");
        if !fault.is_empty() {
            assert!(log.contains("kio-ci test run fmt-comment-conservation --gen-count=2 --gen-seed=42 --no-history"),"{log}");
        }
    }
}

#[test]
fn generated_preview_distinguishes_programs_from_formatter_samples() {
    let p = Project::new();
    let names = [
        "preview",
        "generative-tests",
        CHECK,
        "--gen-seed=127",
        "--impls=js",
    ];
    let preview = p.test(&names, 0);
    assert!(
        preview.contains("generative-tests\tcount=200 seed=127"),
        "{preview}"
    );
    assert!(
        preview.contains("fmt-comment-conservation\tcount=8 seed=127"),
        "{preview}"
    );
    p.test(&["preview", "generative-tests", "--sample-cases=1"], 2);
    for extras in [&[][..], &[CHECK][..]] {
        let mut args = vec![
            "preview",
            "generative-tests/00_success/prog_000001",
            "--impls=js",
        ];
        args.extend_from_slice(extras);
        assert!(p.test(&args, 2).contains("--gen-seed"));
    }
    assert!(!p.0.join("scratchpad").exists());
}

#[cfg(unix)]
#[test]
fn observed_runtime_value_is_a_separate_law_and_retries_keep_the_batch() {
    use std::{env, fs, os::unix::fs::PermissionsExt};
    let p = Project::new();
    let exe = |name: &str, body: &str| {
        p.put(name, &format!("#!/bin/sh\nset -eu\n{body}\n"));
        let file = p.0.join(name);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        file
    };
    exe(
        "bin/cargo",
        r#"
test "$1 $2" = 'build --target-dir'
mkdir -p "$3/debug"
cp generator "$3/debug/kio-gen"
chmod +x "$3/debug/kio-gen"
"#,
    );
    exe(
        "ci/infra/kio-gen-rs/generator",
        r#"
test "$1" = --output
dir=$2
shift 2
test "$*" = '--count 2 --seed 7 --jobs 1'
for index in 0 1; do
  case_dir="$dir/00_success/prog_00000$index"
  mkdir -p "$case_dir/workdir/src"
  echo 0 >"$case_dir/expected.exit"
  echo trace >"$case_dir/expected.stdout"
  touch "$case_dir/expected.stderr.ignore"
  printf 'build {\n target js {\n }\n}\n' >"$case_dir/workdir/prog.pkg.kio"
  echo 'mod broken {' >"$case_dir/workdir/src/prog.kio"
  case "$index:$FAULT" in
    1:script) echo false >"$case_dir/run.sh" ;;
    1:protocol) printf 'generated-core-main\nfalse\n' >"$case_dir/run.observe" ;;
    *) echo generated-core-main >"$case_dir/run.observe" ;;
  esac
  if test "$index:$FAULT" = '1:marker'; then touch "$case_dir/IS_KIO_PRIME"; fi
done
"#,
    );
    let compiler = exe(
        "compiler",
        r#"
case "$*" in
  "debug build-output-plan js")
    printf '[{"package_root":"%s","target":"js","backend":"js","baseline":"es2020","output_dir":"%s/out/js/"}]\n' "$PWD" "$PWD" ;;
  "build js") mkdir -p out/js ;;
  test)
    grep -Fq 'equiv kio_gen_runtime_observation { kio_gen_observed(); 7[I32] }' src/prog.kio || exit 50 ;;
  *) exit 9 ;;
esac
"#,
    );
    let runner = exe(
        "runner",
        r#"
test "$*" = '--package-name prog --protocol generated-core-main out/js'
case "$PWD:$FAULT" in
  *-1:value) printf 'trace\n8\n' ;;
  *-1:trace) printf 'other\n7\n' ;;
  *) printf 'trace\n7\n' ;;
esac
"#,
    );
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for (fault, code, want) in [
        ("", 0, "2 checks finished, 0 failed"),
        ("value", 1, "kio test rejected observed 8"),
        ("trace", 1, "stdout"),
        ("marker", 2, "IS_KIO_PRIME present"),
        ("script", 2, "unexpected generated HostScript"),
        (
            "protocol",
            2,
            "run.observe requires one runner protocol name",
        ),
    ] {
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args([
                "test",
                "run",
                "generative-tests",
                "--gen-count=2",
                "--gen-seed=7",
                "--impls=js",
                "--no-history",
            ])
            .env("PATH", &path)
            .env("KIO_BIN", &compiler)
            .env("KIO_RUNNER", &runner)
            .env("FAULT", fault)
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(code), "{fault} {log}");
        assert!(log.contains(want), "{log}");
        if code == 1 {
            assert!(log.contains("kio-ci test run generative-tests/00_success/prog_000001 --impls=js@es2020 --gen-count=2 --gen-seed=7 --no-history"),"{log}");
        }
    }
}
