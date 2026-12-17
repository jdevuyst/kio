include!("production.rs");

fn main() {
    use UfcsFlavor::*;
    let mut rows = std::io::stdin().lines().map(Result::unwrap);
    for flavor in [ReceiverFirst, ReceiverLast, ArgumentLast, ArgumentFirst] {
        for width in 0..=128usize {
            let line = rows.next().unwrap();
            let mut fields = line.split_whitespace();
            assert_eq!(fields.next(), Some(flavor.token()));
            assert_eq!(
                fields.next().unwrap().parse::<bool>().unwrap(),
                flavor.callee_on_right()
            );
            assert_eq!(fields.next().unwrap().parse::<usize>().unwrap(), width);
            let mut args: Vec<_> = (0..width).collect();
            flavor.insert_receiver(&mut args, width);
            assert!(
                args.into_iter()
                    .eq(fields.map(|f| f.parse::<usize>().unwrap()))
            );
        }
    }
    assert!(rows.next().is_none());
}
