use ffi_rust_exact_host_bindings::host::FfiRustExactHostBindingsHost;
use std::cell::RefCell;
use std::rc::Rc;

fn require_exact_host_contract<H: FfiRustExactHostBindingsHost>() {
    fn require_i32_role<T: Clone + PartialEq + 'static + From<i32>>() {}
    fn require_string_role<T: Clone + PartialEq + 'static + From<String>>() {}
    fn require_bool_role<T: Clone + PartialEq + 'static + From<bool>>() {}
    fn require_plain<T: Clone + PartialEq + 'static>() {}

    require_i32_role::<<H as ffi_rust_exact_host_bindings::host::left::Host>::Shared>();
    require_i32_role::<<H as ffi_rust_exact_host_bindings::host::right::Host>::Shared>();
    require_string_role::<<H as ffi_rust_exact_host_bindings::host::main::Host>::Text>();
    require_string_role::<<H as ffi_rust_exact_host_bindings::host::main::Host>::OwnedText>();
    require_plain::<<H as ffi_rust_exact_host_bindings::host::main::Host>::Token>();
    require_bool_role::<<H as ffi_rust_exact_host_bindings::host::main::Host>::Unused>();
}

#[derive(Clone, Debug, PartialEq)]
struct RightShared(i64);

impl From<i32> for RightShared {
    fn from(value: i32) -> Self {
        Self(i64::from(value))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Text(String);

impl From<String> for Text {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct OwnedText(String);

impl From<String> for OwnedText {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Token(u8);

#[derive(Clone, Debug)]
struct Unused(bool, u8);

impl PartialEq for Unused {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl From<bool> for Unused {
    fn from(value: bool) -> Self {
        Self(value, 0)
    }
}

#[derive(Clone, Default)]
struct ExactHost {
    calls: Rc<RefCell<Vec<&'static str>>>,
}

fn assert_text_callback_alias(
    _: &ffi_rust_exact_host_bindings::ffi::exp::main::apply_text::Step<ExactHost>,
) {
}

impl ffi_rust_exact_host_bindings::host::left::Host for ExactHost {
    type Shared = i64;
}
impl ffi_rust_exact_host_bindings::host::right::Host for ExactHost {
    type Shared = RightShared;
}
impl ffi_rust_exact_host_bindings::host::a::Host for ExactHost {
    fn _c(&self) {
        self.calls.borrow_mut().push("a._c");
    }
}
impl ffi_rust_exact_host_bindings::host::a_::Host for ExactHost {
    fn c(&self) {
        self.calls.borrow_mut().push("a_.c");
    }
}
impl ffi_rust_exact_host_bindings::host::main::Host for ExactHost {
    type OwnedText = OwnedText;
    type Text = Text;
    type Token = Token;
    type Unused = Unused;
    fn borrow_text(&self, value: Self::Text) -> Self::Text {
        value
    }
    fn own_text(&self, value: Self::OwnedText) -> Self::OwnedText {
        value
    }
    fn host_identity_flag(&self, flag: Self::Unused) -> Self::Unused {
        flag
    }
}

fn main() {
    require_exact_host_contract::<ExactHost>();
    let host = ExactHost::default();
    let calls = Rc::clone(&host.calls);
    let package = ffi_rust_exact_host_bindings::create_ffi_rust_exact_host_bindings(host);

    assert_eq!(package.left.keep(41_i64), 41_i64);
    assert_eq!(package.left.literal(), 41_i64);
    let left_step =
        ffi_rust_exact_host_bindings::ffi::exp::left::apply::Step::<ExactHost>::new(|value| {
            value + 1
        });
    assert_eq!(package.left.apply(left_step, 41_i64), 42_i64);
    assert_eq!(package.right.keep(RightShared(42)), RightShared(42));
    assert_eq!(package.right.literal(), RightShared(42));
    let duplicated = package.right.duplicate(RightShared(43));
    assert_eq!(duplicated._0, RightShared(43));
    assert_eq!(duplicated._1, RightShared(43));
    assert_eq!(
        package.main.roundtrip_text(Text("owned".to_owned())),
        Text("owned".to_owned()),
    );
    assert_eq!(
        package.main.roundtrip_text_literal(),
        Text("direct literal".to_owned()),
    );
    assert_eq!(
        package
            .main
            .roundtrip_owned_text(OwnedText("owned".to_owned())),
        OwnedText("owned".to_owned()),
    );
    assert_eq!(
        package.main.roundtrip_owned_text_literal(),
        OwnedText("direct owned literal".to_owned()),
    );
    assert_eq!(package.main.keep_token(Token(7)), Token(7));
    let direct_step =
        ffi_rust_exact_host_bindings::ffi::exp::main::apply_text::Step::<ExactHost>::new(
            |value: Text| Text(format!("{} callback", value.0)),
        );
    assert_text_callback_alias(&direct_step);
    assert_eq!(
        package
            .main
            .apply_text(direct_step, Text("direct".to_owned())),
        Text("direct callback".to_owned()),
    );
    let stored =
        ffi_rust_exact_host_bindings::ffi::exp::main::apply_stored_text::Input::<ExactHost> {
            _0: ffi_rust_exact_host_bindings::ffi::exp::main::apply_text::Step::<ExactHost>::new(
                |value: Text| Text(format!("{} stored", value.0)),
            ),
            _1: Text("structural".to_owned()),
        };
    assert_eq!(
        package.main.apply_stored_text(stored),
        Text("structural stored".to_owned()),
    );
    let identity = package.main.text_identity();
    assert_eq!(
        identity.call(Text("returned callback".to_owned())),
        Text("returned callback".to_owned()),
    );
    assert_eq!(package.main.text_literal(), Text("literal".to_owned()));
    assert_eq!(
        package.main.owned_text_literal(),
        OwnedText("owned literal".to_owned()),
    );
    assert_eq!(
        package.main.choose(Unused(true, 0), Token(1), Token(2)),
        Token(1),
    );
    assert_eq!(
        package.main.choose(Unused(false, 0), Token(1), Token(2)),
        Token(2),
    );
    assert_eq!(
        package
            .main
            .choose_call(Unused(true, 0), Token(3), Token(4)),
        Token(3),
    );
    assert_eq!(
        package
            .main
            .choose_host_call(Unused(true, 0), Token(11), Token(12)),
        Token(11),
    );
    assert_eq!(
        package
            .main
            .choose_host_call(Unused(false, 0), Token(13), Token(14)),
        Token(14),
    );
    assert_eq!(
        package
            .main
            .choose_let(Unused(false, 0), Token(3), Token(4)),
        Token(4),
    );
    assert_eq!(package.main.choose_literal(Token(5), Token(6)), Token(5));
    assert_eq!(
        package
            .main
            .choose_closure(Unused(false, 0), Token(7), Token(8)),
        Token(8),
    );
    let choice =
        ffi_rust_exact_host_bindings::ffi::exp::main::choose_destructured::Input::<ExactHost> {
            _0: Unused(true, 0),
            _1: Token(9),
        };
    assert_eq!(
        package.main.choose_destructured(choice, Token(10)),
        Token(9),
    );

    for (truth, expected_and, expected_or) in [(false, 41, 73), (true, 73, 41)] {
        assert_eq!(
            package
                .main
                .and_inline(Unused(truth, 41), Unused(!truth, 73))
                .1,
            expected_and
        );
        assert_eq!(
            package
                .main
                .or_inline(Unused(truth, 41), Unused(!truth, 73))
                .1,
            expected_or
        );

        let invoked = Rc::new(std::cell::Cell::new(0));
        let and_calls = Rc::clone(&invoked);
        let and_rhs =
            ffi_rust_exact_host_bindings::ffi::exp::main::and_callback::Right::<ExactHost>::new(
                move || {
                    and_calls.set(and_calls.get() + 1);
                    Unused(!truth, 73)
                },
            );
        assert_eq!(
            package.main.and_callback(Unused(truth, 41), and_rhs).1,
            expected_and
        );
        assert_eq!(invoked.get(), usize::from(truth));
        let or_calls = Rc::clone(&invoked);
        let or_rhs =
            ffi_rust_exact_host_bindings::ffi::exp::main::or_callback::Right::<ExactHost>::new(
                move || {
                    or_calls.set(or_calls.get() + 1);
                    Unused(!truth, 73)
                },
            );
        assert_eq!(
            package.main.or_callback(Unused(truth, 41), or_rhs).1,
            expected_or
        );
        assert_eq!(invoked.get(), 1);
    }

    package.a.call();
    package.a_.call();

    let observed = calls.borrow();
    assert_eq!(observed.as_slice(), &["a._c", "a_.c"]);
}
