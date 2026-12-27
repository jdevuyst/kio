//! Native module names, their target-specific validation, and source-derived public package types.

use super::public_names::host_name_core;
use super::skin::windows_device_component;

pub(super) fn title_case(source: &str) -> String {
    let mut title = host_name_core(source);
    if let Some(index) = title.bytes().position(|byte| byte.is_ascii_alphabetic()) {
        title[index..index + 1].make_ascii_uppercase();
    }
    title
}

/// Name a public handle from its Kio package declaration. A leading underscore
/// marks a private name in Python, so the public type starts at the first word.
pub(crate) fn source_package_type_name(source: &str) -> String {
    title_case(source.trim_start_matches('_'))
}

/// Rust reserved words (strict + reserved, 2024 edition, plus the
/// weak keywords usable in ident position that `use` paths reject).
/// A crate name colliding with one is unusable from host code —
/// `use <crate>::…` rejects keyword idents — so the default
/// derivation mangles them and explicit values reject them.
const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Java reserved words and literals. A package-declaration segment or generated
/// identifier colliding with one is unusable from host code, so the
/// default derivation mangles and explicit values reject them.
const JAVA_KEYWORDS: &[&str] = &[
    "_",
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
];

/// ASCII spelling grammar for Java namespace segments and emitted identifiers.
fn java_ident_grammar_ok(segment: &str) -> bool {
    let mut chars = segment.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    first_ok && rest_ok
}

pub(crate) fn java_member_identifier_ok(name: &str) -> bool {
    java_ident_grammar_ok(name) && !JAVA_KEYWORDS.contains(&name)
}

pub fn default_java_namespace(pkg_name: &str) -> String {
    if JAVA_KEYWORDS.contains(&pkg_name)
        || java_package_import_issue(pkg_name).is_some()
        || windows_device_component(pkg_name)
    {
        format!("{pkg_name}_")
    } else {
        pkg_name.to_owned()
    }
}

pub(crate) fn java_package_import_issue(name: &str) -> Option<&'static str> {
    (name.split('.').next() == Some("java"))
        .then_some("ordinary JVM applications cannot load classes in packages rooted at `java`")
}

/// Validate the explicit Java code package: a dotted chain of Java
/// identifiers (`com.acme.greeter`), no segment a reserved word.
pub fn validate_java_namespace(value: &str) -> Result<(), String> {
    if value.is_empty() || !value.split('.').all(java_ident_grammar_ok) {
        return Err("a Java package name is a `.`-separated chain of Java identifiers".to_owned());
    }
    if let Some(kw) = value.split('.').find(|s| JAVA_KEYWORDS.contains(s)) {
        return Err(format!(
            "segment `{kw}` is a Java reserved word, so the `package` \
             declaration would not compile"
        ));
    }
    Ok(())
}

pub(crate) fn rust_crate_import_issue(name: &str) -> Option<&'static str> {
    (name == "std").then_some(
        "this crate name conflicts with the Rust standard library in ordinary Cargo clients",
    )
}

pub fn default_rust_namespace(pkg_name: &str) -> String {
    if RUST_KEYWORDS.contains(&pkg_name) || rust_crate_import_issue(pkg_name).is_some() {
        format!("{pkg_name}_")
    } else {
        pkg_name.to_owned()
    }
}

/// The 25 Go keywords. A Go package named after one is unusable from
/// host code (the qualifier position rejects keywords), so the default
/// derivation mangles them and explicit values reject them.
const GO_KEYWORDS: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];

const GO_MAIN_PACKAGE: &str = "main";

/// Default Go package clauses retain source spelling unless Go rejects the
/// name as an import qualifier. Public roles are scoped by that qualifier.
pub fn default_go_namespace(pkg_name: &str) -> String {
    if GO_KEYWORDS.contains(&pkg_name) || pkg_name == GO_MAIN_PACKAGE {
        format!("{pkg_name}_")
    } else {
        pkg_name.to_owned()
    }
}

/// Validate an explicit Go `namespace` value: a Go package name host
/// code spells as the import qualifier. Accepts `[a-z_][a-z0-9_]*`
/// (lower-case, per Go convention), with no keyword or import collision.
pub fn validate_go_namespace(value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !(first_ok && rest_ok) {
        return Err("a Go package name matches `[a-z_][a-z0-9_]*`".to_owned());
    }
    if GO_KEYWORDS.contains(&value) {
        return Err(format!(
            "`{value}` is a Go keyword, so host code could not qualify the package"
        ));
    }
    if value == GO_MAIN_PACKAGE {
        return Err(format!("a Go host cannot import a package named `{value}`"));
    }
    if value == "_" {
        return Err("the blank identifier cannot qualify a package".to_owned());
    }
    Ok(())
}

/// Validate an explicit rust `namespace` value: a Cargo crate name
/// host code can also spell in `use` paths after Cargo's `-` → `_`
/// mapping. Accepts `[A-Za-z_][A-Za-z0-9_-]*` with no Rust-keyword
/// collision; rejects everything else with the grammar named.
pub fn validate_rust_namespace(value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !(first_ok && rest_ok) {
        return Err("a crate name matches `[A-Za-z_][A-Za-z0-9_-]*`".to_owned());
    }
    let crate_ident = value.replace('-', "_");
    if RUST_KEYWORDS.contains(&crate_ident.as_str()) {
        return Err(format!(
            "`{crate_ident}` is a Rust keyword, so host code could not `use` the crate"
        ));
    }
    if crate_ident.trim_matches('_').is_empty() {
        return Err("a crate name needs at least one letter or digit".to_owned());
    }
    Ok(())
}

/// Python's 35 hard keywords (`keyword.kwlist`, Python 3.10+). A module
/// whose stem is one of these cannot be brought in with an `import
/// <stem>` statement — `import <kw>` is a syntax error — so the default
/// derivation mangles them and explicit values reject them. Python's
/// *soft* keywords (`match`, `case`, `type`, `_`) are deliberately absent:
/// each is a legal identifier outside its statement context, so `import
/// match` parses and a stem spelling one needs no mangle.
const PYTHON_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// Whether `name` is one of Python's hard keywords — a name that cannot
/// be written as a Python attribute, method, or class-member spelling
/// (`def and(...)` / `x.and` are syntax errors). Soft keywords (`match`,
/// `case`, `type`, `_`) are legal identifiers outside their statement
/// context and return `false`. Callable leaves and namespace members use
/// distinct escapes (`specs/backends/python.md` § Item naming).
pub(crate) fn is_python_keyword(name: &str) -> bool {
    PYTHON_KEYWORDS.contains(&name)
}

pub(crate) const PYTHON_STATIC_NAMESPACE: &str = "kio_static";

const PYTHON_STDLIB_ROOT_NAMES: &[&str] = include!("python/stdlib_root_names.rs");

pub(crate) fn python_package_import_issue(name: &str) -> Option<&'static str> {
    match name {
        "__main__" => Some("Python uses this import name for the application's entry module"),
        name if PYTHON_STDLIB_ROOT_NAMES.binary_search(&name).is_ok() => Some(
            "a standard CPython module with this name can take precedence over the installed library",
        ),
        _ => None,
    }
}

pub fn default_python_namespace(pkg_name: &str) -> String {
    if PYTHON_KEYWORDS.contains(&pkg_name)
        || pkg_name.eq_ignore_ascii_case(PYTHON_STATIC_NAMESPACE)
        || python_package_import_issue(pkg_name).is_some()
        || windows_device_component(pkg_name)
    {
        format!("{pkg_name}_")
    } else {
        pkg_name.to_owned()
    }
}

/// Explicit Python module stems use the host's ASCII identifier grammar and
/// exclude hard keywords and static support.
pub fn validate_python_namespace(value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !(first_ok && rest_ok) {
        return Err("a module stem matches `[A-Za-z_][A-Za-z0-9_]*`".to_owned());
    }
    if PYTHON_KEYWORDS.contains(&value) {
        return Err(format!(
            "`{value}` is a Python keyword, so host code could not `import` the module"
        ));
    }
    if value.eq_ignore_ascii_case(PYTHON_STATIC_NAMESPACE) {
        return Err(format!(
            "`{value}` conflicts with the `{PYTHON_STATIC_NAMESPACE}` directory for generated shared type definitions on case-insensitive filesystems. Use `{value}_`"
        ));
    }
    Ok(())
}

/// The shared JS/TS file stem follows the Kio package name and escapes
/// Windows device names. Both targets export `create` from the same ES module.
pub fn default_js_namespace(pkg_name: &str) -> String {
    if windows_device_component(pkg_name) {
        format!("{pkg_name}_")
    } else {
        pkg_name.to_owned()
    }
}

/// Validate an explicit js / ts `namespace` value: a portable module
/// stem `[A-Za-z_][A-Za-z0-9_]*`, shared by the JavaScript implementation
/// and TypeScript declaration file.
pub fn validate_js_namespace(value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if first_ok && rest_ok {
        return Ok(());
    }
    Err("a module stem matches `[A-Za-z_][A-Za-z0-9_]*`".to_owned())
}

/// Swift reserved words. A module name or a generated identifier (the
/// PascalCase package-handle type) colliding with one is unusable from
/// host code, so the default derivation mangles them and explicit values
/// reject them. The default PascalCases the package name, so the members
/// that actually collide with a default are the capital-initial reserved
/// words (`Any`, `Self`); the rest guard the explicit path and mirror the
/// sibling backends' full keyword lists.
const SWIFT_KEYWORDS: &[&str] = &[
    "associatedtype",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "init",
    "inout",
    "internal",
    "let",
    "open",
    "operator",
    "private",
    "protocol",
    "public",
    "rethrows",
    "static",
    "struct",
    "subscript",
    "typealias",
    "var",
    "break",
    "case",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "in",
    "repeat",
    "return",
    "switch",
    "where",
    "while",
    "as",
    "catch",
    "false",
    "is",
    "nil",
    "super",
    "self",
    "Self",
    "throw",
    "throws",
    "true",
    "try",
    "Any",
];

// `Swift` is reserved by swiftc. A module named `Foundation` hides the
// standard Foundation module in ordinary imports.
const SWIFT_STDLIB_MODULES: &[&str] = &["Foundation", "Swift"];

// These generated types can shadow a same-named module in dot qualification.
const SWIFT_SUPPORT_BRANDS: &[&str] = &[
    "KioUnit",
    "Product",
    "Sum",
    "KioNative",
    "KioNativeConstructor",
];
const SWIFT_SUPPORT_BRAND_PREFIXES: &[&str] = &[
    "KioFacade_",
    "KioHostTypeMk_",
    "KioHostTypeIdentity_",
    "KioNewtype_",
    "KioNewtypeMk_",
    "KioForall_",
];

fn swift_support_brand_collision(value: &str) -> bool {
    SWIFT_SUPPORT_BRANDS.contains(&value)
        || SWIFT_SUPPORT_BRAND_PREFIXES
            .iter()
            .any(|prefix| value.starts_with(prefix))
        || value.strip_prefix("KioApply").is_some_and(|arity| {
            !arity.is_empty() && arity.bytes().all(|byte| byte.is_ascii_digit())
        })
}

pub fn default_swift_namespace(pkg_name: &str) -> String {
    let name = source_package_type_name(pkg_name);
    if SWIFT_KEYWORDS.contains(&name.as_str())
        || SWIFT_STDLIB_MODULES.contains(&name.as_str())
        || swift_support_brand_collision(&name)
    {
        let stem = name.trim_end_matches('_');
        let affix = &name[stem.len()..];
        format!("{stem}Package{affix}")
    } else if windows_device_component(&name) {
        format!("{name}_")
    } else {
        name
    }
}

/// Validate the capital-initial Swift module name the host writes in an import.
pub fn validate_swift_namespace(value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !(first_ok && rest_ok) {
        return Err("a Swift module name matches `[A-Z][A-Za-z0-9_]*` (a capital initial, matching the default derivation)".to_owned());
    }
    if SWIFT_KEYWORDS.contains(&value) {
        return Err(format!(
            "`{value}` is a Swift reserved word, so host code could not `import` it"
        ));
    }
    if SWIFT_STDLIB_MODULES.contains(&value) {
        return Err(format!(
            "`{value}` shadows a Swift stdlib module the artifact or its host imports"
        ));
    }
    if swift_support_brand_collision(value) {
        return Err(format!(
            "it collides with a generated Swift support type named `{value}`"
        ));
    }
    Ok(())
}

/// No keyword table is needed here (unlike the other backends): every
/// Haskell keyword (`case`, `class`, `data`, `where`, …) is lowercase,
/// and a GHC module name — like the derived namespace — always begins
/// with an uppercase letter, so a keyword collision is impossible.
const HASKELL_RESERVED_MODULES: &[&str] = &["Main", "Prelude"];

pub fn default_haskell_namespace(pkg_name: &str) -> String {
    let name = source_package_type_name(pkg_name);
    if HASKELL_RESERVED_MODULES.contains(&name.as_str()) {
        format!("{name}Package")
    } else if windows_device_component(&name) {
        format!("{name}_")
    } else {
        name
    }
}

/// Whether `segment` is a legal GHC module-name segment:
/// `[A-Z][A-Za-z0-9_']*` (upper-case initial, then module-ident chars —
/// the `'` prime is legal in Haskell identifiers).
fn haskell_module_segment_ok(segment: &str) -> bool {
    let mut chars = segment.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'');
    first_ok && rest_ok
}

/// Validate an explicit haskell `namespace` value: a dotted GHC module
/// path (`Com.Acme.Greeter`), each segment `[A-Z][A-Za-z0-9_']*`. The
/// whole value may not be `Main` or `Prelude`
/// ([`HASKELL_RESERVED_MODULES`]) — but a dotted path whose *final*
/// segment is one of those is fine (`Acme.Main` is its own module,
/// colliding with neither the program `Main` nor the implicit `Prelude`).
pub fn validate_haskell_namespace(value: &str) -> Result<(), String> {
    if value.is_empty() || !value.split('.').all(haskell_module_segment_ok) {
        return Err("a GHC module name is a `.`-separated chain of segments each matching `[A-Z][A-Za-z0-9_']*`".to_owned());
    }
    if HASKELL_RESERVED_MODULES.contains(&value) {
        return Err(format!(
            "a module named `{value}` collides with the host's own `{value}` (the program's `Main`, or the implicit `Prelude`)"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_module_names_are_valid_for_each_backend() {
        let sources = [
            "foo",
            "_foo",
            "_my_app_",
            "_kio_forall_",
            "foo_",
            "foo__",
            "foo_bar",
            "foo123_bar4",
            "kio_pkg_foo",
            "class",
            "class_",
            "main",
            "main_",
            "swift",
            "swift_pkg",
            "shapes",
            "shapes_pkg",
            "kio_runtime",
            "kio_runtime_pkg",
            "product",
            "product_pkg",
        ];
        type NamespaceRule = (
            &'static str,
            fn(&str) -> String,
            fn(&str) -> Result<(), String>,
        );
        let rules: [NamespaceRule; 7] = [
            ("js/ts", default_js_namespace, validate_js_namespace),
            (
                "python",
                default_python_namespace,
                validate_python_namespace,
            ),
            ("java", default_java_namespace, validate_java_namespace),
            ("rust", default_rust_namespace, validate_rust_namespace),
            ("go", default_go_namespace, validate_go_namespace),
            ("swift", default_swift_namespace, validate_swift_namespace),
            (
                "haskell",
                default_haskell_namespace,
                validate_haskell_namespace,
            ),
        ];
        for (host, default, validate) in rules {
            for source in sources {
                let namespace = default(source);
                assert!(
                    validate(&namespace).is_ok(),
                    "{host}: {source} -> {namespace}"
                );
            }
        }
    }

    #[test]
    fn rust_default_is_the_package_name() {
        assert_eq!(default_rust_namespace("greeter"), "greeter");
        assert_eq!(default_rust_namespace("csv_reconcile"), "csv_reconcile");
    }

    #[test]
    fn rust_default_preserves_source_words() {
        assert_eq!(default_rust_namespace("foo123_bar4"), "foo123_bar4");
    }

    #[test]
    fn rust_default_mangles_keyword_collisions() {
        assert_eq!(default_rust_namespace("match"), "match_");
        assert_eq!(default_rust_namespace("crate"), "crate_");
    }

    #[test]
    fn rust_default_avoids_the_ordinary_std_crate_collision() {
        assert_eq!(default_rust_namespace("std"), "std_");
        assert!(rust_crate_import_issue("std").is_some());
        assert!(validate_rust_namespace("std").is_ok());
        assert_eq!(default_rust_namespace("alloc"), "alloc");
        assert_eq!(default_rust_namespace("core"), "core");
    }

    #[test]
    fn rust_explicit_value_accepts_crate_name_grammar() {
        assert!(validate_rust_namespace("greeter").is_ok());
        assert!(validate_rust_namespace("my-kiopkg").is_ok());
        assert!(validate_rust_namespace("_private").is_ok());
        assert!(validate_rust_namespace("v2_reader").is_ok());
    }

    #[test]
    fn rust_explicit_value_rejects_bad_grammar_and_keywords() {
        assert!(validate_rust_namespace("").is_err());
        assert!(validate_rust_namespace("9lives").is_err());
        assert!(validate_rust_namespace("has space").is_err());
        assert!(validate_rust_namespace("a.b").is_err());
        assert!(validate_rust_namespace("match").is_err());
    }

    #[test]
    fn go_default_is_the_package_name() {
        assert_eq!(default_go_namespace("greeter"), "greeter");
        assert_eq!(default_go_namespace("csv_reconcile"), "csv_reconcile");
    }

    #[test]
    fn go_default_mangles_keyword_collisions() {
        assert_eq!(default_go_namespace("select"), "select_");
        assert_eq!(default_go_namespace("type"), "type_");
    }

    #[test]
    fn go_default_mangles_unimportable_package_names() {
        assert_eq!(default_go_namespace("main"), "main_");
        assert_eq!(default_go_namespace("internal"), "internal");
    }

    #[test]
    fn go_explicit_value_accepts_package_name_grammar() {
        assert!(validate_go_namespace("greeter").is_ok());
        assert!(validate_go_namespace("acme_greeter").is_ok());
        assert!(validate_go_namespace("v2").is_ok());
        assert!(validate_go_namespace("_x").is_ok());
    }

    #[test]
    fn go_explicit_value_rejects_bad_grammar_and_keywords() {
        assert!(validate_go_namespace("").is_err());
        assert!(validate_go_namespace("9lives").is_err());
        assert!(validate_go_namespace("MixedCase").is_err());
        assert!(validate_go_namespace("has-dash").is_err());
        assert!(validate_go_namespace("select").is_err());
    }

    #[test]
    fn go_explicit_value_rejects_unimportable_package_names() {
        assert!(validate_go_namespace("main").is_err());
        assert!(validate_go_namespace("internal").is_ok());
    }

    #[test]
    fn java_default_is_the_package_name() {
        assert_eq!(default_java_namespace("greeter"), "greeter");
        assert_eq!(default_java_namespace("java"), "java_");
        assert!(java_package_import_issue("java.acme").is_some());
        assert!(validate_java_namespace("java.acme").is_ok());
        for package in ["javax.acme", "org.java", "java_"] {
            assert!(java_package_import_issue(package).is_none());
        }
    }

    #[test]
    fn java_default_mangles_keyword_collisions() {
        assert_eq!(default_java_namespace("package"), "package_");
        assert_eq!(default_java_namespace("import"), "import_");
    }

    #[test]
    fn java_explicit_value_accepts_dotted_packages() {
        assert!(validate_java_namespace("greeter").is_ok());
        assert!(validate_java_namespace("com.acme.greeter").is_ok());
        assert!(validate_java_namespace("_x.y1").is_ok());
    }

    #[test]
    fn java_explicit_value_rejects_bad_segments() {
        assert!(validate_java_namespace("").is_err());
        assert!(validate_java_namespace("a..b").is_err());
        assert!(validate_java_namespace("com.import.x").is_err());
        assert!(validate_java_namespace("9lives").is_err());
        assert!(validate_java_namespace("a-b").is_err());
    }

    #[test]
    fn python_default_is_the_package_name() {
        assert_eq!(default_python_namespace("greeter"), "greeter");
        assert_eq!(default_python_namespace("csv_reconcile"), "csv_reconcile");
    }

    #[test]
    fn python_default_keeps_ordinary_names_and_soft_keywords() {
        for name in ["match", "main", "acme_calendar", "json_", "winreg_"] {
            assert_eq!(default_python_namespace(name), name);
            assert_eq!(python_package_import_issue(name), None);
        }
    }

    #[test]
    fn python_default_mangles_keyword_collisions() {
        assert_eq!(default_python_namespace("import"), "import_");
        assert_eq!(default_python_namespace("class"), "class_");
        assert_eq!(default_python_namespace("class_"), "class_");
        assert_eq!(default_python_namespace("kio_static"), "kio_static_");
        for name in ["kio_static_v1", "kio_static_tools", "kio_static2"] {
            assert_eq!(default_python_namespace(name), name);
            assert!(validate_python_namespace(name).is_ok());
        }
    }

    #[test]
    fn python_default_avoids_stdlib_root_names_on_supported_platforms() {
        for name in [
            "sys",
            "builtins",
            "_io",
            "time",
            "marshal",
            "errno",
            "__main__",
            "calendar",
            "json",
            "types",
            "typing",
            "winreg",
            "_scproxy",
            "posix",
            "tomllib",
            "annotationlib",
            "profiling",
        ] {
            assert_eq!(default_python_namespace(name), format!("{name}_"));
            assert!(python_package_import_issue(name).is_some());
            assert!(validate_python_namespace(name).is_ok());
        }
        assert!(
            PYTHON_STDLIB_ROOT_NAMES
                .windows(2)
                .all(|pair| pair[0] < pair[1])
        );
        assert!(PYTHON_STDLIB_ROOT_NAMES.iter().all(|name| {
            PYTHON_STDLIB_ROOT_NAMES
                .binary_search(&format!("{name}_").as_str())
                .is_err()
        }));
    }

    #[test]
    fn python_explicit_value_accepts_identifier_grammar() {
        assert!(validate_python_namespace("greeter").is_ok());
        assert!(validate_python_namespace("acme_greeter").is_ok());
        assert!(validate_python_namespace("v2").is_ok());
        assert!(validate_python_namespace("_x").is_ok());
        assert!(validate_python_namespace("MixedCase").is_ok());
        assert!(validate_python_namespace("match").is_ok());
    }

    #[test]
    fn python_explicit_value_rejects_bad_grammar_and_keywords() {
        assert!(validate_python_namespace("").is_err());
        assert!(validate_python_namespace("9lives").is_err());
        assert!(validate_python_namespace("has-dash").is_err());
        assert!(validate_python_namespace("a.b").is_err());
        assert!(validate_python_namespace("import").is_err());
        assert!(validate_python_namespace("None").is_err());
    }

    #[test]
    fn python_support_directory_is_reserved_across_filesystems() {
        for name in ["kio_static", "KIO_STATIC", "Kio_Static"] {
            let neighbor = format!("{name}_");
            assert!(
                validate_python_namespace(name)
                    .unwrap_err()
                    .contains(&neighbor)
            );
            assert!(validate_python_namespace(&neighbor).is_ok());
        }
    }

    #[test]
    fn js_default_is_the_package_name_verbatim() {
        assert_eq!(default_js_namespace("greeter"), "greeter");
        assert_eq!(default_js_namespace("csv_reconcile"), "csv_reconcile");
        assert_eq!(default_js_namespace("class"), "class");
    }

    #[test]
    fn js_explicit_value_accepts_module_stem_grammar() {
        assert!(validate_js_namespace("greeter").is_ok());
        assert!(validate_js_namespace("acme_greeter").is_ok());
        assert!(validate_js_namespace("v2").is_ok());
        assert!(validate_js_namespace("_x").is_ok());
        // The stem grammar admits any case (unlike Go's lower-case rule).
        assert!(validate_js_namespace("Greeter").is_ok());
    }

    #[test]
    fn js_explicit_value_rejects_bad_grammar() {
        assert!(validate_js_namespace("").is_err());
        assert!(validate_js_namespace("9lives").is_err());
        assert!(validate_js_namespace("has space").is_err());
        assert!(validate_js_namespace("a.b").is_err());
        assert!(validate_js_namespace("has-dash").is_err());
    }

    #[test]
    fn public_package_types_start_with_the_first_source_word() {
        assert_eq!(source_package_type_name("my_app"), "MyApp");
        assert_eq!(source_package_type_name("_my_app_"), "MyApp_");
    }

    #[test]
    fn swift_default_pascal_cases_the_package_name() {
        assert_eq!(default_swift_namespace("greeter"), "Greeter");
        assert_eq!(default_swift_namespace("csv_reconcile"), "CsvReconcile");
        assert_eq!(default_swift_namespace("_my_app_"), "MyApp_");
        assert_eq!(default_swift_namespace("my_app_"), "MyApp_");
        assert_eq!(default_swift_namespace("foo123_bar4"), "Foo123Bar4");
        // The golden package named `main` — `main` is not reserved in
        // Swift (no stdlib `Main`), so it derives cleanly, unlike Go.
        assert_eq!(default_swift_namespace("main"), "Main");
    }

    #[test]
    fn swift_default_mangles_reserved_word_collisions() {
        // The default PascalCases, so the reserved words it can hit are the
        // capital-initial ones: `any` → `Any`, `self` → `Self`.
        assert_eq!(default_swift_namespace("any"), "AnyPackage");
        assert_eq!(default_swift_namespace("self"), "SelfPackage");
    }

    #[test]
    fn swift_default_mangles_stdlib_module_shadowing() {
        // `Swift` is reserved by swiftc; `Foundation` link-collides for a
        // host that also imports the real Foundation.
        assert_eq!(default_swift_namespace("swift"), "SwiftPackage");
        assert_eq!(default_swift_namespace("foundation"), "FoundationPackage");
    }

    #[test]
    fn swift_explicit_value_accepts_upper_camel_module_names() {
        assert!(validate_swift_namespace("Greeter").is_ok());
        assert!(validate_swift_namespace("AcmeGreeter").is_ok());
        assert!(validate_swift_namespace("V2Reader").is_ok());
        assert!(validate_swift_namespace("My_Module").is_ok());
    }

    #[test]
    fn swift_explicit_value_rejects_bad_grammar_and_reserved() {
        assert!(validate_swift_namespace("").is_err());
        // Lowercase initial: rejected per the capital-initial requirement.
        assert!(validate_swift_namespace("greeter").is_err());
        assert!(validate_swift_namespace("9lives").is_err());
        assert!(validate_swift_namespace("Has Space").is_err());
        assert!(validate_swift_namespace("Dotted.Name").is_err());
        assert!(validate_swift_namespace("Has-Dash").is_err());
        assert!(validate_swift_namespace("Any").is_err());
        assert!(validate_swift_namespace("Self").is_err());
    }

    #[test]
    fn swift_explicit_value_rejects_stdlib_module_shadowing() {
        assert!(validate_swift_namespace("Swift").is_err());
        assert!(validate_swift_namespace("Foundation").is_err());
    }

    #[test]
    fn haskell_default_pascal_cases_the_package_name() {
        assert_eq!(default_haskell_namespace("greeter"), "Greeter");
        assert_eq!(default_haskell_namespace("csv_reconcile"), "CsvReconcile");
        assert_eq!(default_haskell_namespace("_my_app_"), "MyApp_");
        assert_eq!(default_haskell_namespace("my_app_"), "MyApp_");
        assert_eq!(default_haskell_namespace("foo123_bar4"), "Foo123Bar4");
    }

    #[test]
    fn haskell_default_mangles_main_and_prelude() {
        assert_eq!(default_haskell_namespace("main"), "MainPackage");
        assert_eq!(default_haskell_namespace("prelude"), "PreludePackage");
    }

    #[test]
    fn haskell_explicit_value_accepts_dotted_module_paths() {
        assert!(validate_haskell_namespace("Greeter").is_ok());
        assert!(validate_haskell_namespace("Com.Acme.Greeter").is_ok());
        assert!(validate_haskell_namespace("Greeter'").is_ok());
        assert!(validate_haskell_namespace("V2.Reader_").is_ok());
        // A reserved word as a *non-whole* final segment is its own
        // module, colliding with neither `Main` nor `Prelude`.
        assert!(validate_haskell_namespace("Acme.Main").is_ok());
        assert!(validate_haskell_namespace("Acme.Prelude").is_ok());
    }

    #[test]
    fn haskell_explicit_value_rejects_bad_segments_and_reserved_whole_names() {
        assert!(validate_haskell_namespace("").is_err());
        assert!(validate_haskell_namespace("greeter").is_err()); // lowercase initial
        assert!(validate_haskell_namespace("Com..Greeter").is_err());
        assert!(validate_haskell_namespace("Com.Acme-X").is_err());
        assert!(validate_haskell_namespace("9Lives").is_err());
        assert!(validate_haskell_namespace("Main").is_err());
        assert!(validate_haskell_namespace("Prelude").is_err());
    }

    #[test]
    fn java_package_paths_are_independent_of_class_names() {
        for name in ["shapes", "kio_runtime"] {
            assert_eq!(default_java_namespace(name), name);
            assert!(validate_java_namespace(name).is_ok());
        }
        assert!(validate_java_namespace("com.acme.kio_runtime").is_ok());
        assert!(validate_java_namespace("__").is_ok());
        assert!(
            validate_java_namespace("com._.x").is_err(),
            "`_` is a Java 9+ reserved word"
        );
        assert!(validate_java_namespace("com.acme.shaping").is_ok());
    }

    #[test]
    fn go_qualifiers_are_independent_of_package_scope_roles() {
        for name in ["unit", "product", "sum", "kio_sum", "host", "new", "____"] {
            assert_eq!(default_go_namespace(name), name);
            assert!(validate_go_namespace(name).is_ok());
        }
    }

    #[test]
    fn go_explicit_value_rejects_blank_qualifier() {
        assert!(validate_go_namespace("_").is_err());
        assert!(validate_go_namespace("united").is_ok());
        assert!(validate_go_namespace("product_row").is_ok());
        assert!(validate_go_namespace("sum_k0_case").is_ok());
    }

    #[test]
    fn swift_default_mangles_support_brand_collisions() {
        assert_eq!(default_swift_namespace("kio_unit"), "KioUnitPackage");
        assert_eq!(default_swift_namespace("_kio_forall_"), "KioForallPackage_");
        assert_eq!(default_swift_namespace("product"), "ProductPackage");
        assert_eq!(default_swift_namespace("sum"), "SumPackage");
        assert_eq!(default_swift_namespace("kio_apply1"), "KioApply1Package");
        assert_eq!(default_swift_namespace("kio_native"), "KioNativePackage");
        assert_eq!(
            default_swift_namespace("kio_native_constructor"),
            "KioNativeConstructorPackage"
        );
    }

    #[test]
    fn swift_explicit_value_rejects_support_brands() {
        assert!(validate_swift_namespace("KioUnit").is_err());
        assert!(validate_swift_namespace("Product").is_err());
        assert!(validate_swift_namespace("Sum").is_err());
        assert!(validate_swift_namespace("KioApply2").is_err());
        assert!(validate_swift_namespace("KioNative").is_err());
        assert!(validate_swift_namespace("KioNativeConstructor").is_err());
        assert!(validate_swift_namespace("KioHostTypeIdentity_api__Box").is_err());
        assert!(validate_swift_namespace("KioFacade_Product_K2_P0_P1").is_err());
        assert!(validate_swift_namespace("KioHostTypeMk_api__Box").is_err());
        assert!(validate_swift_namespace("KioHostTypeMk_api__Box").is_err());
        assert!(validate_swift_namespace("KioNewtype_api__Token").is_err());
        assert!(validate_swift_namespace("KioNewtypeMk_api__Token").is_err());
        assert!(validate_swift_namespace("KioForall_api__HostFn_apply_U0").is_err());
        assert!(validate_swift_namespace("KioUnits").is_ok());
        assert!(validate_swift_namespace("Products").is_ok());
        assert!(validate_swift_namespace("KioApplyReader").is_ok());
        assert!(validate_swift_namespace("KioFacades").is_ok());
    }

    #[test]
    fn rust_explicit_value_rejects_empty_brand() {
        assert!(validate_rust_namespace("_").is_err());
        assert!(validate_rust_namespace("___").is_err());
    }
}
