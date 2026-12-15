// The driver supplies the production enum definitions and method bodies.
mod ast {
    include!("flavor.rs");
}

mod editor {
    mod evidence {
        include!("evidence.rs");
        include!("packet.rs");
    }

    use super::ast::UfcsFlavor;
    use evidence::TypeEvidence::{self, *};

    pub fn compare(table: &str) {
        let a = Nominal(vec!["A".into()], vec![]);
        let product = Product(Box::new(Unit), Box::new(Bottom));
        let var = SchemeVariable("T".into());
        let shapes = [
            Unknown,
            Unit,
            Bottom,
            a.clone(),
            Nominal(vec!["B".into()], vec![]),
            product.clone(),
            Product(Box::new(a), Box::new(product.clone())),
            Function(Box::new(Unit), Box::new(Bottom)),
            Sum(Box::new(Unit), Box::new(Bottom)),
            Product(Box::new(var.clone()), Box::new(Bottom)),
            Nominal(vec!["A".into()], vec![Unit]),
            Nominal(vec!["A".into()], vec![var]),
            Forall(Box::new(Unit)),
        ];
        let callable = |ty| Function(Box::new(ty), Box::new(Unit));
        let mut candidates = vec![Unknown, Unit];
        candidates.extend(shapes.iter().cloned().map(callable));
        candidates.push(Forall(Box::new(callable(product))));
        let mut rows = table.lines();
        for (i, receiver) in shapes.iter().enumerate() {
            for (j, candidate) in candidates.iter().enumerate() {
                for first in [true, false] {
                    let flavor = if first {
                        UfcsFlavor::ReceiverFirst
                    } else {
                        UfcsFlavor::ReceiverLast
                    };
                    let groups = [
                        None,
                        Some(vec![]),
                        Some(vec![Unit]),
                        Some(vec![Unit, Bottom]),
                    ];
                    for (k, written) in groups.into_iter().enumerate() {
                        let packet = written.map(|mut args| {
                            flavor.insert_receiver(&mut args, receiver.clone());
                            TypeEvidence::packet(args.into_iter())
                        });
                        let answer = candidate.accepts_receiver(receiver, flavor, packet.as_ref());
                        let actual = format!("{i} {j} {first} {k} {answer}");
                        assert_eq!(
                            rows.next(),
                            Some(actual.as_str()),
                            "receiver {receiver:?}, candidate {candidate:?}"
                        );
                    }
                }
            }
        }
        assert!(rows.next().is_none());
    }
}

fn main() {
    editor::compare(&std::fs::read_to_string(std::env::args_os().nth(1).unwrap()).unwrap());
}
