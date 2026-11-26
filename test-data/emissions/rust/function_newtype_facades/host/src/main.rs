#![forbid(unsafe_code)]

use ffi_rust_function_newtype_facades::ffi;
use ffi_rust_function_newtype_facades::ffi::exp::main::Polymorphic::mk as poly;
use ffi_rust_function_newtype_facades::ffi::exp::main::Polymorphic::mk::{
    InputImpl as MakePolymorphic, InputStage2Impl as MakePolymorphicResult,
};
use ffi_rust_function_newtype_facades::ffi::exp::main::RecursiveExistentialFunction::get::ContinuationImpl as ProjectExistential;
use ffi_rust_function_newtype_facades::ffi::exp::main::RecursivePoly::mk::InputImpl as MakeRecursive;
use ffi_rust_function_newtype_facades::host::main::Host as FfiRustFunctionNewtypeFacadesHost;
use ffi_rust_function_newtype_facades::shapes::main::Box as HostBox;
use ffi_rust_function_newtype_facades::shapes::main::I32;
use ffi_rust_function_newtype_facades::shapes::nominal::main::{
    HigherOrderParameter, HigherOrderReturn, Identity as IdentityValue, List, PackedTriple,
    Polymorphic, RecursiveExistentialFunction, RecursivePoly,
};
use ffi_rust_function_newtype_facades::shapes::{
    KioCodec, KioEncoded, KioFn1, KioNative, KioProduct, KioStoredValue, KioSum, KioType,
    KioTypeConstructor1, KioUnit, KioValue, Product, Sum,
};
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

#[derive(Clone)]
struct Host;

#[derive(Clone)]
struct BoxStorage(Rc<KioStoredValue>);

impl PartialEq for BoxStorage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl FfiRustFunctionNewtypeFacadesHost for Host {
    type I32 = i32;
    type Box = BoxStorage;

    fn echo_box<T: KioType>(&self, value: HostBox<Self, T>) -> HostBox<Self, T> {
        value
    }
}

fn boxed<T: KioType>(value: T::Facade) -> HostBox<Host, T> {
    HostBox::from_storage(BoxStorage(Rc::new(
        KioValue::<T>::pack(value).into_stored(),
    )))
}

fn unbox<T: KioType>(value: HostBox<Host, T>) -> T::Facade {
    value
        .storage()
        .0
        .as_ref()
        .clone()
        .assume_type::<T>()
        .unpack()
}

type IdentityConstructor =
    ffi_rust_function_newtype_facades::shapes::main::IdentityConstructor<Host>;
type ListConstructor = ffi_rust_function_newtype_facades::shapes::main::ListConstructor<Host>;

#[derive(Clone)]
struct NativeOption;

impl KioTypeConstructor1 for NativeOption {
    type Apply<A: KioType> = KioEncoded<NativeOptionCodec<A>>;
}

#[derive(Clone)]
struct NativeOptionCodec<A: KioType>(PhantomData<fn(A) -> A>);

impl<A: KioType> KioCodec for NativeOptionCodec<A> {
    type Facade = Option<A::Facade>;

    fn into_stored(value: Self::Facade) -> KioStoredValue {
        let payloads = value.map(A::into_stored);
        KioNative::<Option<KioStoredValue>>::into_stored(payloads)
    }

    fn from_stored(stored: KioStoredValue) -> Self::Facade {
        stored
            .assume_type::<KioNative<Option<KioStoredValue>>>()
            .unpack()
            .map(|token| token.assume_type::<A>().unpack())
    }
}

struct PolymorphicIdentity;

impl MakePolymorphic<poly::Input<IdentityConstructor>> for PolymorphicIdentity {
    fn specialize<A: KioType>(&self) -> poly::InputStage2<IdentityConstructor, A> {
        poly::InputStage2::new(IdentityAt::<A>(PhantomData))
    }
}

struct IdentityAt<A: KioType>(PhantomData<A>);

impl<A: KioType> MakePolymorphicResult<poly::InputStage2<IdentityConstructor, A>>
    for IdentityAt<A>
{
    fn specialize<B: KioType>(&self) -> poly::InputFn<IdentityConstructor, A, B> {
        poly::InputFn::<IdentityConstructor, A, B>::new(|args| {
            let Product {
                _0: step,
                _1: value,
            } = args;
            let value = IdentityValue::<Host, A>::get(value);
            let value = IdentityValue::<Host, B>::mk(step.call(value));
            value
        })
    }
}

fn map_list<A: KioType, B: KioType>(step: &KioFn1<A, B>, value: List<Host, A>) -> List<Host, B> {
    match List::<Host, A>::get(value) {
        ffi::exp::main::List::get::Output::<Host, A>::Left(()) => {
            List::<Host, B>::mk(ffi::exp::main::List::mk::Input::<Host, B>::Left(()))
        }
        ffi::exp::main::List::get::Output::<Host, A>::Right(cell) => {
            List::<Host, B>::mk(ffi::exp::main::List::mk::Input::<Host, B>::Right(Product {
                _0: step.call(cell._0),
                _1: map_list(step, cell._1),
            }))
        }
    }
}

struct PolymorphicList;

impl MakePolymorphic<poly::Input<ListConstructor>> for PolymorphicList {
    fn specialize<A: KioType>(&self) -> poly::InputStage2<ListConstructor, A> {
        poly::InputStage2::new(ListAt::<A>(PhantomData))
    }
}

struct ListAt<A: KioType>(PhantomData<A>);

impl<A: KioType> MakePolymorphicResult<poly::InputStage2<ListConstructor, A>> for ListAt<A> {
    fn specialize<B: KioType>(&self) -> poly::InputFn<ListConstructor, A, B> {
        poly::InputFn::<ListConstructor, A, B>::new(|args| {
            let Product {
                _0: step,
                _1: value,
            } = args;
            let value = map_list(&step, value);
            value
        })
    }
}

struct PolymorphicNativeOption;

impl MakePolymorphic<poly::Input<NativeOption>> for PolymorphicNativeOption {
    fn specialize<A: KioType>(&self) -> poly::InputStage2<NativeOption, A> {
        poly::InputStage2::new(OptionAt::<A>(PhantomData))
    }
}

struct OptionAt<A: KioType>(PhantomData<A>);

impl<A: KioType> MakePolymorphicResult<poly::InputStage2<NativeOption, A>> for OptionAt<A> {
    fn specialize<B: KioType>(&self) -> poly::InputFn<NativeOption, A, B> {
        poly::InputFn::<NativeOption, A, B>::new(|args| {
            let Product {
                _0: step,
                _1: value,
            } = args;
            let value = value.map(|value| step.call(value));
            value
        })
    }
}

fn empty_list<A: KioType>() -> List<Host, A> {
    List::<Host, A>::mk(ffi::exp::main::List::mk::Input::<Host, A>::Left(()))
}

fn prepend<A: KioType>(head: A::Facade, tail: List<Host, A>) -> List<Host, A> {
    List::<Host, A>::mk(ffi::exp::main::List::mk::Input::<Host, A>::Right(Product {
        _0: head,
        _1: tail,
    }))
}

fn list_values(value: List<Host, KioNative<i32>>) -> Vec<i32> {
    match List::<Host, KioNative<i32>>::get(value) {
        ffi::exp::main::List::get::Output::<Host, KioNative<i32>>::Left(()) => Vec::new(),
        ffi::exp::main::List::get::Output::<Host, KioNative<i32>>::Right(cell) => {
            let mut values = vec![cell._0];
            values.extend(list_values(cell._1));
            values
        }
    }
}

type Recursive = RecursivePoly<Host>;

struct RecursiveLoop {
    value: Rc<RefCell<Option<Recursive>>>,
    calls: Rc<Cell<usize>>,
}

impl MakeRecursive<ffi::exp::main::RecursivePoly::mk::Input<Host>> for RecursiveLoop {
    fn specialize<A: KioType>(&self) -> ffi::exp::main::RecursivePoly::mk::InputFn<Host, A> {
        let calls = self.calls.clone();
        let value = self.value.clone();
        ffi::exp::main::RecursivePoly::mk::InputFn::<Host, A>::new(move |_value| {
            calls.set(calls.get() + 1);
            value
                .borrow()
                .as_ref()
                .cloned()
                .expect("recursive value initialized")
        })
    }
}

type RecursiveExistential = RecursiveExistentialFunction<Host>;

struct Return42;

impl
    ProjectExistential<
        ffi::exp::main::RecursiveExistentialFunction::get::Continuation<Host, KioNative<i32>>,
    > for Return42
{
    fn specialize<Hidden: KioType>(
        &self,
    ) -> ffi::exp::main::RecursiveExistentialFunction::get::ContinuationFn<
        Host,
        KioNative<i32>,
        Hidden,
    > {
        ffi::exp::main::RecursiveExistentialFunction::get::ContinuationFn::<
            Host,
            KioNative<i32>,
            Hidden,
        >::new(|_step| 42)
    }
}

fn main() {
    let package = ffi_rust_function_newtype_facades::create_ffi_rust_function_newtype_facades(Host);
    type Atom = I32<Host>;
    type TailProduct = KioProduct<Atom, Atom>;
    type WholeProduct = KioProduct<Atom, TailProduct>;
    let input = boxed::<WholeProduct>(Product {
        _0: 11,
        _1: Product { _0: 22, _1: 33 },
    });
    let direct = package.main.concrete_product_box(input);
    let generic: HostBox<Host, WholeProduct> =
        package.main.product_box::<Atom, TailProduct>(direct);
    let output = unbox::<WholeProduct>(package.main.whole_box::<WholeProduct>(generic));
    assert_eq!((output._0, output._1._0, output._1._1), (11, 22, 33));

    type TailSum = KioSum<Atom, Atom>;
    type WholeSum = KioSum<Atom, TailSum>;
    for (arm, value) in [
        Sum::Left(11),
        Sum::Right(Sum::Left(22)),
        Sum::Right(Sum::Right(33)),
    ]
    .into_iter()
    .enumerate()
    {
        let input = boxed::<WholeSum>(value);
        let generic: HostBox<Host, WholeSum> = package.main.sum_box::<Atom, TailSum>(input);
        let output = unbox::<WholeSum>(package.main.concrete_sum_box(generic));
        let observed = match output {
            Sum::Left(n) => (0, n),
            Sum::Right(Sum::Left(n)) => (1, n),
            Sum::Right(Sum::Right(n)) => (2, n),
        };
        assert_eq!(observed, (arm, [11, 22, 33][arm]));
    }
    let packed = PackedTriple::<Host>::mk(ffi::exp::main::PackedTriple::mk::Input::<Host>::new(
        |args| args._0 + args._1._0 + args._1._1,
    ));
    let packed = PackedTriple::<Host>::get(packed);
    assert_eq!(
        packed.call(Product {
            _0: 10,
            _1: Product { _0: 20, _1: 12 },
        }),
        42
    );

    let higher_parameter = HigherOrderParameter::<Host>::mk(
        ffi::exp::main::HigherOrderParameter::mk::Input::<Host>::new(|step| step.call(41)),
    );
    let higher_parameter = HigherOrderParameter::<Host>::get(higher_parameter);
    assert_eq!(higher_parameter.call(KioFn1::new(|value| value + 1)), 42);

    let higher_return =
        HigherOrderReturn::<Host>::mk(ffi::exp::main::HigherOrderReturn::mk::Input::<Host>::new(
            |delta| KioFn1::new(move |value| value + delta),
        ));
    let higher_return = HigherOrderReturn::<Host>::get(higher_return);
    assert_eq!(higher_return.call(2).call(40), 42);

    let identity = IdentityValue::<Host, KioNative<i32>>::mk(41);
    let polymorphic =
        Polymorphic::<Host, IdentityConstructor>::mk(ffi::exp::main::Polymorphic::mk::Input::<
            IdentityConstructor,
        >::new(PolymorphicIdentity));
    let polymorphic = Polymorphic::<Host, IdentityConstructor>::get(polymorphic);
    let output = polymorphic
        .specialize::<KioNative<i32>>()
        .specialize::<KioNative<i32>>()
        .call(Product {
            _0: KioFn1::new(|value| value + 1),
            _1: identity,
        });
    let output = IdentityValue::<Host, KioNative<i32>>::get(output);
    assert_eq!(output, 42);

    let list = prepend::<KioNative<i32>>(
        40,
        prepend::<KioNative<i32>>(41, empty_list::<KioNative<i32>>()),
    );
    let polymorphic =
        Polymorphic::<Host, ListConstructor>::mk(ffi::exp::main::Polymorphic::mk::Input::<
            ListConstructor,
        >::new(PolymorphicList));
    let polymorphic = Polymorphic::<Host, ListConstructor>::get(polymorphic);
    let output = polymorphic
        .specialize::<KioNative<i32>>()
        .specialize::<KioNative<i32>>()
        .call(Product {
            _0: KioFn1::new(|value| value + 1),
            _1: list,
        });
    assert_eq!(list_values(output), [41, 42]);

    let input = Some(41_i32);
    let polymorphic = Polymorphic::<Host, NativeOption>::mk(
        ffi::exp::main::Polymorphic::mk::Input::<NativeOption>::new(PolymorphicNativeOption),
    );
    let polymorphic = Polymorphic::<Host, NativeOption>::get(polymorphic);
    let output: Option<String> = polymorphic
        .specialize::<KioNative<i32>>()
        .specialize::<KioNative<String>>()
        .call(Product {
            _0: KioFn1::new(|value: i32| (value + 1).to_string()),
            _1: input,
        });
    assert_eq!(output, Some("42".to_owned()));

    let compound = Some(Product {
        _0: 11,
        _1: Product { _0: 22, _1: 33 },
    });
    let compound = polymorphic
        .specialize::<WholeProduct>()
        .specialize::<WholeProduct>()
        .call(Product {
            _0: KioFn1::new(|value| value),
            _1: compound,
        });
    let compound = compound.unwrap();
    assert_eq!((compound._0, compound._1._0, compound._1._1), (11, 22, 33));
    let last = Some(Sum::Right(Sum::Right(33)));
    let last = polymorphic
        .specialize::<WholeSum>()
        .specialize::<WholeSum>()
        .call(Product {
            _0: KioFn1::new(|value| value),
            _1: last,
        });
    assert!(matches!(last, Some(Sum::Right(Sum::Right(33)))));

    let value = KioValue::<KioNative<i32>>::pack(42_i32).into_stored();
    assert_eq!(
        value.clone().assume_type::<KioNative<i32>>().unpack(),
        42_i32,
    );
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            value.assume_type::<KioNative<String>>().unpack()
        }))
        .is_err()
    );

    let recursive_slot = Rc::new(RefCell::new(None));
    let recursive_calls = Rc::new(Cell::new(0));
    let recursive = Recursive::mk(ffi::exp::main::RecursivePoly::mk::Input::<Host>::new(
        RecursiveLoop {
            value: recursive_slot.clone(),
            calls: recursive_calls.clone(),
        },
    ));
    recursive_slot.borrow_mut().replace(recursive.clone());
    let recursive = Recursive::get(recursive);
    let recursive = recursive.specialize::<KioNative<i32>>().call(42_i32);
    assert_eq!(recursive_calls.get(), 1);
    let recursive = Recursive::get(recursive);
    let _recursive = recursive.specialize::<KioUnit>().call(());
    assert_eq!(recursive_calls.get(), 2);

    let existential_slot = Rc::new(RefCell::new(None));
    let existential_calls = Rc::new(Cell::new(0));
    let slot = existential_slot.clone();
    let calls = existential_calls.clone();
    let recursive_existential = RecursiveExistential::mk(KioFn1::<
        KioNative<i32>,
        RecursiveExistentialFunction<Host>,
    >::new(move |_value: i32| {
        calls.set(calls.get() + 1);
        slot.borrow()
            .as_ref()
            .cloned()
            .expect("recursive existential value initialized")
    }));
    existential_slot
        .borrow_mut()
        .replace(recursive_existential.clone());
    let output = RecursiveExistential::get::<KioNative<i32>>(
        recursive_existential,
        ffi::exp::main::RecursiveExistentialFunction::get::Continuation::<Host, KioNative<i32>>::new(
            Return42,
        ),
    );
    assert_eq!(output, 42);
    assert_eq!(existential_calls.get(), 0);
}
