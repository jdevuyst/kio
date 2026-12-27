//! Local native-library descriptors for generated host artifacts.

use crate::ast::TargetBlock;
use crate::backends::haskell::default_cabal_package_name;
use crate::backends::namespace::*;
use crate::backends::skin::{
    NATIVE_ASCII_COMPONENT_MAX, native_ascii_component_fits, windows_device_component,
};
use crate::backends::swift::swift_string_lit;
use crate::build_target::BuildTarget;

type NameValidator = fn(&str) -> Result<(), String>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Output {
    Package,
    Source,
}

impl Output {
    pub(super) fn resolve(target: &TargetBlock) -> Result<Self, String> {
        let backend = BuildTarget::from_id(&target.backend)
            .ok_or_else(|| format!("unknown backend `{}`", target.backend))?;
        match backend.resolve_choice(target, "output")? {
            Some("package") => Ok(Self::Package),
            Some("source") => Ok(Self::Source),
            None => Err(backend.unknown_key_message("output")),
            _ => unreachable!("each native output mode has a writer"),
        }
    }
}

pub(super) fn check_host_boundary(target: &TargetBlock) -> Result<bool, String> {
    let backend = BuildTarget::from_id(&target.backend).expect("resolved native target");
    match backend.resolve_choice(target, "runtime_checks")? {
        None => Ok(false),
        Some("host_boundary") => Ok(true),
        _ => unreachable!("each runtime check has an implementation"),
    }
}

pub(super) struct NativeNames {
    pub(super) code: String,
    pub(super) dependency: Option<String>,
}

impl NativeNames {
    pub(super) fn resolve(target: &TargetBlock, package: &str) -> Result<Option<Self>, String> {
        target.validate_naming()?;
        let Some(backend) = BuildTarget::from_id(&target.backend) else {
            return Ok(None);
        };
        if backend != BuildTarget::KioPrime
            && target.entries.iter().any(|entry| entry.key == "namespace")
        {
            return Err(backend.unknown_key_message("namespace"));
        }
        let (code_field, default_code, validate_code): (
            Option<&str>,
            fn(&str) -> String,
            NameValidator,
        ) = match backend {
            BuildTarget::Js | BuildTarget::Ts => {
                (None, default_js_namespace, validate_js_namespace)
            }
            BuildTarget::Rust => (Some("crate"), default_rust_namespace, validate_crate),
            BuildTarget::Go => (Some("package"), default_go_namespace, validate_go_namespace),
            BuildTarget::Python => (
                Some("package"),
                default_python_namespace,
                validate_python_namespace,
            ),
            BuildTarget::Java => (
                Some("package"),
                default_java_namespace,
                validate_java_namespace,
            ),
            BuildTarget::Swift => (
                Some("module"),
                default_swift_namespace,
                validate_swift_namespace,
            ),
            BuildTarget::Haskell => (
                Some("module"),
                default_haskell_namespace,
                validate_haskell_namespace,
            ),
            BuildTarget::KioPrime => return Ok(None),
        };
        let code = match code_field {
            Some(field) => {
                let configured = target.naming_override(field)?;
                let code = configured.map_or_else(|| default_code(package), str::to_owned);
                validate_code(&code).map_err(|reason| {
                    invalid_name(field, &code, package, configured.is_some(), &reason)
                })?;
                code
            }
            None => default_code(package),
        };

        let (field, default, validate): (_, _, NameValidator) = match backend {
            BuildTarget::Js | BuildTarget::Ts => {
                ("package", default_npm_dependency(package), validate_npm)
            }
            BuildTarget::Rust => ("package", package.to_owned(), validate_cargo_package),
            BuildTarget::Go => (
                "module",
                default_go_module_name(package),
                validate_go_module,
            ),
            BuildTarget::Python => (
                "distribution",
                default_python_distribution(package),
                validate_distribution,
            ),
            BuildTarget::Java => (
                "artifact",
                default_maven_coordinate(package),
                validate_maven_artifact,
            ),
            BuildTarget::Swift => (
                "product",
                source_package_type_name(package.trim_matches('_')),
                validate_swift_product,
            ),
            BuildTarget::Haskell => (
                "package",
                default_cabal_dependency(package),
                validate_cabal_package,
            ),
            BuildTarget::KioPrime => unreachable!(),
        };
        let override_name = target.naming_override(field)?;
        let dependency = override_name.map_or(default, str::to_owned);
        check_host_boundary(target)?;
        let output = Output::resolve(target)?;
        validate(&dependency)
            .and_then(|()| match output {
                Output::Package => validate_packaging_paths(backend, &dependency),
                Output::Source => Ok(()),
            })
            .map_err(|reason| {
                invalid_name(
                    field,
                    &dependency,
                    package,
                    override_name.is_some(),
                    &reason,
                )
            })?;
        match backend {
            BuildTarget::Js => validate_component(&format!("{code}.js"))?,
            BuildTarget::Ts => validate_component(&format!("{code}.d.ts"))?,
            BuildTarget::Python => {
                validate_component(&code)?;
                validate_output_device_component(&code)?;
            }
            BuildTarget::Java => {
                for segment in code.split('.') {
                    validate_component(segment)?;
                    validate_output_device_component(segment)?;
                }
            }
            BuildTarget::Haskell => {
                for segment in code.split('.') {
                    validate_output_device_component(segment)?;
                }
            }
            BuildTarget::Go | BuildTarget::Rust | BuildTarget::Swift => {}
            BuildTarget::KioPrime => unreachable!(),
        }
        let dependency = (output == Output::Package).then_some(dependency);
        Ok(Some(Self { code, dependency }))
    }
}

pub(super) fn explicit_import_issue(
    backend: &str,
    field: &str,
    value: &str,
    output: Output,
) -> Option<&'static str> {
    match (BuildTarget::from_id(backend)?, field, output) {
        (BuildTarget::Java, "package", _) => java_package_import_issue(value),
        (BuildTarget::Python, "package", _) => python_package_import_issue(value),
        (BuildTarget::Rust, "crate", _) => rust_crate_import_issue(value),
        (BuildTarget::Go, "module", Output::Package) => go_module_import_issue(value),
        (BuildTarget::Haskell, "package", Output::Package) => cabal_dependency_import_issue(value),
        _ => None,
    }
}

/// Warn about a known Windows conflict for an otherwise valid explicit name.
pub(super) fn explicit_windows_issue(
    backend: &str,
    field: &str,
    value: &str,
    output: Output,
) -> Option<&'static str> {
    match (BuildTarget::from_id(backend)?, field, output) {
        (BuildTarget::Js | BuildTarget::Ts, "package", Output::Package)
            if windows_device_component(value.rsplit('/').next().unwrap_or(value)) =>
        {
            Some(
                "an ordinary npm install would create a Windows device directory; use a different npm dependency alias on Windows",
            )
        }
        (BuildTarget::Python, "package", _) if windows_device_component(value) => {
            Some("the generated Python package directory uses a reserved Windows device name")
        }
        (BuildTarget::Python, "distribution", Output::Package)
            if python_distribution_device_component(value) =>
        {
            Some(
                "building from source with setuptools would create a Windows device directory; install a wheel built on another platform",
            )
        }
        (BuildTarget::Java, "package", _) if value.split('.').any(windows_device_component) => {
            Some("the generated Java package directory uses a reserved Windows device name")
        }
        (BuildTarget::Java, "artifact", Output::Package) if windows_device_component(value) => {
            Some("Maven repository installation would create a Windows device directory")
        }
        (BuildTarget::Swift, "module", Output::Package) if windows_device_component(value) => Some(
            "SwiftPM's build output uses a reserved Windows device name; use a module alias on Windows",
        ),
        (BuildTarget::Haskell, "module", _) if value.split('.').any(windows_device_component) => {
            Some("a generated Haskell module path uses a reserved Windows device name")
        }
        (BuildTarget::Haskell, "package", Output::Package) if windows_device_component(value) => {
            Some("the generated Cabal descriptor filename uses a reserved Windows device name")
        }
        _ => None,
    }
}

fn invalid_name(field: &str, value: &str, package: &str, explicit: bool, reason: &str) -> String {
    let value = value.escape_debug();
    if explicit {
        format!("invalid naming `{field}` value `{value}`: {reason}")
    } else {
        format!(
            "default naming `{field}` value `{value}` from pkg `{package}` is invalid: {reason}; set `naming {{ {field} \"…\" }}`"
        )
    }
}

fn validate_component(name: &str) -> Result<(), String> {
    if name.len() > NATIVE_ASCII_COMPONENT_MAX {
        return Err(format!(
            "native filename component `{name}` is {} bytes, exceeding the limit of {NATIVE_ASCII_COMPONENT_MAX} bytes",
            name.len()
        ));
    }
    Ok(())
}

fn validate_output_device_component(component: &str) -> Result<(), String> {
    if cfg!(windows) && windows_device_component(component) {
        return Err(format!(
            "native output path component `{component}` uses a reserved Windows device name"
        ));
    }
    Ok(())
}

fn default_npm_dependency(package: &str) -> String {
    let name = package.trim_start_matches('_');
    if name.eq_ignore_ascii_case("node_modules") {
        "node-modules".to_owned()
    } else if windows_device_component(name) {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

fn validate_npm(name: &str) -> Result<(), String> {
    fn part(s: &str) -> bool {
        !s.is_empty()
            && !matches!(s, "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-~!'()*".contains(&b))
    }
    let valid = if let Some(scoped) = name.strip_prefix('@') {
        scoped
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name))
    } else {
        part(name) && !name.starts_with(['.', '_'])
    };
    if !valid
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "node_modules" | "favicon.ico"
        )
    {
        return Err("expected a local npm package name or an `@scope/name`".to_owned());
    }
    Ok(())
}

fn validate_crate(name: &str) -> Result<(), String> {
    if name.contains('-') {
        return Err(
            "a Rust crate name is an identifier; use underscores instead of hyphens".to_owned(),
        );
    }
    validate_rust_namespace(name)
}

fn validate_cargo_package(name: &str) -> Result<(), String> {
    let mut bytes = name.bytes();
    if !bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
    {
        return Err(
            "a Cargo package name must start with an ASCII letter or underscore".to_owned(),
        );
    }
    if !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')) {
        return Err(
            "expected only ASCII letters, digits, underscores and hyphens in a Cargo package name"
                .to_owned(),
        );
    }
    Ok(())
}

fn default_go_module_name(package: &str) -> String {
    if go_module_import_issue(package).is_some() || windows_device_component(package) {
        format!("{package}_")
    } else {
        package.to_owned()
    }
}

pub(super) fn go_module_import_issue(name: &str) -> Option<&'static str> {
    (name == "main").then_some("Go rejects imports of the exact module path `main`")
}

fn validate_go_module(name: &str) -> Result<(), String> {
    for component in name.split('/') {
        let stem = component.split('.').next().unwrap_or(component);
        if windows_device_component(component) {
            return Err(format!(
                "Go module path component `{component}` uses a reserved Windows device name"
            ));
        }
        if component.is_empty()
            || component.starts_with('.')
            || component.ends_with('.')
            || stem.rsplit_once('~').is_some_and(|(_, digits)| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            })
            || !component
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_~".contains(&b))
        {
            return Err("expected a valid local Go module path".to_owned());
        }
    }
    validate_go_major_suffix(name)
}

/// A local require/replace uses Go's major suffix grammar even when its
/// module path contains no registry domain.
fn validate_go_major_suffix(name: &str) -> Result<(), String> {
    let Some((_, leaf)) = name.rsplit_once('/') else {
        return Ok(());
    };
    if name.starts_with("gopkg.in/") {
        let versioned = leaf.strip_suffix("-unstable").unwrap_or(leaf);
        let valid = versioned.rsplit_once(".v").is_some_and(|(_, major)| {
            !major.is_empty()
                && major.bytes().all(|byte| byte.is_ascii_digit())
                && (!major.starts_with('0') || (major == "0" && versioned == leaf))
        });
        if !valid {
            return Err(
                "a gopkg.in module path must end in .vN, with no leading zeroes; -unstable requires a positive major version"
                    .to_owned(),
            );
        }
    } else if let Some(major) = leaf.strip_prefix('v')
        && !major.is_empty()
        && major
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && (major.starts_with('0') || major == "1" || major.contains('.'))
    {
        return Err(
            "a Go module path version suffix must be /v2 or higher, without leading zeroes or dots"
                .to_owned(),
        );
    }
    Ok(())
}

fn normalize_distribution(name: &str) -> String {
    name.split(['-', '_', '.'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase()
}

fn python_distribution_device_component(name: &str) -> bool {
    windows_device_component(&normalize_distribution(name))
}

fn default_python_distribution(package: &str) -> String {
    let name = normalize_distribution(package);
    if windows_device_component(&name) {
        format!("{name}-package")
    } else {
        name
    }
}

fn validate_distribution(name: &str) -> Result<(), String> {
    if !name
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        || !name
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(
            "expected a Python distribution name starting and ending with an ASCII letter or digit"
                .to_owned(),
        );
    }
    Ok(())
}

fn default_maven_coordinate(package: &str) -> String {
    if windows_device_component(package) {
        format!("{package}_")
    } else {
        package.to_owned()
    }
}

fn validate_maven_artifact(name: &str) -> Result<(), String> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("expected a bare Maven artifact ID containing only ASCII letters, digits, dots, underscores and hyphens".to_owned());
    }
    Ok(())
}

fn validate_swift_product(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("a SwiftPM product name cannot be empty".to_owned());
    }
    Ok(())
}

fn default_cabal_dependency(package: &str) -> String {
    let name = default_cabal_package_name(package);
    if cabal_dependency_import_issue(&name).is_some() || windows_device_component(&name) {
        format!("{name}-package")
    } else {
        name
    }
}

pub(super) fn cabal_dependency_import_issue(name: &str) -> Option<&'static str> {
    match name {
        "base" => Some("Cabal uses the compiler's installed `base` package"),
        "text" => {
            Some("the generated library depends on `text`, so this name creates a dependency cycle")
        }
        _ => None,
    }
}

fn validate_cabal_package(name: &str) -> Result<(), String> {
    if name.split('-').any(|word| {
        word.is_empty()
            || !word.chars().all(char::is_alphanumeric)
            || word.bytes().all(|b| b.is_ascii_digit())
    }) {
        return Err("expected a Cabal package name with hyphen-separated alphanumeric words, each containing a nondigit".to_owned());
    }
    Ok(())
}

/// Generated and installed filenames impose limits beyond the native name grammar.
fn validate_packaging_paths(backend: BuildTarget, name: &str) -> Result<(), String> {
    match backend {
        BuildTarget::Js | BuildTarget::Ts => name.split('/').try_for_each(validate_component),
        BuildTarget::Python => {
            let stem = normalize_distribution(name).replace('-', "_");
            validate_component(&format!("{stem}-0.0.0-py3-none-any.whl"))
        }
        BuildTarget::Java => {
            validate_component(name)?;
            validate_component(&java_archive_filename(name))
        }
        BuildTarget::Haskell => {
            let file = format!("{name}.cabal");
            validate_component(&file)?;
            validate_output_device_component(&file)
        }
        BuildTarget::Go | BuildTarget::Rust | BuildTarget::Swift => Ok(()),
        BuildTarget::KioPrime => unreachable!("Kio′ has no native package"),
    }
}

pub(super) fn npm_manifest(name: &str, namespace: &str, typed: bool) -> String {
    let exports = if typed {
        format!(
            "{{\n    \"types\": \"./{namespace}.d.ts\",\n    \"import\": \"./{namespace}.js\"\n  }}"
        )
    } else {
        format!("\"./{namespace}.js\"")
    };
    let types = if typed {
        format!("  \"types\": \"./{namespace}.d.ts\",\n")
    } else {
        String::new()
    };
    format!(
        "{{\n  \"name\": \"{name}\",\n  \"version\": \"0.0.0\",\n  \"private\": true,\n  \"type\": \"module\",\n{types}  \"exports\": {exports}\n}}\n"
    )
}

fn baseline_version(baseline: &str) -> String {
    baseline
        .strip_prefix('v')
        .expect("native baseline has a version prefix")
        .replace('_', ".")
}

pub(super) fn python_metadata(
    name: &str,
    namespace: &str,
    baseline: &str,
) -> (String, String, String, String) {
    let normalized = normalize_distribution(name);
    let support = format!("-{normalized}");
    let pth_stem = if windows_device_component(&normalized) {
        &support
    } else {
        &normalized
    };
    let version = baseline_version(baseline);
    let manifest = format!(
        "[build-system]\nrequires = [\"setuptools>=84.1.0\"]\nbuild-backend = \"setuptools.build_meta\"\n\n[project]\nname = \"{name}\"\nversion = \"0.0.0\"\nrequires-python = \">={version}\"\n\n[tool.setuptools]\npackage-dir = {{\"\" = \"src\"}}\npackages = [\"{namespace}\"]\n\n[tool.setuptools.package-data]\n\"{namespace}\" = [\"*.pyi\", \"py.typed\"]\n"
    );
    let setup = format!(
        "from pathlib import Path\nfrom setuptools import setup\nfrom setuptools.command.build_py import build_py\n\nclass BuildPy(build_py):\n    def run(self):\n        super().run()\n        self.copy_tree(\"src/kio_static\", str(Path(self.build_lib) / \"{support}\" / \"kio_static\"))\n        self.copy_file(\"kio-support.pth\", str(Path(self.build_lib) / \"{pth_stem}.pth\"))\n\nsetup(cmdclass={{\"build_py\": BuildPy}})\n"
    );
    (
        manifest,
        setup,
        "include kio-support.pth\nrecursive-include src/kio_static *.pyi py.typed\n".to_owned(),
        format!("{support}\n"),
    )
}

pub(super) fn go_manifest(module: &str, baseline: &str) -> String {
    let version = baseline_version(baseline);
    format!("module {module}\n\ngo {version}\n")
}

const JAVA_LOCAL_PACKAGE_VERSION: &str = "0.0.0";

pub(super) fn java_archive_filename(artifact: &str) -> String {
    format!("{artifact}-{JAVA_LOCAL_PACKAGE_VERSION}.jar")
}

pub(super) fn java_manifest(
    source_package: &str,
    artifact: &str,
    namespace: &str,
    baseline: &str,
) -> String {
    let group = default_maven_coordinate(source_package);
    let version = baseline_version(baseline);
    // These Maven default excludes can also be Java identifiers. Only in
    // those packages start the scan below the excluded directory. Ordinary
    // builds need the full source root to match sources to existing classes.
    let scan = if namespace.split('.').any(|s| {
        matches!(
            s,
            "CVS" | "RCS" | "SCCS" | "BitKeeper" | "ChangeSet" | "_darcs"
        )
    }) {
        let path = namespace.replace('.', "/");
        format!(
            r#"        <executions>
          <execution>
            <id>default-compile</id>
            <configuration>
              <compileSourceRoots>
                <compileSourceRoot>${{project.build.sourceDirectory}}/{path}</compileSourceRoot>
              </compileSourceRoots>
            </configuration>
          </execution>
        </executions>
"#
        )
    } else {
        String::new()
    };
    format!(
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>{group}</groupId>
  <artifactId>{artifact}</artifactId>
  <version>{JAVA_LOCAL_PACKAGE_VERSION}</version>
  <properties>
    <maven.compiler.release>{version}</maven.compiler.release>
    <maven.compiler.parameters>true</maven.compiler.parameters>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
  <build>
    <plugins>
      <plugin>
        <groupId>org.apache.maven.plugins</groupId>
        <artifactId>maven-compiler-plugin</artifactId>
        <version>3.16.0</version>
{scan}      </plugin>
      <plugin>
        <groupId>org.apache.maven.plugins</groupId>
        <artifactId>maven-jar-plugin</artifactId>
        <version>3.5.1</version>
        <configuration>
          <addDefaultExcludes>false</addDefaultExcludes>
          <includes><include>**/*.class</include></includes>
        </configuration>
      </plugin>
    </plugins>
  </build>
</project>
"#
    )
}

/// Return the directory for the library sources together with the manifest
/// that selects it. A Swift module name needn't be a portable directory name.
pub(super) fn swift_manifest(
    product: &str,
    namespace: &str,
    baseline: &str,
    sources: &[(&str, String)],
) -> (String, String) {
    let (dir, path) =
        if native_ascii_component_fits(namespace) && !windows_device_component(namespace) {
            (format!("Sources/{namespace}"), "")
        } else {
            ("Sources".to_owned(), r#"path: "Sources", "#)
        };
    let paths = sources
        .iter()
        .map(|(path, _)| swift_string_lit(path))
        .collect::<Vec<_>>()
        .join(", ");
    let version = baseline_version(baseline);
    let product = swift_string_lit(product);
    let manifest = format!(
        r#"// swift-tools-version: {version}
// Generated by Kio. Add this directory as a local Swift package.
// See {dir}/API.swift for the functions your app can call.
import PackageDescription

let package = Package(
    name: {product},
    products: [.library(name: {product}, targets: ["{namespace}"])],
    targets: [.target(name: "{namespace}", {path}sources: [{paths}])]
)
"#
    );
    (dir, manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_dependency_defaults_escape_intrinsic_import_conflicts() {
        assert_eq!(default_go_module_name("main"), "main_");
        assert_eq!(default_go_module_name("main_"), "main_");
        assert_eq!(go_module_import_issue("example/main"), None);
        assert!(validate_go_module("main").is_ok());
        assert_eq!(default_cabal_dependency("base"), "base-package");
        assert_eq!(default_cabal_dependency("_text_"), "text-package");
        assert_eq!(default_cabal_dependency("my_app"), "my-app");
        for name in ["base", "text"] {
            assert!(validate_cabal_package(name).is_ok());
        }
    }

    #[test]
    fn device_conflicts_are_specific_to_the_native_name_role() {
        for name in ["example.org/CON.part/client", "a/LPT1", "aux"] {
            let error = validate_go_module(name).unwrap_err();
            assert!(error.contains("reserved Windows device name"), "{error}");
        }
        assert!(validate_go_module("example.org/con_/v2").is_ok());
        assert_eq!(default_npm_dependency("_con"), "con_");
        assert_eq!(default_python_distribution("_con"), "con-package");
        assert_eq!(default_cabal_dependency("_con"), "con-package");
        let (manifest, setup, _, _) = python_metadata("Con", "app", "v3_10");
        assert!(manifest.contains("name = \"Con\""));
        assert!(setup.contains("\"-con.pth\""));
        let manifest = java_manifest("con", "client", "con_", "v21");
        assert!(manifest.contains("<groupId>con_</groupId>"));
        assert!(manifest.contains("<artifactId>client</artifactId>"));
        for (backend, field, name) in [
            ("js", "package", "@scope/CON.ext"),
            ("ts", "package", "con"),
            ("python", "distribution", "Con"),
            ("python", "package", "LPT2"),
            ("java", "artifact", "con"),
            ("java", "package", "com.Con.client"),
            ("swift", "module", "CON"),
            ("haskell", "module", "Com.Con.Client"),
            ("haskell", "package", "Con"),
        ] {
            assert!(
                explicit_windows_issue(backend, field, name, Output::Package).is_some(),
                "{backend}:{field}"
            );
        }
        for (backend, field, name) in [
            ("js", "package", "@con/client"),
            ("rust", "package", "con"),
            ("rust", "crate", "con"),
            ("go", "package", "con"),
            ("swift", "product", "Con"),
        ] {
            assert!(
                explicit_windows_issue(backend, field, name, Output::Package).is_none(),
                "{backend}:{field}"
            );
        }
    }

    #[test]
    fn go_module_major_suffix_matches_local_dependency_rules() {
        for name in [
            "greeter",
            "v1",
            "local/sample/v2",
            "example.com/interop/v10",
            "example.com/interop/v1/client",
            "example.com/interop/v2beta",
            "example.com/interop/v2-unstable",
            "example.com/interop/V2",
            "gopkg.in",
            "gopkg.in/check.v0",
            "gopkg.in/check.v1",
            "gopkg.in/owner/check.v10-unstable",
        ] {
            assert!(validate_go_module(name).is_ok(), "{name}");
        }
        for name in [
            "example.com/interop/v0",
            "example.com/interop/v1",
            "local/sample/v1",
            "example.com/interop/v01",
            "example.com/interop/v2.0",
            "example.com/interop/v.2",
        ] {
            let error = validate_go_module(name).unwrap_err();
            assert!(
                error.contains("version suffix must be /v2 or higher"),
                "{name}: {error}"
            );
        }
        for name in [
            "gopkg.in/check",
            "gopkg.in/check/v2",
            "gopkg.in/check.v01",
            "gopkg.in/check.v0-unstable",
        ] {
            let error = validate_go_module(name).unwrap_err();
            assert!(error.contains("must end in .vN"), "{name}: {error}");
        }
    }

    #[test]
    fn cargo_package_names_follow_local_package_rules() {
        for name in ["_", "_app", "a-", "Native9", "type", "std"] {
            assert!(validate_cargo_package(name).is_ok(), "{name}");
        }
        for name in ["", "-", "-app", "9app", "app.ext"] {
            assert!(validate_cargo_package(name).is_err(), "{name}");
        }
    }

    #[test]
    fn swift_target_uses_the_module_name_when_it_fits_a_portable_directory() {
        let longest = "A".repeat(NATIVE_ASCII_COMPONENT_MAX);
        let (dir, manifest) = swift_manifest("Product", &longest, "v6_4", &[]);
        assert_eq!(dir, format!("Sources/{longest}"));
        assert!(!manifest.contains("path:"));
        for module in ["CON", "aux", &format!("{longest}A")] {
            let (dir, manifest) = swift_manifest("Product", module, "v6_4", &[]);
            assert_eq!(dir, "Sources");
            assert!(manifest.contains(&format!(r#".target(name: "{module}", path: "Sources","#)));
        }
    }

    #[test]
    fn java_archive_filename_uses_only_artifact_and_version() {
        let artifact = "a".repeat(245);
        assert!(validate_packaging_paths(BuildTarget::Java, &artifact).is_ok());
        assert!(validate_packaging_paths(BuildTarget::Java, &format!("{artifact}a")).is_err());
        let manifest = java_manifest("billing", "invoices", "com.acme.billing", "v21");
        assert!(manifest.contains("<groupId>billing</groupId>"));
        assert!(manifest.contains("<artifactId>invoices</artifactId>"));
        assert!(!manifest.contains("<compileSourceRoot>"));
    }

    #[test]
    fn java_compiler_scans_inside_packages_excluded_by_maven() {
        for component in ["CVS", "RCS", "SCCS", "BitKeeper", "ChangeSet", "_darcs"] {
            let manifest = java_manifest("app", "app", &format!("org.{component}.client"), "v21");
            assert!(manifest.contains(&format!("<compileSourceRoot>${{project.build.sourceDirectory}}/org/{component}/client</compileSourceRoot>")));
        }
        for namespace in ["org.cvs.client", "CVS_", "src.main.resources", "target"] {
            let manifest = java_manifest("app", "app", namespace, "v21");
            assert!(!manifest.contains("<compileSourceRoot>"));
        }
    }

    #[test]
    fn npm_defaults_preserve_valid_names_and_repair_native_invalid_defaults() {
        for (package, expected) in [
            ("my_app", "my_app"),
            ("_my_app_", "my_app_"),
            ("node_modules", "node-modules"),
            ("_node_modules", "node-modules"),
            ("node_modules_", "node_modules_"),
            ("fs", "fs"),
        ] {
            let name = default_npm_dependency(package);
            assert_eq!(name, expected);
            assert!(validate_npm(&name).is_ok(), "{name}");
        }
    }

    #[test]
    fn npm_name_and_relative_entry_are_independent() {
        let manifest = npm_manifest("@acme/app-client", "my_app", true);
        assert!(manifest.contains(r#""name": "@acme/app-client""#));
        assert!(manifest.contains(r#""types": "./my_app.d.ts""#));
        assert!(manifest.contains(r#""import": "./my_app.js""#));
        for name in ["fs", "LocalLib", "app~local", "@Acme/_app"] {
            assert!(validate_npm(name).is_ok(), "{name}");
        }
        for name in [
            "_my_app_",
            "node_modules",
            "app+local",
            "@acme/../app-client",
        ] {
            assert!(validate_npm(name).is_err(), "{name}");
        }
    }
}
