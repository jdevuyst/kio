//! Read the emitted subset of ordinary quoted string tokens. Every scalar
//! must decode on its own without consuming the digit that follows it.
include!("encode.rs");

#[derive(Clone, Copy, Debug)]
enum Host {
    Go,
    Haskell,
    Java,
    Js,
    Python,
    Rust,
    Swift,
}

fn read_token(h: Host, text: &str) -> String {
    use Host::*;
    let quote = if matches!(h, Python) { '\'' } else { '"' };
    let mut chars = text
        .strip_prefix(quote)
        .unwrap()
        .strip_suffix(quote)
        .unwrap()
        .chars();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let forbidden = match h {
                Go => c == '\u{feff}' || c == '\0',
                Haskell => !(' '..='~').contains(&c),
                Rust => matches!(c as u32, 0x202a..=0x202e | 0x2066..=0x2069),
                Python => c == '\0',
                Swift | Java | Js => false,
            };
            assert!(
                !forbidden && c != quote && !matches!(c, '\n' | '\r'),
                "{h:?}: {c:?}"
            );
            result.push(c);
            continue;
        }
        let esc = chars.next().unwrap();
        result.push(match (h, esc) {
            (_, q) if q == quote || q == '\\' => q,
            (_, 't') => '\t',
            (_, 'r') => '\r',
            (_, 'n') => '\n',
            (Swift, '0') => '\0',
            (Js | Python, 'x') | (Java | Go, 'u') => {
                let width = if esc == 'u' { 4 } else { 2 };
                let value = (0..width).fold(0, |v, _| {
                    v * 16 + chars.next().unwrap().to_digit(16).unwrap()
                });
                char::from_u32(value).unwrap()
            }
            (Swift | Rust, 'u') => {
                assert_eq!(chars.next(), Some('{'));
                let (hex, rest) = chars.as_str().split_once('}').unwrap();
                assert!((1..=6).contains(&hex.len()));
                chars = rest.chars();
                char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap()
            }
            (Haskell, d) if d.is_ascii_digit() => {
                let (digits, rest) = chars
                    .as_str()
                    .split_once("\\&")
                    .expect("unterminated numeric escape");
                chars = rest.chars();
                let value = digits.chars().fold(d.to_digit(10).unwrap(), |v, c| {
                    v * 10 + c.to_digit(10).unwrap()
                });
                char::from_u32(value).unwrap()
            }
            _ => panic!("{h:?}: illegal escape {esc:?}"),
        });
    }
    result
}

fn check(input: &str) {
    use Host::*;
    let mut js = String::from("\"");
    push_js_escaped(input, &mut js);
    js.push('"');
    for (h, token) in [
        (Go, go_string_lit(input)),
        (Haskell, haskell_string_lit(input)),
        (Java, java_string_literal(input)),
        (Js, js),
        (Python, python_string_literal(input)),
        (Rust, rust_str_borrowed(input)),
        (Swift, swift_string_lit(input)),
    ] {
        assert_eq!(read_token(h, &token), input, "{h:?}");
    }
}

fn chunks(input: &str) {
    let java = java_chunked_string_builder(input)
        .lines()
        .filter_map(|s| s.strip_prefix("    out.append("))
        .map(|s| read_token(Host::Java, s.strip_suffix(");").unwrap()))
        .collect::<String>();
    let python = python_chunked_string_literal(input)
        .lines()
        .filter_map(|s| s.strip_prefix("    "))
        .map(|s| read_token(Host::Python, s))
        .collect::<String>();
    assert_eq!(java, input);
    assert_eq!(python, input);
}

fn main() {
    check("");
    let mut count = 0;
    let mut input = String::new();
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        input.push(c);
        input.push('7');
        count += 1;
        if count % 1024 == 0 {
            check(&input);
            input.clear();
        }
    }
    assert_eq!(count, 1_112_064);
    assert!(input.is_empty());
    // A supplementary scalar and a literal escape spelling straddle cuts.
    for width in [1000, 4000] {
        for offset in 0..12 {
            chunks(&format!("{}😀\\u000a\\\"'\\\n", "a".repeat(width - offset)));
        }
    }
    println!("Seven renderers across eight hosts round-trip all {count} scalar values");
}
