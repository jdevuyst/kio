//! Derive the escape table and separator from the production traversal.
use super::{Expect, LIB, Subject};
use crate::{Result, once, unique};

struct Encoding<'a> {
    first: (u8, &'a str),
    second: (u8, &'a str),
    separator: &'a str,
}

fn extract(source: &str) -> Result<Encoding<'_>> {
    let table = unique(
        source,
        r#"(?m)^pub\(crate\) fn encode_source_identity\(source: &str\) -> String \{\s*let mut encoded = String::with_capacity\(source\.len\(\)\);\s*for byte in source\.bytes\(\) \{\s*match byte \{\s*b'([_/])' => encoded\.push_str\("([a-z_]+)"\),\s*b'([_/])' => encoded\.push_str\("([a-z_]+)"\),\s*_ => encoded\.push\(char::from\(byte\)\),\s*\}\s*\}\s*encoded\s*\}"#,
    )?;
    unique(
        source,
        r#"(?m)^pub\(crate\) fn encode_host_identity\(source: &str\) -> String \{\s*encode_source_identity\(\s*&source\s*\.split\('/'\)\s*\.map\(host_name_core\)\s*\.collect::<Vec<_>>\(\)\s*\.join\("/"\),\s*\)\s*\}"#,
    )?;
    let join = unique(
        source,
        r#"(?m)^pub\(crate\) fn readable_public_identity<'a>\(\s*components: impl IntoIterator<Item = &'a str>,\s*\) -> String \{\s*components\s*\.into_iter\(\)\s*\.map\(encode_host_identity\)\s*\.collect::<Vec<_>>\(\)\s*\.join\("([a-z_]+)"\)\s*\}"#,
    )?;
    let entry = |i| {
        (
            table.get(i).unwrap().as_str().as_bytes()[0],
            table.get(i + 1).unwrap().as_str(),
        )
    };
    let first = entry(1);
    let second = entry(3);
    if first.0 == second.0 {
        return Err("expected two distinct source byte cases".into());
    }
    Ok(Encoding {
        first,
        second,
        separator: join.get(1).unwrap().as_str(),
    })
}

fn points(s: &str) -> String {
    let values: Vec<_> = s.bytes().map(|byte| byte.to_string()).collect();
    format!("seq![{}]", values.join(", "))
}

fn project(source: &str, template: &str) -> Result<String> {
    let encoding = extract(source)?;
    Ok(template
        .replace("FIRST_BYTE", &encoding.first.0.to_string())
        .replace("FIRST_ESCAPE", &points(encoding.first.1))
        .replace("SECOND_BYTE", &encoding.second.0.to_string())
        .replace("SECOND_ESCAPE", &points(encoding.second.1))
        .replace("SEPARATOR", &points(encoding.separator)))
}

pub(super) fn check(subject: &Subject) -> Result {
    let source = subject.source("backends/public_names.rs")?;
    let template = subject.template("identity.rs.in")?;
    let Encoding {
        first: (_, first),
        second: (_, second),
        separator,
    } = extract(&source)?;
    for (old, new) in [
        ("source.bytes()", "source.bytes().skip(1)"),
        (".map(host_name_core)", ".map(str::to_string)"),
        (".map(encode_host_identity)", ".map(host_name_core)"),
    ] {
        if extract(&source.replace(old, new)).is_ok() {
            return Err(format!("unchecked change to identity traversal: {new}").into());
        }
    }

    subject.verify(
        "identity",
        &project(&source, &template)?,
        LIB,
        Expect::Verified(3),
    )?;
    for (name, old, new) in [
        (
            "same_escape",
            format!("encoded.push_str(\"{second}\")"),
            format!("encoded.push_str(\"{first}\")"),
        ),
        (
            "same_separator",
            format!(".join(\"{separator}\")"),
            format!(".join(\"{first}\")"),
        ),
    ] {
        let text = once(&source, &old, &new)?;
        subject.verify(
            name,
            &project(&text, &template)?,
            LIB,
            Expect::Rejected(&["assertion failed", "assert(x == y)"]),
        )?;
    }
    Ok(())
}
