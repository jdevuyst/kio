// The comparison observes full keys before name compression. Use a reversible
// spelling here. The emission cases use the real digest and public interface.
use super::{FacadeBinderId, QualifiedTypeName, ValueCapture, ValuePlan, ValueUse, ValueUseId};
use std::collections::BTreeMap;

mod blake3 {
    pub struct Key<'a>(&'a [u8]);

    pub fn hash(bytes: &[u8]) -> Key<'_> {
        Key(bytes)
    }

    impl Key<'_> {
        pub fn to_hex(&self) -> String {
            self.0.iter().map(|b| format!("{b:02x}")).collect()
        }
    }
}

impl super::Kind {
    fn arity(&self) -> usize {
        match self {
            Self::Star => 0,
            Self::Arrow(_, rest) => 1 + rest.arity(),
        }
    }
}

struct Builder<'a> {
    plan: &'a ValuePlan,
    families: BTreeMap<String, Family>,
}

impl Builder<'_> {
    // The input language has one ordinary ternary constructor.
    fn nominal(&mut self, _: &QualifiedTypeName, args: &[ValueUseId]) -> Marker {
        let head = Marker::Named("Triple".into(), vec![Marker::Host], Kind::Kio(3));
        Marker::applied(head, args.iter().map(|&arg| self.marker(arg)).collect())
    }

    fn capture(&mut self, field: &ValueCapture) -> Marker {
        match field {
            ValueCapture::Use(id) => self.marker(*id),
            ValueCapture::ApplicationPrefix { constructor, args } => {
                let head = self.marker(*constructor);
                Marker::applied(head, args.iter().map(|&arg| self.marker(arg)).collect())
            }
        }
    }
}

fn render(marker: &Marker) -> String {
    marker.render("crate", &mut |node| match node {
        Marker::Variable(id, _) => Some(format!("T{}", id.index())),
        Marker::Host => Some("H".into()),
        _ => None,
    })
}

// Compute the unfactored result from the input arena. A child stage can
// supply its name once its own result has been checked.
fn concrete(node: &ValueUse, values: &[String]) -> String {
    let at = |id: &ValueUseId| values[id.index()].as_str();
    let pair = |name, a, b| format!("crate::shapes::{name}<{}, {}>", at(a), at(b));
    match node {
        ValueUse::Unit => "crate::shapes::KioUnit".into(),
        ValueUse::Bottom => "crate::shapes::KioBottom".into(),
        ValueUse::Bound(id) => format!("T{}", id.index()),
        ValueUse::Nominal(_) => "Triple<H>".into(),
        ValueUse::Apply { constructor, args } => {
            let [x, y, z] = args.as_slice() else {
                unreachable!()
            };
            let first = pair("KioBind3", constructor, x);
            let second = format!("crate::shapes::KioBind2<{first}, {}>", at(y));
            format!(
                "<{second} as crate::shapes::KioTypeConstructor1>::Apply<{}>",
                at(z)
            )
        }
        ValueUse::Product { left, right } => pair("KioProduct", left, right),
        ValueUse::Sum { left, right } => pair("KioSum", left, right),
        ValueUse::Function { domain, result, .. } => pair("KioFn1", domain, result),
        ValueUse::Forall { .. } => unreachable!(),
    }
}

#[derive(Default)]
pub(super) struct Identities {
    to_rust: BTreeMap<String, String>,
    to_lean: BTreeMap<String, String>,
    single: usize,
    nested: usize,
}

impl Identities {
    pub(super) fn compare(
        &mut self,
        plan: &ValuePlan,
        fields: &[ValueCapture],
        input: &str,
        key: &str,
    ) {
        let mut builder = Builder {
            plan,
            families: BTreeMap::new(),
        };
        let mut stages = 0;
        let mut values = Vec::new();
        for (index, node) in plan.uses.iter().enumerate() {
            let ValueUse::Forall { binder, result } = node else {
                values.push(concrete(node, &values));
                continue;
            };
            stages += 1;
            let marker = builder.marker(ValueUseId(index));
            let Marker::Named(wrapper, params, Kind::Kio(0)) = &marker else {
                panic!("{input}")
            };
            let arity = plan.binders[binder.index()].kind.arity();
            assert_eq!(wrapper, &format!("crate::shapes::KioForall{arity}"));
            let [Marker::Named(path, args, Kind::Kio(0))] = params.as_slice() else {
                panic!("{input}")
            };
            let name = path.strip_prefix("crate::shapes::").unwrap();
            let family = &builder.families[name];
            assert_eq!(family.arity, arity);
            assert_eq!(
                family.parameters,
                args.iter().map(Marker::kind).collect::<Vec<_>>()
            );
            let mut restored = family
                .result
                .replace("KioSelected", &format!("T{}", binder.index()));
            for (i, arg) in args.iter().enumerate().rev() {
                assert!(!arg.mentions(*binder), "{input}");
                let slot = format!("KioCapture{i}");
                assert_eq!(restored.matches(&slot).count(), 1, "{input}");
                restored = restored.replace(&slot, &render(arg));
            }
            assert_eq!(restored, values[result.index()], "{input}");
            values.push(render(&marker));

            // Nested stages have already been packed inside out in Rust.
            // For a single stage the two representations must also agree
            // on where to cut the tree, and on equality of family keys.
            if stages == 1 && plan.root == ValueUseId(index) {
                self.single += 1;
                assert_eq!(fields.len(), args.len(), "{input}");
                for (field, arg) in fields.iter().zip(args) {
                    let expected = builder.capture(field);
                    assert_eq!(expected.kind(), arg.kind(), "{input}");
                    assert_eq!(render(&expected), render(arg), "{input}");
                }
                assert_eq!(
                    self.to_rust
                        .entry(key.into())
                        .or_insert_with(|| name.into()),
                    name,
                    "{input}"
                );
                assert_eq!(
                    self.to_lean
                        .entry(name.into())
                        .or_insert_with(|| key.into()),
                    key,
                    "{input}"
                );
            }
        }
        assert!(stages > 0);
        self.nested += usize::from(stages > 1);
    }

    pub(super) fn finish(self) {
        assert_eq!((self.single, self.nested), (13599, 804));
        println!(
            "Compared {} Rust family keys and reconstructed all nested results.",
            self.to_rust.len()
        );
    }
}
