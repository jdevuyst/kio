use build_rust_module_alias_scope_collision as app;

#[derive(Clone)]
struct Host;

impl app::host::build_rust_module_alias_scope_collision::self_::Host for Host {
    fn crate_(&self) {}
    fn crate__(&self) {}
}

fn main() {
    let package = app::create(Host);
    let modules = &package.build_rust_module_alias_scope_collision;
    modules.self_.self_();
    modules.self_.self__();
    modules.self_.r#extern();
    modules.self__.super_();

    let a = &modules.a.main;
    a.consume(a.make());

    let b = &modules.b.main;
    b.consume(b.make());
}
