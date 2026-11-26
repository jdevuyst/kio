use labels::shapes::Product;

#[derive(Clone)]
struct Host;

fn main() {
    let pkg = labels::create_labels(Host);
    let Product { _0: (), _1: () } = pkg.api.keep(Product {
        _0: (),
        _1: (),
    });
    println!("a named parameter keeps its grouped value");
}
