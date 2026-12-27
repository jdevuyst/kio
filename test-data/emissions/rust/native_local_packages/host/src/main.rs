#[derive(Clone)]
struct First;

#[derive(Clone)]
struct Second;

impl probe::host::api::Host for First {
    fn touch(&self) {
        println!("first");
    }
}

impl replica::host::api::Host for Second {
    fn touch(&self) {
        println!("second");
    }
}

fn main() {
    let a = probe::create(First);
    let b = replica::create(Second);
    a.api.run();
    b.api.run();
    a.api.run();
}
