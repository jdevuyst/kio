//! Cache the successful javac output. A hit restores the classes beside the
//! staged sources, so the JVM sees the same directory class path on every run.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::build_cache::{
    ArtifactRequest, BuildCache, CompilerAdapter, InputField, ProduceCtx, id_segment,
};
use crate::compiler_admission::{CompilerAdmission, NativeCompileInput};
use crate::compiler_observer::CompilerObserver;
use crate::runner_cache_env::RunnerCacheConfig;

pub(super) const SERIAL_GC: &[&str] = &["-J-XX:+UseSerialGC"];

pub struct JavaCompiler {
    vm_args: &'static [&'static str],
    admission: CompilerAdmission,
    observer: CompilerObserver,
    cache: Option<(PathBuf, Option<u64>)>,
}

impl JavaCompiler {
    pub fn new(admission: CompilerAdmission, observer: CompilerObserver) -> Result<Self, String> {
        let mut result = Self::direct(admission, observer);
        if env::var_os("KIO_TEST_RUNNER_JAVAC_SERIAL_GC").as_deref() == Some("1".as_ref()) {
            result.vm_args = SERIAL_GC;
        }
        if env::var_os("KIO_TEST_RUNNER_BUILD_CACHE_DIR").is_some()
            && let RunnerCacheConfig::Persistent {
                cache_dir,
                max_bytes,
                ..
            } = RunnerCacheConfig::from_env()?
        {
            result.cache = Some((
                std::path::absolute(cache_dir).map_err(|e| e.to_string())?,
                max_bytes,
            ));
        }
        Ok(result)
    }

    pub fn direct(admission: CompilerAdmission, observer: CompilerObserver) -> Self {
        Self {
            admission,
            observer,
            cache: None,
            vm_args: &[],
        }
    }

    pub fn prepare_classes(
        &self,
        dir: &Path,
        files: &[PathBuf],
        input: NativeCompileInput,
    ) -> Result<(), String> {
        let direct = || {
            crate::compile_classes(
                dir,
                files,
                &self.observer,
                &self.admission,
                input,
                self.vm_args,
            )
        };
        let Some((root, size)) = &self.cache else {
            return direct();
        };
        let Some(jdk) = Jdk::for_cache() else {
            return direct();
        };
        if files.iter().any(|path| path.to_str().is_none()) {
            return direct();
        }
        let cache = BuildCache::open(root.clone(), None, *size, self.admission.clone())
            .map_err(|e| e.to_string())?;
        let mut sources = Vec::with_capacity(files.len());
        for name in files {
            let bytes =
                fs::read(dir.join(name)).map_err(|e| format!("reading {}: {e}", name.display()))?;
            sources.push((name.clone(), bytes));
        }
        let artifact = JavaClasses {
            dir,
            files,
            sources,
            input,
            observer: &self.observer,
            jdk: &jdk,
            vm_args: self.vm_args,
        };
        let archive = cache.resolve(&artifact).map_err(|e| e.to_string())?;
        // A miss has already compiled Driver in this invocation's fresh source tree.
        if !dir.join("Driver.class").is_file() {
            let mut extract = Command::new(&jdk.jar);
            extract
                .current_dir(dir)
                .args(["--extract", "--file"])
                .arg(&archive);
            run_jar(&mut extract)?;
        }
        Ok(())
    }
}

struct Jdk {
    jar: PathBuf,
    identity: String,
    locale: Vec<(String, String)>,
}

impl Jdk {
    fn for_cache() -> Option<Self> {
        // These can name external class files, annotation processors, argument
        // files, JVM agents or compiler plugins with independent mutable inputs.
        if [
            "CLASSPATH",
            "JDK_JAVAC_OPTIONS",
            "JDK_JAR_OPTIONS",
            "JDK_JAVA_OPTIONS",
            "JAVA_TOOL_OPTIONS",
            "_JAVA_OPTIONS",
            "IBM_JAVA_OPTIONS",
            "OPENJ9_JAVA_OPTIONS",
        ]
        .iter()
        .any(|key| env::var_os(key).is_some_and(|v| !v.is_empty()))
        {
            return None;
        }
        let mut locale = Vec::new();
        for name in ["LANG", "LC_ALL", "LC_CTYPE"] {
            let value = env::var_os(name).unwrap_or_default().into_string().ok()?;
            locale.push((name.to_owned(), value));
        }
        let javac = format!("javac{}", env::consts::EXE_SUFFIX);
        let kit_javac = env::split_paths(&env::var_os("PATH")?)
            .map(|p| p.join(&javac))
            .find(|p| p.is_relative() || p.is_file())?;
        // A relative PATH is resolved against the compiler's private working
        // directory. Leave that search to the launcher.
        if kit_javac.is_relative() {
            return None;
        }
        Self::from_installation(&kit_javac, Path::new(&env::var_os("JAVA_HOME")?), locale)
    }

    fn from_installation(
        selected_javac: &Path,
        java_home: &Path,
        locale: Vec<(String, String)>,
    ) -> Option<Self> {
        if !java_home.is_absolute() {
            return None;
        }
        let home = java_home.canonicalize().ok()?;
        let selected = selected_javac.canonicalize().ok()?;
        let bin = selected.parent()?;
        let kit = bin.parent()?;
        // JAVA_HOME can name the outer JDK bundle on macOS.
        if kit != home && !(cfg!(target_os = "macos") && kit == home.join("Contents/Home")) {
            return None;
        }
        let launcher = |name| bin.join(format!("{name}{}", env::consts::EXE_SUFFIX));
        if bin.file_name()? != "bin" || selected != launcher("javac") {
            return None;
        }
        let jar = launcher("jar");
        let mut h = blake3::Hasher::new();
        // Trust the named JDK installation's native tools. A script can
        // depend on argument files or classes outside that installation.
        for path in [selected.clone(), jar.clone(), launcher("java")] {
            if path.canonicalize().ok()? != path {
                return None;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if path.metadata().ok()?.permissions().mode() & 0o111 == 0 {
                    return None;
                }
            }
            let bytes = fs::read(path).ok()?;
            if !native_launcher(env::consts::OS, &bytes) {
                return None;
            }
            h.update(&(bytes.len() as u64).to_le_bytes());
            h.update(&bytes);
        }
        // The module image contains javac, the platform types, and jar.
        for path in [kit.join("release"), kit.join("lib/modules")] {
            let mut f = fs::File::open(path).ok()?;
            h.update(&f.metadata().ok()?.len().to_le_bytes());
            h.update_reader(&mut f).ok()?;
        }
        Some(Self {
            jar,
            locale,
            identity: h.finalize().to_hex().to_string(),
        })
    }
}

// These signatures distinguish native launchers from scripts in a trusted
// installation. The JDK distributor supplies the executable implementations.
fn native_launcher(os: &str, bytes: &[u8]) -> bool {
    match os {
        "linux" => bytes.starts_with(b"\x7fELF"),
        "macos" => matches!(
            bytes
                .get(..4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_be_bytes),
            // Thin and universal Mach-O, either byte order.
            Some(
                0xfeedface
                    | 0xfeedfacf
                    | 0xcefaedfe
                    | 0xcffaedfe
                    | 0xcafebabe
                    | 0xbebafeca
                    | 0xcafebabf
                    | 0xbfbafeca
            )
        ),
        "windows" if bytes.starts_with(b"MZ") => {
            let Some(offset) = bytes.get(0x3c..0x40).and_then(|b| b.try_into().ok()) else {
                return false;
            };
            bytes
                .get(u32::from_le_bytes(offset) as usize..)
                .is_some_and(|pe| pe.starts_with(b"PE\0\0"))
        }
        _ => false,
    }
}

struct JavaClasses<'a> {
    dir: &'a Path,
    files: &'a [PathBuf],
    sources: Vec<(PathBuf, Vec<u8>)>,
    input: NativeCompileInput,
    observer: &'a CompilerObserver,
    jdk: &'a Jdk,
    vm_args: &'a [&'a str],
}

impl CompilerAdapter for JavaClasses<'_> {
    type Error = String;

    fn request(&self) -> ArtifactRequest {
        let mut key_inputs = vec![
            InputField::Str(self.jdk.identity.clone()),
            InputField::KvPairs(self.jdk.locale.clone()),
            InputField::Files(self.sources.clone()),
        ];
        key_inputs.extend(
            self.vm_args
                .iter()
                .map(|s| InputField::Str((*s).to_owned())),
        );
        ArtifactRequest {
            kind: "java".into(),
            subroot_rel: PathBuf::from(format!("jdk-{}", id_segment(&self.jdk.identity))),
            namespace: "classes".into(),
            role: "jar".into(),
            key_inputs,
            hash_domain: Some(b"javac-class-files-v1\0".to_vec()),
            artifact_name: "classes.jar".into(),
            staged_name: None,
            executable: false,
            meta_json: format!(
                "{{\"jdk\":\"{}\",\"sources\":{}}}",
                self.jdk.identity,
                self.files.len()
            ),
        }
    }

    fn produce(&self, ctx: &ProduceCtx<'_>) -> Result<(), String> {
        debug_assert!(ctx.compiler_wrapper.is_none());
        crate::compile_classes(
            self.dir,
            self.files,
            self.observer,
            ctx.compiler_admission,
            self.input,
            self.vm_args,
        )?;
        let class_tree = ctx.out_dir.join("classes");
        stage_class_files(self.dir, self.files, &class_tree)
            .map_err(|e| format!("staging compiled Java classes: {e}"))?;
        let mut archive = Command::new(&self.jdk.jar);
        archive
            .current_dir(&class_tree)
            .args(["--create", "--no-compress", "--no-manifest", "--file"])
            .arg(ctx.out_dir.join("classes.jar"))
            .args(["-C", ".", "."]);
        run_jar(&mut archive)
    }
}

// Without -d, javac writes each top-level, nested, and anonymous class beside
// its source. Keep these paths exactly as javac placed them for JVM lookup.
fn stage_class_files(build: &Path, files: &[PathBuf], output: &Path) -> std::io::Result<()> {
    let dirs: std::collections::BTreeSet<_> = files.iter().filter_map(|p| p.parent()).collect();
    for dir in dirs {
        let dest = output.join(dir);
        fs::create_dir_all(&dest)?;
        for entry in fs::read_dir(build.join(dir))? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "class") && entry.file_type()?.is_file() {
                fs::copy(&path, dest.join(entry.file_name()))?;
            }
        }
    }
    Ok(())
}

fn run_jar(cmd: &mut Command) -> Result<(), String> {
    let output = cmd.output().map_err(|e| format!("spawning jar: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "jar failed: {}",
            crate::compiler_failure::describe(&output)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_jdk_launcher_formats_on_supported_platforms() {
        assert!(native_launcher("linux", b"\x7fELF"));
        for magic in [0xfeedface_u32, 0xfeedfacf, 0xcafebabe, 0xcafebabf] {
            assert!(native_launcher("macos", &magic.to_be_bytes()));
            assert!(native_launcher("macos", &magic.to_le_bytes()));
        }
        let mut pe = [0; 128];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&64_u32.to_le_bytes());
        assert!(!native_launcher("windows", &pe));
        pe[64..68].copy_from_slice(b"PE\0\0");
        assert!(native_launcher("windows", &pe));
        for os in ["linux", "macos", "windows"] {
            assert!(!native_launcher(os, b"#!/bin/sh\necho JDK"));
        }
    }

    #[test]
    fn cache_requires_the_selected_jdks_native_launchers() {
        use std::io::Read;
        let jdk = tempfile::tempdir().unwrap();
        let bin = jdk.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::create_dir(jdk.path().join("lib")).unwrap();
        fs::write(jdk.path().join("release"), b"JDK").unwrap();
        fs::write(jdk.path().join("lib/modules"), b"modules").unwrap();

        let exe = fs::File::open(env::current_exe().unwrap()).unwrap();
        #[cfg(unix)]
        let permissions = exe.metadata().unwrap().permissions();
        let mut header = Vec::new();
        exe.take(4096).read_to_end(&mut header).unwrap();
        let tool = |name| bin.join(format!("{name}{}", env::consts::EXE_SUFFIX));
        for name in ["java", "javac", "jar"] {
            let path = tool(name);
            fs::write(&path, &header).unwrap();
            #[cfg(unix)]
            fs::set_permissions(&path, permissions.clone()).unwrap();
        }
        let select = |home: &Path| Jdk::from_installation(&tool("javac"), home, Vec::new());
        let identity = select(jdk.path()).unwrap().identity;
        assert!(select(tempfile::tempdir().unwrap().path()).is_none());
        for name in ["javac", "jar", "java"] {
            let path = tool(name);
            fs::write(&path, b"#!/bin/sh\nexec javac @options \"$@\"").unwrap();
            assert!(select(jdk.path()).is_none(), "script launcher {name}");
            fs::write(&path, &header).unwrap();
        }
        header.push(1);
        fs::write(tool("jar"), header).unwrap();
        assert_ne!(select(jdk.path()).unwrap().identity, identity);
    }

    #[test]
    fn archive_contains_only_class_outputs_beside_the_compiled_sources() {
        let source = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let src = source.path();
        fs::create_dir_all(src.join("com/acme")).unwrap();
        fs::create_dir_all(src.join("unrelated")).unwrap();
        for name in [
            "Driver.java",
            "Driver.class",
            "com/acme/Host.java",
            "com/acme/Host.class",
            "com/acme/Host$Callback.class",
            "com/acme/resource.txt",
            "observer-marker",
            "unrelated/Other.class",
        ] {
            fs::write(src.join(name), name).unwrap();
        }
        stage_class_files(
            src,
            &[
                PathBuf::from("Driver.java"),
                PathBuf::from("com/acme/Host.java"),
            ],
            output.path(),
        )
        .unwrap();
        let mut root: Vec<_> = fs::read_dir(output.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        root.sort();
        assert_eq!(root, ["Driver.class", "com"]);
        let mut package: Vec<_> = fs::read_dir(output.path().join("com/acme"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        package.sort();
        assert_eq!(package, ["Host$Callback.class", "Host.class"]);
        assert_eq!(
            fs::read(output.path().join("com/acme/Host$Callback.class")).unwrap(),
            b"com/acme/Host$Callback.class"
        );
    }
}
