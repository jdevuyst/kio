//! Fail stale grammar inputs before a successful tokenizer could hide them.
use super::{Project, fs};
use std::{env, os::unix::fs::PermissionsExt};

#[test]
fn generated_files_are_verified_before_assembling_the_editor_parser() {
    let p = Project::new();
    p.distribution();
    let program = |name: &str, body: &str| {
        let path = format!("bin/{name}");
        p.put(&path, &format!("#!/bin/sh\nset -eu\n{body}\n"));
        fs::set_permissions(p.0.join(path), fs::Permissions::from_mode(0o755)).unwrap();
    };
    p.put("kio-rs/stub", "");
    for item in [
        "grammar.js",
        "tree-sitter.json",
        "package.json",
        "queries/highlights.scm",
        "src/doc_rules.h",
        "src/scanner.c",
        "src/grammar.json",
        "src/node-types.json",
        "src/parser.c",
        "src/tree_sitter/alloc.h",
        "src/tree_sitter/array.h",
        "src/tree_sitter/parser.h",
    ] {
        p.put(&format!("tools/tree-sitter-kio/{item}"), item);
    }
    p.put("tools/highlight-agreement-js/package-lock.json", "{}");
    program(
        "cargo",
        r#". ./fixture-cargo.sh
test "$1" = build
mkdir -p "$3/debug"
for name in kio kio-prime; do
  cp stub "$3/debug/$name"
  chmod +x "$3/debug/$name"
done"#,
    );
    program(
        "node",
        r#"case "$1" in
    tools/kiodoc-grammar/generate.mjs|tools/textmate-kio/doc-rule.mjs)
        test "$2" = --check
        echo "$1" >> "$CALLS" ;;
    */check.mjs)
        test -f "$3"
        test -x "$5"
        echo compare >> "$CALLS" ;;
    *) exit 24 ;;
esac"#,
    );
    program(
        "tree-sitter",
        r#"echo "$1" >> "$CALLS"
case "$1" in
    generate)
        test -f src/scanner.c && test -f queries/highlights.scm
        test ! -e src/parser.c
        mkdir -p src/tree_sitter
        for name in grammar.json node-types.json parser.c tree_sitter/alloc.h tree_sitter/array.h tree_sitter/parser.h; do
            printf 'src/%s' "$name" > "src/$name"
        done ;;
    build)
        test "$2 $3" = '--wasm -o'
        echo wasm > "$4" ;;
    *) exit 21 ;;
esac"#,
    );
    program(
        "npm",
        r#"test "$1" = ci
test -f package-lock.json
echo npm >> "$CALLS""#,
    );
    let path = env::join_paths(
        std::iter::once(p.0.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let calls = p.0.join("commands");
    let run = |code| {
        fs::write(&calls, "").unwrap();
        let out = p
            .command(env!("CARGO_BIN_EXE_kio-ci"))
            .args([
                "test",
                "run",
                "highlight-agreement",
                "--no-live",
                "--no-history",
            ])
            .env("PATH", &path)
            .env("CALLS", &calls)
            .env("KIO_CI_SCHEDULE_READINESS", "SKIP")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        fs::read_to_string(&calls).unwrap()
    };
    let prefix = "tools/kiodoc-grammar/generate.mjs\ntools/textmate-kio/doc-rule.mjs\ngenerate\n";
    assert_eq!(run(0), format!("{prefix}build\nnpm\ncompare\n"));
    p.put("tools/tree-sitter-kio/src/tree_sitter/array.h", "changed");
    assert_eq!(run(1), prefix);
}
