// Compile this match against the complete production enum. Every builtin
// needs a specific termination argument in specs/formal/macro-termination.md.
#![deny(unreachable_patterns, unused_variables)]

include!("builtins.rs");

#[derive(Debug, Eq, PartialEq)]
enum Work {
    TypeOnly,
    FiniteInput,
    Thunk,
    Binder,
    Boolean,
    TwoCallbacks,
    ArityFold,
    TypeFold,
    Descent,
}

fn work(builtin: ComptimeBuiltin) -> Work {
    use ComptimeBuiltin::*;
    match builtin {
        ComptimeProof | Type | CheckedTerm | TypeVar | TypeName | TypeArity | DiagnosticText
        | ComptimeBool | ComptimeStr | FillCtx => Work::TypeOnly,

        ReflectType | TypeView | TypeIsHost | TypeHostConverters | TypeEqual | TypeNameEqual
        | TypeVarEqual | TypeIsProductRoot | TypeIsSumRoot | TypeUnit | TypeBottom
        | TypeProduct | TypeSum | TypeArrow | TypeVarFn | TypeNameType | TypeApply
        | TypeInstantiate | TypeArityFn | TypeVarArity | TypeArityZero | TypeAritySucc
        | TypeArityEqual | TypeDisplay | TypeShortName | TypeNameDisplay | TypeVarDisplay
        | TypeArityDisplay | DiagnosticConcat | MacroError | MacroErrorAt | TermType | TermCall
        | TermTypeApp | TermUnit | TermHostConvert | IntrinsicPair | IntrinsicFst
        | IntrinsicSnd | IntrinsicLeft | IntrinsicRight | IntrinsicAbsurd | Fill
        | TermSpecialize | FillResult => Work::FiniteInput,

        TypeForall | TermLet | TermFn | TermTypeFn => Work::Binder,
        ComptimeIfThenElse => Work::Thunk,
        IntrinsicAnd | IntrinsicOr => Work::Boolean,
        IntrinsicEither | IntrinsicIfThenElse => Work::TwoCallbacks,
        TypeArityFold | TypeNameParamAritiesFold => Work::ArityFold,
        TypeProductSpineFold | TypeSumSpineFold | TypeArgsFold | TypeForallPrefixFold => {
            Work::TypeFold
        }
        StructuralRecur => Work::Descent,
    }
}

pub fn check() {
    use Work::*;
    for &b in ComptimeBuiltin::ALL {
        let expected = work(b);
        // Compare the guards separately. An earlier guard can mask a
        // second match that would route the same primitive elsewhere.
        assert_eq!(b.is_type_name(), expected == TypeOnly, "{b:?} type");
        assert_eq!(thunk(b), expected == Thunk, "{b:?} conditional");
        assert_eq!(binder_callback(b), expected == Binder, "{b:?} binder");
        assert_eq!(boolean(b), expected == Boolean, "{b:?} Boolean");
        if matches!(expected, Binder | Boolean | TwoCallbacks) {
            let count = if expected == TwoCallbacks { 2 } else { 1 };
            assert_eq!(callback::handler_count(b), count, "{b:?} callbacks");
        }
        assert_eq!(
            reflected_branch(b),
            matches!(expected, Boolean | TwoCallbacks),
            "{b:?} branch"
        );
        assert_eq!(fold_items(b), expected == ArityFold, "{b:?} arity fold");
        assert_eq!(type_fold(b), expected == TypeFold, "{b:?} type fold");
        assert_eq!(
            b.is_fold(),
            matches!(expected, ArityFold | TypeFold),
            "{b:?} fold"
        );
        assert_eq!(recur(b), expected == Descent, "{b:?} recursion");
    }
    println!(
        "Checked {} primitive classifications.",
        ComptimeBuiltin::ALL.len()
    );
}
