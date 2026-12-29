pub const TOOLS: &str = r#"mod tools;
import __comptime__;

pure fn expand(ct: __Comptime__, _source: __Type__, value: __Checked_term__) -> __Checked_term__ {
  __macro_error_at__(ct, value, __"type mismatch: expected `.`, found `Source`"__(ct))
}

pub macro keep : [S] S -> S { impl expand }
"#;

pub const APP: &str = "mod app;\nimport tools { macro keep as copy }\npub host type Source;\npub host fn sample() -> Source;\n";

pub const CALL: &str = "copy(sample())";
pub const REPORT: &str =
    "`copy` (macro `tools.keep`) reports “type mismatch: expected `.`, found `Source`”";
