//! Compile each README example in a separate package. Other fenced
//! languages can contain literal Markdown, including apparent Kio fences.
pub(super) mod guides;
use super::{Verdict, artifact::Stage, hygiene::compiler::Snapshot, source};
use crate::exec::schedule_root;
use kio_ci_scheduler::Work;
use std::{fs, path::Path};

struct Example {
    line: usize,
    module: String,
    text: String,
}

fn declaration<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = line.trim_start_matches([' ', '\t']).strip_prefix(prefix)?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let name = rest.split_once(';')?.0.trim_matches([' ', '\t']);
    name.split('/')
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then_some(name)
}

fn examples(text: &str) -> Result<Vec<Example>, String> {
    let mut examples = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((i, raw)) = lines.next() {
        let fence = raw.trim_start_matches(' ');
        if raw.len() - fence.len() > 3 {
            continue;
        }
        let Some(mark @ ('~' | '`')) = fence.chars().next() else {
            continue;
        };
        let info = fence.trim_start_matches(mark);
        let width = fence.len() - info.len();
        if width < 3 {
            continue;
        }
        let kio = info.split_ascii_whitespace().next() == Some("kio");
        let line = i + 1;
        let mut body = String::new();
        let mut name = None;
        let mut closed = false;
        for (_, raw) in lines.by_ref() {
            let end = raw.trim_start_matches(' ');
            let markers = end.trim_end_matches([' ', '\t']);
            if raw.len() - end.len() <= 3
                && markers.len() >= width
                && markers.chars().all(|c| c == mark)
            {
                closed = true;
                break;
            }
            if kio {
                if let Some(found) = declaration(raw, "mod") {
                    name = Some(found);
                }
                body.push_str(raw);
                body.push('\n');
            }
        }
        if kio {
            if !closed {
                return Err(format!("README.md:{line}: unclosed Kio example"));
            }
            let name = name.ok_or_else(|| {
                format!("README.md:{line}: Kio example needs a complete module declaration")
            })?;
            examples.push(Example {
                line,
                module: name.to_owned(),
                text: body,
            });
        }
    }
    if examples.is_empty() {
        return Err("README.md: no Kio examples found".into());
    }
    Ok(examples)
}

fn check(work: &Work, tools: &Snapshot, dir: &Path, args: &[&str]) -> Result<(), String> {
    let mut cmd = source::command(&tools.kio, dir);
    cmd.args(args).env_remove("KIO_DEBUG_TYPED_CACHE_ROOT");
    let out = work.compiler_output(cmd)?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "kio {} failed ({})\n{}{}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

pub(super) fn readme(root: &Path, tools: &Snapshot) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let text = fs::read_to_string(root.join("README.md")).map_err(|e| format!("README.md: {e}"))?;
    let examples = examples(&text)?;
    for example in &examples {
        let stage = Stage::empty(tools.directory().join(format!("readme-{}", example.line)))?;
        let relative = format!("{}.kio", example.module);
        let file = stage.0.join(&relative);
        fs::create_dir_all(file.parent().expect("staged source"))
            .and_then(|_| fs::write(&file, &example.text))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        for args in [&["check", &relative][..], &["fmt", "--check", &relative]] {
            check(&work, tools, &stage.0, args)
                .map_err(|e| format!("README.md:{}: {e}", example.line))?;
        }
    }
    Ok(format!(
        "README examples checked and formatted: {}",
        examples.len()
    ))
}

pub(super) fn package(root: &Path, tools: &Snapshot) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let dir = root.join("docs");
    check(&work, tools, &dir, &["doc", "check"])?;
    check(&work, tools, &dir, &["doc", "fmt", "--check"])?;
    Ok("documentation package and example formatting".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences_track_language_delimiter_width_and_opening_line() {
        let parsed = examples("~~~~md\n~~~kio\n~~~\n~~~~\n    ~~~kio\n   ~~~~ kio options\nmod a/b_2 ; // ok\n~~~\n~~~~~ \t\n").unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].module, "a/b_2");
        assert_eq!(parsed[0].text, "mod a/b_2 ; // ok\n~~~\n");
        assert_eq!(parsed[0].line, 6);
        let parsed = examples("```kio\r\nmod example;\r\n```\r\n").unwrap();
        assert_eq!(parsed[0].text, "mod example;\n");
    }

    #[test]
    fn examples_cannot_escape_their_private_directory_or_pass_by_omission() {
        for invalid in [
            "",
            "~~~kio\nmod a;\n",
            "~~~kio\n~~~",
            "~~~kio-prime\nmod a;\n~~~",
        ] {
            assert!(examples(invalid).is_err());
        }
        for name in ["../x", "/x", "a//b", "a/..", "a\\b", "C:/x", "./x", "/"] {
            assert!(examples(&format!("~~~kio\nmod {name};\n~~~")).is_err());
        }
    }
}
