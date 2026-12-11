include!("variance.rs");

fn name(value: Variance) -> &'static str {
    match value {
        Variance::Unused => "unused",
        Variance::Pos => "pos",
        Variance::Neg => "neg",
        Variance::Inv => "inv",
    }
}

fn main() {
    let values = [Variance::Unused, Variance::Pos, Variance::Neg, Variance::Inv];
    for a in values {
        println!("positive {} {}", name(a), a.is_strictly_positive());
        for b in values {
            println!("join {} {} {}", name(a), name(b), name(a.join(b)));
            println!("compose {} {} {}", name(a), name(b), name(a.compose(b)));
        }
    }
}
