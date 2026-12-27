//! A saved-file session must only reuse analysis of inputs it still sees.
#![cfg(all(feature = "cli", feature = "surface", any(unix, windows)))]

mod support;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use support::test_binary;

fn invoke(binary: &Path, root: &Path, arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(binary)
        .current_dir(root)
        .args(arguments)
        .env("KIO_DEBUG_LINGER", "1")
        .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT")
        .env_remove("KIO_DEBUG_WRITE_TYPED_CACHE")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_empty() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn trace(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| l.starts_with("linger "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn compare(root: &Path, args: &[&str], input: &str) -> Output {
    let fresh = invoke(&test_binary!("kio"), root, args, input);
    assert!(trace(&fresh).is_empty());
    let mut flags = args.to_vec();
    flags.push("--linger=30s");
    let warm = invoke(&test_binary!("kio"), root, &flags, input);
    let messages = |out: &Output| {
        String::from_utf8_lossy(&out.stderr)
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("linger "))
            .collect::<String>()
    };
    assert_eq!(
        warm.status.code(),
        fresh.status.code(),
        "{warm:?} vs {fresh:?}"
    );
    assert_eq!(warm.stdout, fresh.stdout);
    assert_eq!(messages(&warm), messages(&fresh));
    warm
}

fn package() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("src")).unwrap();
    fs::write(
        root.path().join("pkg.pkg.kio"),
        "pkg pkg;\nbuild { cache \"out/.kio-cache/\"; }\nbridge { pkg }\n",
    )
    .unwrap();
    fs::write(
        root.path().join("src/pkg.kio"),
        "mod pkg;\npub fn run() -> . { () }\n",
    )
    .unwrap();
    root
}

#[test]
#[cfg(feature = "repl")]
fn prompt_definitions_share_the_source_layout_without_writing_to_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("deps/remapped/money")).unwrap();
    fs::write(root.join("shop.pkg.kio"), "pkg shop;\n").unwrap();
    fs::write(
        root.join("src/billing.kio"),
        "mod billing;\nfn total() { () }\n",
    )
    .unwrap();
    fs::write(
        root.join("money.dep.kio"),
        "dep money; source { path \"../lib/shop.pkg.kio\" }\n",
    )
    .unwrap();
    fs::write(
        root.join("deps/remapped/money/cash.kio"),
        "mod money/cash;\npub fn pay() { () }\n",
    )
    .unwrap();
    let out = compare(
        root,
        &["repl"],
        "let x = ()\n:type x\n:enter billing\nlet y = total()\n:type y\n:enter money/cash\nlet z = pay()\n:type z\n:leave\n:type x\n:quit\n",
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && !text.contains("error"), "{text}");
    for name in ["x", "y", "z"] {
        assert!(text.contains(&format!("{name} : .")), "{text}");
    }
    assert_eq!(fs::read_dir(root.join("src")).unwrap().count(), 1);
    assert_eq!(
        fs::read_dir(root.join("deps/remapped/money"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn timing_views_report_only_the_current_check() {
    let dir = package();
    let root = dir.path();
    let timed = |view: &str| {
        let result = invoke(
            &test_binary!("kio"),
            root,
            &["check", "--linger=30s", view],
            "",
        );
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stderr).unwrap()
    };
    let first = timed("--timings");
    assert!(first.contains("1 checked, 0 reused"), "{first}");
    let second = timed("--timings=modules");
    assert!(
        second.contains("session + package cache  src/pkg.kio"),
        "{second}"
    );
    assert!(second.contains("0 checked, 1 reused"), "{second}");
    assert!(second.contains("--no-cache and omit --linger"), "{second}");
    fs::write(
        root.join("src/pkg.kio"),
        "mod pkg;\npub fn changed() -> . { () }\n",
    )
    .unwrap();
    let edited = timed("--timings=modules");
    assert!(edited.contains("1 checked, 0 reused"), "{edited}");
    assert!(!edited.contains("session + package cache"));
    let plain = invoke(&test_binary!("kio"), root, &["check", "--linger"], "");
    assert!(trace(&plain).contains("package hit"), "{plain:?}");
    assert!(!String::from_utf8_lossy(&plain.stderr).contains("Check timings"));

    fs::write(root.join("src/pkg.kio"), "mod pkg;\npub fn broken( {").unwrap();
    let reference = invoke(&test_binary!("kio"), root, &["check"], "");
    assert!(!reference.status.success());
    for view in ["--timings", "--timings=modules", "--timings=macros"] {
        let failed = invoke(&test_binary!("kio"), root, &["check", view, "--linger"], "");
        assert_eq!(failed.status.code(), reference.status.code());
        assert_eq!(failed.stdout, reference.stdout);
        let stderr = String::from_utf8(failed.stderr).unwrap();
        let (errors, _) = stderr
            .split_once("\nCheck timings")
            .expect("failed checks also report time");
        let messages = errors
            .split_inclusive('\n')
            .filter(|s| !s.starts_with("linger "))
            .collect::<String>();
        assert_eq!(messages.as_bytes(), reference.stderr);
    }
}

#[test]
fn warm_check_requires_current_sources_cache_and_options() {
    let dir = package();
    let root = dir.path();
    let first = compare(root, &["check"], "");
    assert!(first.status.success(), "{first:?}");
    assert!(trace(&first).contains("syntax miss"));
    let cached = compare(root, &["check", "--deny-warnings"], "");
    assert!(trace(&cached).contains("package hit"), "{cached:?}");
    for args in [
        &["check", "pkg"],
        &["check", "unknown"],
        &["check", "--no-cache"],
    ] {
        let full = compare(root, args, "");
        assert!(!trace(&full).contains("package hit"));
    }
    fs::create_dir(root.join("src/lib")).unwrap();
    let dependency = root.join("src/lib/helper.kio");
    fs::write(&dependency, "mod lib/helper;\npub fn id() -> . { () }\n").unwrap();
    fs::write(
        root.join("src/pkg.kio"),
        "mod pkg;\nimport lib/helper as helper;\npub fn run() -> . { helper.id() }\n",
    )
    .unwrap();
    let edited = compare(root, &["check"], "");
    assert!(edited.status.success(), "{edited:?}");
    assert!(!trace(&edited).contains("package hit"));
    fs::write(&dependency, "mod lib/helper;\npub fn no() -> . { () }\n").unwrap();
    let broken = compare(root, &["check"], "");
    assert!(!broken.status.success());
    assert!(trace(&broken).contains("syntax hit"));
    fs::remove_file(&dependency).unwrap();
    assert!(!compare(root, &["check"], "").status.success());
    fs::write(&dependency, "mod lib/helper;\nfn bad( {").unwrap();
    assert!(!compare(root, &["check"], "").status.success());
    fs::write(&dependency, "mod lib/helper;\npub fn id() -> . { () }\n").unwrap();
    assert!(compare(root, &["check"], "").status.success());
    fs::remove_dir_all(root.join("out/.kio-cache")).unwrap();
    let lost = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
    assert!(lost.status.success());
    assert!(!trace(&lost).contains("package hit"));
}

#[cfg(feature = "repl")]
#[test]
fn check_and_repl_share_syntax_in_both_directions_but_not_prompt_state() {
    let dir = package();
    let root = dir.path();
    let first = compare(root, &["check"], "");
    assert!(first.status.success());
    let prompt = compare(root, &["repl", "pkg"], ":type run\n:quit\n");
    assert!(trace(&prompt).contains("syntax hit"));
    assert!(String::from_utf8_lossy(&prompt.stdout).contains("run :"));
    fs::write(
        root.join("src/pkg.kio"),
        "mod pkg;\npub fn other() -> . { () }\n",
    )
    .unwrap();
    let blank = compare(root, &["repl"], ":enter pkg\n:type other\n:quit\n");
    assert!(trace(&blank).contains("syntax miss"));
    assert!(String::from_utf8_lossy(&blank.stdout).contains("other :"));
    let replay = compare(root, &["check", "pkg"], "");
    assert!(trace(&replay).contains("syntax hit"));
    let warm = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
    assert!(warm.status.success());
}

#[test]
fn concurrent_starters_join_one_session_and_an_ordinary_check_stays_out() {
    let dir = package();
    let root = dir.path();
    let sessions = std::thread::scope(|threads| {
        let start = std::sync::Arc::new(std::sync::Barrier::new(3));
        let handles = (0..3)
            .map(|_| {
                let start = start.clone();
                threads.spawn(move || {
                    start.wait();
                    let out = invoke(&test_binary!("kio"), root, &["check", "--linger=45s"], "");
                    assert!(out.status.success(), "{out:?}");
                    trace(&out).lines().next().unwrap().to_owned()
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(sessions[0].contains("idle=45s"), "{sessions:?}");
    assert!(sessions.iter().all(|s| s == &sessions[0]), "{sessions:?}");
    let independent = invoke(&test_binary!("kio"), root, &["check"], "");
    assert!(trace(&independent).is_empty());
    let bare = invoke(&test_binary!("kio"), root, &["check", "--linger"], "");
    assert!(trace(&bare).starts_with(&sessions[0]));
    let short = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
    assert!(trace(&short).contains("idle=1s"));
}

#[test]
fn bad_timeout_and_duplicates_fail_before_startup() {
    let dir = package();
    for args in [
        vec!["check", "--linger=0m"],
        vec!["check", "--linger=3"],
        vec!["check", "--linger", "--linger=1s"],
    ] {
        let out = invoke(&test_binary!("kio"), dir.path(), &args, "");
        assert_eq!(out.status.code(), Some(2));
        assert!(trace(&out).is_empty());
    }
}

#[cfg(unix)]
#[test]
fn changing_only_an_output_symlink_rechecks_the_layout() {
    let dir = package();
    let root = dir.path();
    fs::write(root.join("pkg.pkg.kio"), "pkg pkg;\nbuild { cache \"out/.kio-cache/\"; target js { out \"out/js/\"; }; target rust { out \"out/rs/\"; } }\n").unwrap();
    let good = compare(root, &["check"], "");
    assert!(good.status.success(), "{good:?}");
    fs::create_dir_all(root.join("out/js")).unwrap();
    std::os::unix::fs::symlink("js", root.join("out/rs")).unwrap();
    let conflict = compare(root, &["check"], "");
    assert!(!conflict.status.success(), "{conflict:?}");
    assert!(!trace(&conflict).contains("package hit"));
    let _ = invoke(&test_binary!("kio"), root, &["check", "--linger=1s"], "");
}

#[cfg(feature = "lsp")]
#[test]
fn saved_queries_follow_the_cursor_and_reuse_only_matching_inputs() {
    let dir = package();
    let root = dir.path();
    let provider = root.join("src/rates.kio");
    let save = |description: &str| {
        fs::write(
            &provider,
            format!("mod rates;\n/// {description}\npub pure fn currency(x: .) -> . {{ x }}\n"),
        )
        .unwrap();
    };
    save("Today's rate.");
    let call = "pub pure fn invoice() -> . { r.currency(()) }";
    fs::write(
        root.join("src/pkg.kio"),
        format!("mod pkg;\nimport rates as r;\n{call}\n"),
    )
    .unwrap();
    let at = |needle: &str| format!("3:{}", call.find(needle).unwrap() + 1);
    let query = |kind: &str, needle: &str| {
        let output = compare(root, &["query", kind, "src/pkg.kio", &at(needle)], "");
        assert!(output.status.success(), "{output:?}");
        assert!(trace(&output).contains("syntax hit"), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let check = compare(root, &["check"], "");
    assert!(check.status.success(), "{check:?}");
    let hover = query("hover", "currency");
    assert!(
        hover.contains("Today's rate.")
            && hover.contains("currency")
            && hover.contains(". -> .")
            && !hover.contains("```"),
        "{hover}"
    );
    let def = query("definition", "currency");
    assert!(
        def.contains("rates.kio:3:") && def.contains("fn currency"),
        "{def}"
    );
    let refs = query("references", "currency");
    assert!(refs.contains("pkg.kio:3:") && refs.contains(call), "{refs}");
    let completions = query("completion", "currency");
    assert!(completions.contains("currency"), "{completions}");
    let signature = query("signature-help", "())");
    assert!(
        signature.contains("currency")
            && signature.contains("x")
            && signature.contains("parameter 1"),
        "{signature}"
    );
    save("Updated rate.");
    let new_hover = query("hover", "currency");
    assert!(
        new_hover.contains("Updated rate.") && !new_hover.contains("Today's rate."),
        "{new_hover}"
    );
    fs::write(
        &provider,
        "mod rates; pub pure fn currency(x: .) -> . { missing }",
    )
    .unwrap();
    let error = compare(
        root,
        &["query", "hover", "src/pkg.kio", &at("currency")],
        "",
    );
    assert!(
        !error.status.success() && error.stdout.is_empty(),
        "{error:?}"
    );
    assert!(
        String::from_utf8_lossy(&error.stderr).contains("missing"),
        "{error:?}"
    );
    save("Restored rate.");
    assert!(query("hover", "currency").contains("Restored rate."));
}

#[cfg(feature = "lsp")]
#[test]
fn query_indexes_the_annotations_of_an_immediately_called_lambda() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("book.pkg.kio"), "pkg book; bridge { main }").unwrap();
    let named = "pure fn a() { .(u:T) -> T { u }(()) }";
    let generic = "pure fn b[A](x:A) -> A { .(u:A) -> A { u }(x) }";
    fs::write(
        root.join("src/main.kio"),
        format!("mod main;\ntype T = .;\n{named}\n{generic}\n"),
    )
    .unwrap();
    for (decl, line, src, name) in [("2:6", 3, named, 'T'), ("4:11", 4, generic, 'A')] {
        let refs = compare(root, &["query", "references", "src/main.kio", decl], "");
        assert!(refs.status.success(), "{refs:?}");
        let expected = src
            .match_indices(name)
            .filter(|(i, _)| format!("{line}:{}", i + 1) != decl)
            .map(|(i, _)| format!("src/main.kio:{line}:{}  {src}\n", i + 1))
            .collect::<String>();
        assert_eq!(String::from_utf8(refs.stdout).unwrap(), expected);
    }
}

#[cfg(feature = "lsp")]
#[test]
fn query_indexes_explicit_arguments_and_annotations_with_holes() {
    for (decl, name, lines) in [
        (
            "2:11",
            "T",
            &["pure fn f[T](x:T, u:[Y] Y -> Y) -> T { u[T](x) }"][..],
        ),
        (
            "2:6",
            "Pair",
            &[
                "type Pair[A][B] = A & B;",
                "pure fn named() -> (. & .) -> . { .(arg:Pair[.][_]) -> . { () } }",
                "pure fn pair() -> . -> (. & .) { .() -> Pair[.][_] { ((), ()) } }",
                "pure fn local() { let .(p: Pair[.][_]) = ((), ()); () }",
            ][..],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("book.pkg.kio"), "pkg book; bridge { main }").unwrap();
        fs::write(
            root.join("src/main.kio"),
            format!("mod main;\n{}\n", lines.join("\n")),
        )
        .unwrap();
        let refs = compare(root, &["query", "references", "src/main.kio", decl], "");
        assert!(refs.status.success(), "{refs:?}");
        let mut expected = String::new();
        for (row, line) in lines.iter().enumerate() {
            for (column, _) in line.match_indices(name) {
                let at = format!("{}:{}", row + 2, column + 1);
                if at != decl {
                    expected.push_str(&format!("src/main.kio:{at}  {line}\n"));
                }
            }
        }
        assert_eq!(String::from_utf8(refs.stdout).unwrap(), expected);
    }
}

#[cfg(feature = "lsp")]
#[test]
fn query_uses_character_columns_and_reports_exact_saved_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("book # 🎯 %");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("book.pkg.kio"), "pkg book; bridge { main }").unwrap();
    // A real CRLF file in a directory requiring URI escaping.
    let decl = "pub fn choose[A](a: A, b: A) -> A { b }";
    let call = "pub fn run() -> . { choose((), ()) } // 🎯";
    let write = |file: &str| fs::write(root.join("src/main.kio"), file).unwrap();
    write(&format!("mod main;\r\n{decl}\r\n{call}\r\n"));
    let at = |needle: &str| {
        format!(
            "3:{}",
            call[..call.find(needle).unwrap()].chars().count() + 1
        )
    };
    let query = |op: &str, cursor: &str| {
        let out = compare(&root, &["query", op, "src/main.kio", cursor], "");
        assert!(out.status.success(), "{out:?}");
        let s = String::from_utf8(out.stdout).unwrap();
        assert!(!s.contains(['\r', '\x1b']), "{s:?}");
        s
    };
    let pos = at("choose");
    let def = query("definition", &pos);
    assert_eq!(def, format!("src/main.kio:2:8  {decl}\n"));
    assert_eq!(
        query("references", "2:8"),
        format!("src/main.kio:{pos}  {call}\n")
    );
    let sig = query("signature-help", &at("())"));
    assert!(sig.contains("parameter 2  b: A"), "{sig}");
    assert!(query("hover", &format!("3:{}", call.chars().count() + 1)).contains("No hover result"));
    assert!(query("hover", "4:1").contains("No hover result"));
    for cursor in [
        "0:2",
        "1:0",
        "2:-1",
        "1:40",
        "5:1",
        "1:2:3",
        "18446744073709551616:1",
    ] {
        let output = invoke(
            &test_binary!("kio"),
            &root,
            &["query", "hover", "src/main.kio", cursor],
            "",
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
    }
    write("mod main;\n/// Hello \x1b[2J\npub fn sample() -> . { () }\n");
    assert!(query("hover", "3:8").contains("Hello"));
}

#[cfg(feature = "repl")]
#[test]
fn view_prints_a_single_numbered_copy_with_the_current_diagnostics() {
    let dir = package();
    let root = dir.path();
    let path = root.join("src/pkg.kio");
    let good = "mod pkg;\n/// A saved function.\npub fn run() -> . { () }\n";
    fs::write(&path, good).unwrap();
    let check = compare(root, &["check"], "");
    assert!(check.status.success(), "{check:?}");
    let view = |args: &[&str]| compare(root, args, "");
    let auto = view(&["view", "src/pkg.kio"]);
    let plain = view(&["view", "-P", "src/pkg.kio", "3:8"]);
    assert!(
        plain.status.success() && trace(&plain).contains("syntax hit"),
        "{plain:?}"
    );
    assert_eq!(auto.stdout, plain.stdout);
    assert_eq!(
        String::from_utf8(plain.stdout).unwrap(),
        "1 │ mod pkg;\n2 │ /// A saved function.\n3 │ pub fn run() -> . { () }\n"
    );
    fs::write(&path, "mod pkg;\npub fn run() -> . {\n\tmissing\n}\n").unwrap();
    let broken = view(&["view", "src/pkg.kio"]);
    assert!(!broken.status.success());
    let listing = String::from_utf8(broken.stdout).unwrap();
    assert!(
        listing.contains("3 │     missing")
            && listing.contains("│     ^")
            && listing.contains("error[")
            && !listing.contains("saved function")
            && !listing.contains('\x1b'),
        "{listing:?}"
    );
    fs::write(
        &path,
        "mod pkg;\nfn unused_fn() -> . { () }\npub fn run() -> . { () }\n",
    )
    .unwrap();
    let warned = view(&["view", "src/pkg.kio"]);
    assert!(
        warned.status.success() && String::from_utf8_lossy(&warned.stdout).contains("warning["),
        "{warned:?}"
    );
    fs::write(
        &path,
        "mod pkg; import rates as r; pub fn run() -> . { r.amount() }",
    )
    .unwrap();
    fs::write(
        root.join("src/rates.kio"),
        "mod rates; pub fn amount() -> . { bad }",
    )
    .unwrap();
    let other = view(&["view", "src/pkg.kio"]);
    assert!(
        !other.status.success() && String::from_utf8_lossy(&other.stdout).contains("rates.kio:1:"),
        "{other:?}"
    );
    for args in [
        &["view", "-P", "-P", "src/pkg.kio"][..],
        &["view", "-P", "src/pkg.kio", "2:1"],
        &["view", "-P", "missing.kio"],
        &["view", "--linger", "--linger=1m", "src/pkg.kio"],
    ] {
        let err = invoke(&test_binary!("kio"), root, args, "");
        assert_eq!(err.status.code(), Some(2), "{err:?}");
        assert!(err.stdout.is_empty());
    }
}

#[cfg(feature = "repl")]
#[test]
fn private_names_and_operators_keep_the_original_context() {
    let dir = package();
    let root = dir.path();
    fs::write(
        root.join("src/pkg.kio"),
        "mod pkg;\nimport math as m;\npub pure fn run() -> . { m.pair((), ()) }\n",
    )
    .unwrap();
    fs::write(root.join("src/math.kio"),"mod math;\n\n// 📐 Mathematical helper\npure fn   secret(x: .) -> . { x }\npub pure fn pair(n: ., y: .) -> . { secret(n) }\nop _ + _ { impl pair }\n").unwrap();
    let result = compare(
        root,
        &["repl"],
        ":enter pkg\n:ls m\n:source math.secret\n:view math.secret\n:view m.secret\n:enter math\n:view op _ + _\n:source op _ + _\n:quit\n",
    );
    assert!(result.status.success(), "{result:?}");
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(
        text.contains("  fn secret\n")
            && text.contains("// 📐 Mathematical helper\npure fn secret(x: .) { x }"),
        "{text}"
    );
    for line in [
        "3 │ // 📐 Mathematical helper",
        "4 │ pure fn   secret(x: .) -> . { x }",
        "^ warning[unused-binding]",
        "6 │ op _ + _ { impl pair }",
    ] {
        assert_eq!(text.matches(line).count(), 3, "{text}");
    }
    assert!(text.contains("\nop _ + _ { impl pair }\n"), "{text}");
}

#[cfg(feature = "repl")]
#[test]
fn prompt_view_uses_the_sources_that_were_checked() {
    let dir = package();
    let root = dir.path();
    let line = "pure fn   local(x: .) -> . { x }";
    fs::write(root.join("src/pkg.kio"),format!("mod pkg;\n\n// An unsimplified declaration.\n{line}\npub fn run() -> . {{ local(()) }}\n")).unwrap();
    let result = compare(
        root,
        &["repl"],
        "let sample = ();\n:view sample\n:enter pkg\n:source local\n:view local\n:leave\n:normalize sample\n:quit\n",
    );
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    for expected in [
        "1 │ let sample = ();",
        "3 │ // An unsimplified declaration.",
        &format!("4 │ {line}"),
        "pure fn local(x: .)",
        "\n()\n",
    ] {
        assert!(
            output.contains(expected),
            "{expected:?} missing in {output:?}"
        );
    }
    assert!(!output.contains('\x1b'));
}
