//! A generated I32 program prints its observation after the control
//! trace. Compare the trace as bytes and the observation by normalization.
use super::super::source;
use kio_ci_scheduler::Work;
use std::{fs, path::Path};

pub(in crate::checks) fn arguments(dir: &Path) -> Result<Vec<String>, String> {
    let text =
        fs::read_to_string(dir.join("run.observe")).map_err(|e| format!("run.observe: {e}"))?;
    protocol(&text).map(|p| vec!["--protocol".into(), p.to_owned()])
}

fn protocol(text: &str) -> Result<&str, String> {
    let value = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    if value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        Ok(value)
    } else {
        Err("run.observe requires one runner protocol name".into())
    }
}

fn split(stdout: &mut Vec<u8>) -> Result<u32, String> {
    let content = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    let start = content
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let token = &content[start..];
    if token.is_empty()
        || token.len() > 7
        || token.len() > 1 && token[0] == b'0'
        || !token.iter().all(u8::is_ascii_digit)
    {
        return Err(format!(
            "invalid generated integer observation: {:?}",
            String::from_utf8_lossy(token)
        ));
    }
    let value = token.iter().fold(0u32, |n, b| n * 10 + u32::from(b - b'0'));
    if value > 1_000_000 {
        return Err(format!("generated observation {value} exceeds 1000000"));
    }
    stdout.truncate(start);
    Ok(value)
}

pub(in crate::checks) fn compare(
    work: &Work,
    compiler: &Path,
    dir: &Path,
    stdout: &mut Vec<u8>,
) -> Result<(), String> {
    let value = split(stdout)?;
    let module = dir.join("src/prog.kio");
    let mut bytes = fs::read(&module).map_err(|e| format!("src/prog.kio: {e}"))?;
    let original = bytes.len();
    bytes.extend_from_slice(
        format!("\nequiv kio_gen_runtime_observation {{ kio_gen_observed(); {value}[I32] }}\n")
            .as_bytes(),
    );
    // The private build may serve several tool versions. Each must
    // discharge its own observation against the original source.
    fs::write(&module, &bytes).map_err(|e| format!("recording observation: {e}"))?;
    let mut test = source::command(compiler, dir);
    test.arg("test");
    let result = work.compiler_output(test);
    fs::write(&module, &bytes[..original]).map_err(|e| format!("restoring src/prog.kio: {e}"))?;
    let output = result?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "kio test rejected observed {value} ({}): {}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retain_the_trace_and_consume_exactly_one_canonical_i32() {
        for (raw, expected, trace) in [
            ("0", 0, ""),
            ("1\n", 1, ""),
            ("x\ny\n1000000\n", 1_000_000, "x\ny\n"),
            ("7\n0", 0, "7\n"),
        ] {
            let mut bytes = raw.as_bytes().to_vec();
            assert_eq!(split(&mut bytes), Ok(expected));
            assert_eq!(bytes, trace.as_bytes());
        }
        for raw in [
            "",
            "\n",
            "00",
            "01",
            "1\n\n",
            "1000001",
            "4294967296",
            "+1",
            "-1",
            " 5",
            "1\r\n",
            "1x",
        ] {
            assert!(split(&mut raw.as_bytes().to_vec()).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn read_one_protocol_and_never_shell_code() {
        for end in ["", "\n", "\r\n"] {
            let text = format!("generated-core-main{end}");
            assert_eq!(protocol(&text), Ok("generated-core-main"));
        }
        for invalid in ["", "\n", "x\nfalse\n", "x\n\n", "x;true", "x y", "--help"] {
            assert!(protocol(invalid).is_err(), "{invalid:?}");
        }
    }
}
