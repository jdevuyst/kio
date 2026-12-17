//! Run the three extracted visibility predicates on Lean's path table.
use std::io::{self, BufRead};

#[derive(Clone)]
struct ModulePath {
    segments: Vec<u8>,
}

mod ast {
    #[derive(Clone)]
    pub(super) enum Visibility {
        Public,
        Private,
        PublicIn(super::ModulePath),
    }
}

include!("production.rs");

fn path(raw: &str) -> ModulePath {
    ModulePath {
        segments: raw.as_bytes().to_vec(),
    }
}

fn vis(raw: &str) -> ast::Visibility {
    use ast::Visibility::*;
    match raw {
        "*" => Public,
        "-" => Private,
        _ => PublicIn(path(raw)),
    }
}

fn render(v: ast::Visibility) -> String {
    use ast::Visibility::*;
    match v {
        Public => "*".into(),
        Private => "-".into(),
        PublicIn(p) => String::from_utf8(p.segments).unwrap(),
    }
}

fn main() {
    let mut count = 0;
    for raw in io::stdin().lock().lines() {
        let line = raw.unwrap();
        let [p, q, x, y, seen, both, covers]: [&str; 7] = line
            .split_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let (a, b) = (vis(x), vis(y));
        assert_eq!(
            is_visible(&a, &path(p)),
            seen.parse::<bool>().unwrap(),
            "{line}"
        );
        assert_eq!(render(intersect_visibility(&a, &b)), both, "{line}");
        assert_eq!(
            visibility_covers(&a, &path(p), &b, &path(q)),
            covers.parse::<bool>().unwrap(),
            "{line}"
        );
        count += 1;
    }
    assert_eq!(count, 3969);
}
