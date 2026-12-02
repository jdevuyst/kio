#[derive(Clone)]
struct Host;



fn main() {
    let package =
        build_rust_module_alias_scope_collision::create(
            Host,
        );
    let a = &package.build_rust_module_alias_scope_collision.a.main;
    a.consume(a.make());

    let b = &package.build_rust_module_alias_scope_collision.b.main;
    b.consume(b.make());
}
