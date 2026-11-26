use rust_host_trait_surface::host::main::Host as RustHostTraitSurfaceHost;
use std::cell::RefCell;
use std::rc::Rc;

fn require_i32_role<T: Clone + PartialEq + 'static + From<i32>>() {}
fn require_string_role<T: Clone + PartialEq + 'static + From<String>>() {}

#[derive(Clone, Default)]
struct Host {
    seen: Rc<RefCell<Vec<String>>>,
}

impl RustHostTraitSurfaceHost for Host {
    type I32 = i32;
    type OwnedStr = String;
    type Str = String;

    fn print(&self, value: Self::Str) {
        self.seen.borrow_mut().push(format!("print:{value}"));
    }

    fn enqueue(&self, value: Self::OwnedStr) {
        self.seen.borrow_mut().push(format!("owned:{value}"));
    }

    fn id<T: rust_host_trait_surface::shapes::KioType>(
        &self,
        value: T::Facade,
    ) -> T::Facade {
        value
    }

    fn int_to_str(&self, value: Self::I32) -> Self::Str {
        value.to_string()
    }
}

fn main() {
    require_i32_role::<<Host as RustHostTraitSurfaceHost>::I32>();
    require_string_role::<<Host as RustHostTraitSurfaceHost>::Str>();
    require_string_role::<<Host as RustHostTraitSurfaceHost>::OwnedStr>();

    let host = Host::default();
    let seen = Rc::clone(&host.seen);
    let package = rust_host_trait_surface::create_rust_host_trait_surface(host);

    package.main.say_hello("hello".to_owned());
    package.main.enqueue_value("queued".to_owned());
    assert_eq!(
        package
            .main
            .identity(42_i32),
        42,
    );
    assert_eq!(package.main.render(7), "7");
    assert_eq!(
        seen.borrow().as_slice(),
        ["print:hello".to_owned(), "owned:queued".to_owned()],
    );
}
