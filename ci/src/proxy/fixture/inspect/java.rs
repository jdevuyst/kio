use super::{captures, matches, read_text, require};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const CLASSFILE_BUDGET: usize = 255;
const CALLBACK_PREFIX: &str = "Shapes$Callbacks$";

pub(super) fn bounded_callbacks(
    shapes: &str,
    host: &str,
    package: &str,
    source: &str,
    client: &str,
    namespace: &str,
) -> Result<(), String> {
    let shapes = read_text(shapes)?;
    let host = read_text(host)?;
    let package = read_text(package)?;
    let source = read_text(source)?;
    require(
        matches(r"public record Product<L, R>\(L left, R right\)", &shapes)?,
        "missing canonical Product record",
    )?;
    require(
        matches(r"public sealed interface Sum<L, R>", &shapes)?,
        "missing canonical Sum interface",
    )?;

    let identity = stage(&host, "short_")?;
    let long_identity = stage(
        &host,
        "applyPolymorphicIdentityWithADeliberatelyLongPublicName",
    )?;
    require(
        identity == long_identity,
        "equivalent public uses must share an interface",
    )?;
    require(
        shapes
            .matches(&format!("public interface {identity} {{"))
            .count()
            == 1,
        "expected one interface for both public uses",
    )?;
    let threaded = captures(
        r"\b(Shapes\.Callbacks\.\w+) passStage\(\1 value\)",
        &package,
    )?
    .ok_or("the exported parameter and result must share an interface")?;
    let threaded_leaf = threaded[1].strip_prefix("Shapes.Callbacks.").unwrap();
    require(
        BTreeSet::from([identity, threaded_leaf]) == BTreeSet::from(["Callback", "Callback_"]),
        "expected distinct Callback and Callback_ interface names",
    )?;
    for width in [8, 30, 128] {
        let expected = format!("Dependent{width}Value");
        let name = stage(&host, &format!("dependent{width}"))?;
        require(
            name == expected,
            format!("expected interface {expected}, found {name}"),
        )?;
    }

    let overlong = captures(
        r"(?m)^host fn (verify_the_complete_native_[a-z_]+)\b",
        &source,
    )?
    .ok_or("missing overlong host declaration")?;
    let mut source_name = String::new();
    for word in overlong[1].split('_') {
        let first = word
            .get(..1)
            .ok_or("empty word in overlong host declaration")?;
        source_name.push_str(&first.to_ascii_uppercase());
        source_name.push_str(&word[1..]);
    }
    let method = source_name[..1].to_ascii_lowercase() + &source_name[1..];
    let preferred = source_name + "Value";
    let leaf_budget = CLASSFILE_BUDGET - CALLBACK_PREFIX.len() - ".class".len();
    require(
        preferred.len() > leaf_budget,
        "expected a callback name exceeding the classfile budget",
    )?;
    let shortened = &preferred[..leaf_budget];
    require(
        stage(&host, &method)? == shortened,
        format!("expected bounded callback name {shortened}"),
    )?;

    let source = format!(
        "class ShapeHost {{\n  \
         {namespace}.Shapes.Callbacks.Callback first;\n  \
         {namespace}.Shapes.Callbacks.Callback_ second;\n  \
         {namespace}.Shapes.Callbacks.Dependent8Value eight;\n  \
         {namespace}.Shapes.Callbacks.Dependent30Value thirty;\n  \
         {namespace}.Shapes.Callbacks.Dependent128Value large;\n  \
         {namespace}.Shapes.Callbacks.{shortened} limited;\n\
         }}\n"
    );
    fs::write(client, source).map_err(|error| format!("{client}: {error}"))
}

fn stage<'a>(host: &'a str, method: &str) -> Result<&'a str, String> {
    captures(
        &format!(
            r"\b{}\(Shapes\.Callbacks\.(\w+) value\)",
            fancy_regex::escape(method)
        ),
        host,
    )?
    .and_then(|matched| matched.get(1))
    .map(|name| name.as_str())
    .ok_or_else(|| format!("{method}: missing callback parameter type"))
}

pub(super) fn classfile_budget(classes: &str) -> Result<(), String> {
    let mut reached = false;
    for file in classfiles(Path::new(classes))? {
        let name = classfile_name(&file)?;
        check_budget(name)?;
        reached |= name.starts_with(CALLBACK_PREFIX) && name.len() == CLASSFILE_BUDGET;
    }
    require(
        reached,
        "the shortened authored callback must reach the native filename budget",
    )
}

pub(super) fn classfile_identities(classes: &str) -> Result<(), String> {
    let root = Path::new(classes);
    let files = classfiles(root)?;
    let mut physical = BTreeMap::new();
    let mut actual = BTreeSet::new();
    for file in &files {
        let relative = file
            .strip_prefix(root)
            .expect("classfile traversal stays under its root");
        let relative = relative
            .to_str()
            .ok_or_else(|| format!("invalid classfile path {}", relative.display()))?;
        require(
            relative.is_ascii(),
            format!("classfile path must use ASCII names for this fixture: {relative}"),
        )?;
        if let Some(other) = physical.insert(relative.to_ascii_lowercase(), relative) {
            return Err(format!(
                "classfile paths collide after case folding: {other}, {relative}"
            ));
        }
        let name = classfile_name(file)?;
        if name.starts_with("Shapes$") || name.starts_with("PortableNames$") {
            check_budget(name)?;
        }
        actual.insert(name);
    }

    let long = "A".repeat(80);
    for expected in [
        "Shapes$Api$Types_.class",
        "Shapes$Api$Types$Token.class",
        "Shapes$Api$FooBar__.class",
        "Shapes$Api$Foobar___.class",
        "Shapes$Api$FooBar$Token.class",
        "Shapes$Api$Foobar_$Token.class",
        "Shapes$Api$KiomoduleTypes.class",
        "Shapes$Api$KiotypeShapes.class",
        "Shapes$Api$KionominalHost.class",
        "PortableNames$Api$FooBar.class",
        "PortableNames$Api$Foobar_.class",
        &format!("PortableNames${long}.class"),
        &format!("Shapes${long}$Token.class"),
    ] {
        require(
            actual.contains(expected),
            format!("missing public classfile {expected}"),
        )?;
    }
    Ok(())
}

fn classfiles(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in
            fs::read_dir(&directory).map_err(|error| format!("{}: {error}", directory.display()))?
        {
            let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if file_type.is_dir() {
                directories.push(path);
            } else if path.extension() == Some(OsStr::new("class")) {
                files.push(path);
            }
        }
    }
    require(!files.is_empty(), "native compiler produced no classfiles")?;
    files.sort();
    Ok(files)
}

fn classfile_name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| format!("invalid classfile name {}", path.display()))
}

fn check_budget(name: &str) -> Result<(), String> {
    require(
        name.is_ascii() && name.len() <= CLASSFILE_BUDGET,
        format!("classfile {name} must fit within {CLASSFILE_BUDGET} ASCII bytes"),
    )
}
