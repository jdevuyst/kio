//! Borrow real declaration, payload and member identities from a tiny
//! package. Each module has one newtype, so declaration iteration is direct.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead};

pub trait Phase {}
impl Phase for usize {}
type Type<P> = P;
type ModulePath = Vec<String>;
struct TypeMember<P> {
    vis: Visibility,
    id: P,
}
struct Newtype<P> {
    name: String,
    vis: Visibility,
    constructor: TypeMember<P>,
    projector: TypeMember<P>,
    payload: Type<P>,
}
struct Module<P> {
    items: Vec<Newtype<P>>,
}
struct Entry<P> {
    module: Module<P>,
}
pub struct Package<P> {
    modules: BTreeMap<String, Entry<P>>,
    package: PackageEntry,
}
struct PackageEntry {
    package_file: PackageFile,
}
struct PackageFile {
    bridge: Option<Bridge>,
}
struct Bridge {
    globs: Vec<Glob>,
}
struct Glob {
    segments: Vec<ast::BridgeGlobSegment>,
}
mod ast {
    #[derive(Clone)]
    pub enum BridgeGlobSegment {
        Literal(String),
        Star,
        DoubleStar,
    }
}
impl<P> Package<P> {
    fn package_file(&self) -> Option<&PackageEntry> {
        Some(&self.package)
    }
    fn module(&self, path: &str) -> Option<&Entry<P>> {
        self.modules.get(path)
    }
}
fn for_each_item_declaration<'a, P>(item: &'a Newtype<P>, visit: impl FnOnce(&'a Newtype<P>)) {
    visit(item)
}
impl<P> Newtype<P> {
    fn newtype(&self) -> Option<&Self> {
        Some(self)
    }
}
type PublicNewtypeHostSurfaces<'a, P> =
    BTreeMap<(String, String), IndexedNewtypeHostSurface<'a, P>>;
include!("surface.rs");

fn vis(raw: &str) -> Visibility {
    match raw {
        "public" => Visibility::Public,
        "scoped" => Visibility::PublicIn(vec!["lib".into()]),
        "private" => Visibility::Private,
        _ => panic!("visibility"),
    }
}
fn entry(id: usize, outer: &str, c: &str, p: &str) -> Entry<usize> {
    let item = Newtype {
        name: "T".into(),
        vis: vis(outer),
        constructor: TypeMember {
            vis: vis(c),
            id: id + 1,
        },
        projector: TypeMember {
            vis: vis(p),
            id: id + 2,
        },
        payload: id,
    };
    Entry {
        module: Module { items: vec![item] },
    }
}

fn main() {
    use NewtypeHostSurface::*;
    use ast::BridgeGlobSegment::*;
    let mut rows = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let [b, o, c, p, t, ctor, proj, contents] = fields[..] else {
            panic!("{line}")
        };
        for suffix in [vec![Star], vec![DoubleStar], vec![Literal("left".into())]] {
            let mut globs = vec![Glob {
                segments: vec![Literal("lib".into()), Literal("right".into())],
            }];
            if b == "true" {
                globs.push(Glob {
                    segments: [vec![Literal("lib".into())], suffix].concat(),
                });
            }
            let mut pkg = Package {
                modules: BTreeMap::from([("lib/left".into(), entry(10, o, c, p))]),
                package: PackageEntry {
                    package_file: PackageFile {
                        bridge: Some(Bridge { globs }),
                    },
                },
            };
            for growth in [false, true] {
                if growth {
                    pkg.modules
                        .insert("lib/right".into(), entry(20, "public", "public", "public"));
                }
                let surfaces = public_newtype_host_surfaces(&pkg);
                let target = surfaces.get(&("lib/left".into(), "T".into()));
                assert_eq!(target.is_some(), t == "true", "{line}");
                assert_eq!(
                    surfaces.len(),
                    usize::from(growth) + usize::from(t == "true")
                );
                if growth {
                    assert_eq!(
                        surfaces[&("lib/right".into(), "T".into())]
                            .declaration
                            .payload,
                        20
                    );
                }
                if let Some(found) = target {
                    let decl = &pkg.modules["lib/left"].module.items[0];
                    assert!(std::ptr::eq(decl, found.declaration));
                    let (make, get) = match &found.surface {
                        Opaque => (None, None),
                        Constructor { constructor, .. } => (Some(*constructor), None),
                        Projector { projector, .. } => (None, Some(*projector)),
                        Both {
                            constructor,
                            projector,
                            ..
                        } => (Some(*constructor), Some(*projector)),
                    };
                    assert_eq!(make.map(|m| m.id), (ctor == "true").then_some(11));
                    assert_eq!(get.map(|m| m.id), (proj == "true").then_some(12));
                    assert_eq!(
                        found.surface.payload().copied(),
                        (contents == "true").then_some(10)
                    );
                }
            }
        }
        rows += 1;
    }
    assert_eq!(rows, 54);
}
