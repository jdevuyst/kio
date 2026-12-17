use std::collections::BTreeSet;
use std::io;

// Supply a non-positional selector and two distinct simple nominal names.
// Neither requires escaping. Colons inside the opaque selector suffix
// must not change the path or nominal recovered from a claim.
struct Field {
    key: (),
    nominal: Option<Head>,
}
struct Head(&'static str);
impl Head {
    fn module_segments(&self) -> [&str; 1] {
        ["owner"]
    }
    fn name(&self) -> &str {
        self.0
    }
}
impl Field {
    fn preferred(&self) -> String {
        "key".into()
    }
}
fn encode_source_identity(name: &str) -> String {
    name.replace('/', "_s")
}
enum FacadeKind {
    Product,
}
struct FacadeShellId;
impl FacadeShellId {
    fn new(_: FacadeKind, _: Vec<()>) -> Self {
        Self
    }
    fn encode_public(self) -> String {
        "p:key".into()
    }
}
struct PublicNameClaim {
    id: String,
    scope: String,
    preferred: String,
    is_module: bool,
    is_source: bool,
    forbidden_keys: BTreeSet<String>,
}

include!("getter.rs");

fn main() {
    let mut input = io::stdin().lines().map(Result::unwrap);
    let mut claims = Vec::new();
    for i in 0..=1024 {
        for n in [i + 1, i + 2] {
            if n < 2 {
                continue;
            }
            let path = Location::at(i, n);
            let (requirements, ty, value) = path.render();
            let req = if requirements.is_empty() {
                "-".to_owned()
            } else {
                requirements.join(",")
            };
            assert_eq!(
                input.next().unwrap(),
                format!("path {i} {n} {ty} {value} {req}")
            );
            if i < 32 {
                for nominal in [None, Some(Head("A")), Some(Head("B"))] {
                    claims.push(Field { key: (), nominal }.claim(path).unwrap());
                }
            }
        }
    }
    for a in &claims {
        let mut row = String::from("pairs ");
        for b in &claims {
            row.push(if fields_can_overlap(a, b) { '1' } else { '0' });
        }
        assert_eq!(input.next().unwrap(), row, "receiver {}", a.id);
    }
    assert_eq!(claims.len(), 189);
    assert!(input.next().is_none());
}
