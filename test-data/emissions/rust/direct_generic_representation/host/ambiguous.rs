use identity::shapes::Product;

#[cfg(input)]
fn ambiguous<H: identity::host::IdentityHost>(pkg: &identity::Identity<H>) -> Product<i32, i32> {
    pkg.api.relay(Product { _0: 1, _1: 2 })
}

#[cfg(output)]
fn ambiguous<H: identity::host::IdentityHost>(pkg: &identity::Identity<H>) -> Product<i32, i32> {
    pkg.api.load_any()
}
