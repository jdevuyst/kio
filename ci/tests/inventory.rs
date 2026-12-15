//! An undeclared module never reaches rustc, including its tests.
//! Compare the check directories with the actual module declarations.
mod support;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn children(parent: &Path) -> BTreeSet<PathBuf> {
    let source = fs::read_to_string(parent).unwrap();
    let unit = syn::parse_file(&source)
        .unwrap_or_else(|error| panic!("parsing {}: {error}", parent.display()));
    unit.items
        .into_iter()
        .filter_map(|item| {
            let syn::Item::Mod(module) = item else {
                return None;
            };
            if module.content.is_some() {
                return None;
            }
            if let Some(attr) = module.attrs.iter().find(|a| a.path().is_ident("path")) {
                let syn::Expr::Lit(lit) = &attr.meta.require_name_value().unwrap().value else {
                    panic!("expected a literal module path in {}", parent.display());
                };
                let syn::Lit::Str(path) = &lit.lit else {
                    panic!("expected a string module path in {}", parent.display());
                };
                return Some(parent.parent().unwrap().join(path.value()));
            }
            Some(
                parent
                    .with_extension("")
                    .join(format!("{}.rs", module.ident)),
            )
        })
        .collect()
}

fn unowned(parent: &Path) -> BTreeSet<PathBuf> {
    let declared = children(parent);
    let mut missing = BTreeSet::new();
    for entry in fs::read_dir(parent.with_extension("")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            let owner = path.with_extension("rs");
            if owner.is_file() {
                missing.extend(unowned(&owner));
            } else {
                missing.insert(path);
            }
        } else if path.extension().is_some_and(|e| e == "rs") && !declared.contains(&path) {
            missing.insert(path);
        }
    }
    missing
}

#[test]
fn all_check_report_and_test_modules_have_an_owner() {
    for module in [
        "src/checks.rs",
        "src/reports.rs",
        "tests/checks.rs",
        "tests/exec.rs",
    ] {
        let paths = unowned(Path::new(module));
        assert!(
            paths.is_empty(),
            "missing module declarations under {module}: {paths:?}"
        );
    }
}

#[test]
fn losing_a_nested_registration_cannot_hide_behind_a_comment_or_inline_module() {
    let temp = support::directory("unregistered module");
    let owner = temp.join("checks.rs");
    let dir = temp.join("checks");
    fs::create_dir_all(dir.join("host")).unwrap();
    fs::write(
        &owner,
        "pub(super) mod host;\n#[path = \"checks/custom.rs\"] mod other;",
    )
    .unwrap();
    fs::write(dir.join("custom.rs"), "").unwrap();
    let child = dir.join("host/client.rs");
    fs::write(&child, "").unwrap();
    fs::write(dir.join("host.rs"), "mod client;").unwrap();
    assert!(unowned(&owner).is_empty());
    fs::write(
        dir.join("host.rs"),
        r#"
        // mod client;
        const MESSAGE: &str = "mod client;";
        mod client {}
    "#,
    )
    .unwrap();
    assert_eq!(unowned(&owner), BTreeSet::from([child]));
    fs::remove_dir_all(temp).unwrap();
}
