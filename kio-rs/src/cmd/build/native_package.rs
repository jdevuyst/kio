//! Local native-library descriptors for generated host artifacts.

/// The `kio-` prefix avoids Node built-in module names. Source namespaces
/// cannot contain hyphens, so the `kio-x-` byte escape is disjoint from the
/// readable lowercase form and preserves every other namespace exactly.
pub(super) fn npm_name(namespace: &str) -> String {
    if namespace
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_lowercase)
        && namespace
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        format!("kio-{namespace}")
    } else {
        format!(
            "kio-x-{}",
            namespace
                .bytes()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }
}

pub(super) fn npm_manifest(namespace: &str, typed: bool) -> String {
    let name = npm_name(namespace);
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

/// Python distribution normalization folds punctuation and case. Keep the
/// readable source-shaped class disjoint from the exact-byte fallback.
pub(super) fn python_name(namespace: &str) -> String {
    let readable = namespace.split('_').all(|word| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    }) && namespace
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_lowercase);
    if readable {
        format!("kio-s-{}", namespace.replace('_', "-"))
    } else {
        format!(
            "kio-x-{}",
            namespace
                .bytes()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }
}

pub(super) fn python_metadata(namespace: &str, baseline: &str) -> (String, String, String, String) {
    let name = python_name(namespace);
    let support = format!("-{name}");
    let version = baseline_version(baseline);
    let manifest = format!(
        "[build-system]\nrequires = [\"setuptools>=78\"]\nbuild-backend = \"setuptools.build_meta\"\n\n[project]\nname = \"{name}\"\nversion = \"0.0.0\"\nrequires-python = \">={version}\"\n\n[tool.setuptools]\npackage-dir = {{\"\" = \"src\"}}\npackages = [\"{namespace}\"]\n\n[tool.setuptools.package-data]\n\"{namespace}\" = [\"*.pyi\", \"py.typed\"]\n"
    );
    let setup = format!(
        "from pathlib import Path\nfrom setuptools import setup\nfrom setuptools.command.build_py import build_py\n\nclass BuildPy(build_py):\n    def run(self):\n        super().run()\n        self.copy_tree(\"src/kio_static\", str(Path(self.build_lib) / \"{support}\" / \"kio_static\"))\n        self.copy_file(\"kio-support.pth\", str(Path(self.build_lib) / \"{name}.pth\"))\n\nsetup(cmdclass={{\"build_py\": BuildPy}})\n"
    );
    (
        manifest,
        setup,
        "include kio-support.pth\nrecursive-include src/kio_static *.pyi py.typed\n".to_owned(),
        format!("{support}\n"),
    )
}

pub(super) fn go_manifest(namespace: &str, baseline: &str) -> String {
    let version = baseline_version(baseline);
    format!("module kio/pkg-{namespace}\n\ngo {version}\n")
}

const JAVA_LOCAL_PACKAGE_VERSION: &str = "0.0.0";

fn java_artifact_id(namespace: &str) -> String {
    namespace
        .rsplit('.')
        .next()
        .unwrap_or(namespace)
        .replace('$', "-")
}

pub(super) fn java_archive_filename(namespace: &str) -> String {
    format!(
        "{}-{JAVA_LOCAL_PACKAGE_VERSION}.jar",
        java_artifact_id(namespace)
    )
}

pub(super) fn java_manifest(namespace: &str, baseline: &str) -> String {
    // Hyphens cannot occur in Java namespaces, so this escape is reversible.
    let group = namespace.replace('$', "-");
    let artifact = java_artifact_id(namespace);
    let path = namespace.replace('.', "/");
    let version = baseline_version(baseline);
    let build_directory = if namespace
        .split('.')
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("target"))
    {
        "    <directory>${project.basedir}/.kio-maven</directory>\n"
    } else {
        ""
    };
    format!(
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n  <modelVersion>4.0.0</modelVersion>\n  <groupId>{group}</groupId>\n  <artifactId>{artifact}</artifactId>\n  <version>{JAVA_LOCAL_PACKAGE_VERSION}</version>\n  <properties>\n    <maven.compiler.release>{version}</maven.compiler.release>\n    <maven.compiler.parameters>true</maven.compiler.parameters>\n    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>\n  </properties>\n  <build>\n{build_directory}    <sourceDirectory>${{project.basedir}}</sourceDirectory>\n    <plugins>\n      <plugin>\n        <groupId>org.apache.maven.plugins</groupId>\n        <artifactId>maven-compiler-plugin</artifactId>\n        <version>3.16.0</version>\n        <configuration><includes><include>{path}/**/*.java</include></includes></configuration>\n      </plugin>\n    </plugins>\n  </build>\n</project>\n"
    )
}

pub(super) fn swift_manifest(namespace: &str, baseline: &str) -> String {
    let version = baseline_version(baseline);
    format!(
        "// swift-tools-version: {version}\nimport PackageDescription\n\nlet package = Package(\n    name: \"{namespace}\",\n    products: [.library(name: \"{namespace}\", targets: [\"{namespace}\"])],\n    targets: [.target(name: \"{namespace}\", path: \".\", sources: [\"pkg.swift\", \"host.swift\", \"shapes.swift\", \"ffi.swift\", \"kio_runtime.swift\"])]\n)\n"
    )
}

#[cfg(test)]
mod tests {
    use super::{java_archive_filename, java_manifest, npm_name, python_name};

    #[test]
    fn python_distribution_identity_survives_normalization() {
        assert_eq!(python_name("foo_bar"), "kio-s-foo-bar");
        assert_eq!(python_name("foo__bar"), "kio-x-666f6f5f5f626172");
        assert_eq!(python_name("Foo_bar"), "kio-x-466f6f5f626172");
        assert_eq!(python_name("_foo"), "kio-x-5f666f6f");
        assert_eq!(python_name("foo_"), "kio-x-666f6f5f");
    }

    #[test]
    fn maven_coordinates_keep_namespace_identity() {
        let manifest = java_manifest("org.A$B.Upper_Name", "v21");
        assert!(manifest.contains("<groupId>org.A-B.Upper_Name</groupId>"));
        assert!(manifest.contains("<artifactId>Upper_Name</artifactId>"));
        assert!(manifest.contains("<include>org/A$B/Upper_Name/**/*.java</include>"));
        assert!(manifest.contains("<maven.compiler.release>21</maven.compiler.release>"));
    }

    #[test]
    fn maven_archive_filename_uses_manifest_artifact_and_version() {
        let at_limit = format!("{}a", "a_".repeat(122));
        let beyond = format!("{at_limit}_");
        assert_eq!(java_archive_filename(&at_limit).len(), 255);
        assert_eq!(java_archive_filename(&beyond).len(), 256);
        assert_eq!(java_archive_filename("org.A$B"), "A-B-0.0.0.jar");
        let manifest = java_manifest("org.A$B", "v21");
        assert!(manifest.contains("<artifactId>A-B</artifactId>"));
        assert!(manifest.contains("<version>0.0.0</version>"));
    }

    #[test]
    fn npm_package_names_preserve_namespace_identity() {
        assert_eq!(npm_name("alpha_1"), "kio-alpha_1");
        assert_eq!(npm_name("Alpha"), "kio-x-416c706861");
        assert_eq!(npm_name("_alpha"), "kio-x-5f616c706861");
        assert_ne!(npm_name("Alpha"), npm_name("alpha"));
        assert_eq!(npm_name("fs"), "kio-fs");
    }
}
