// Compile this match against the complete production enum. Every builtin
// needs a specific termination argument in specs/formal/macro-termination.md.
#![deny(unreachable_patterns, unused_variables)]

include!("builtins.rs");

pub enum Work {
    TypeOnly,
    FiniteInput,
    OneCallback,
    TwoCallbacks,
    FixedFold,
    Descent,
}

pub fn work(builtin: ComptimeBuiltin) -> Work {
    use ComptimeBuiltin::*;
    match builtin {
        ComptimeProof | Type | CheckedTerm | TypeVar | TypeName | TypeArity | DiagnosticText
        | ComptimeBool | ComptimeStr | FillCtx => Work::TypeOnly,

        ReflectType | TypeView | TypeIsHost | TypeHostConverters | TypeEqual | TypeNameEqual
        | TypeVarEqual | TypeIsProductRoot | TypeIsSumRoot | TypeUnit | TypeBottom
        | TypeProduct | TypeSum | TypeArrow | TypeVarFn | TypeNameType | TypeApply
        | TypeInstantiate | TypeArityFn | TypeVarArity | TypeArityZero | TypeAritySucc
        | TypeArityEqual | TypeDisplay | TypeShortName | TypeNameDisplay | TypeVarDisplay
        | TypeArityDisplay | DiagnosticConcat | MacroError | TypeError | TermType | TermCall
        | TermTypeApp | TermUnit | TermHostConvert | IntrinsicPair | IntrinsicFst
        | IntrinsicSnd | IntrinsicLeft | IntrinsicRight | IntrinsicAbsurd | Fill
        | TermSpecialize | FillResult => Work::FiniteInput,

        TypeForall | TermLet | TermFn | TermTypeFn | IntrinsicAnd | IntrinsicOr
        | ComptimeIfThenElse => Work::OneCallback,
        IntrinsicEither | IntrinsicIfThenElse => Work::TwoCallbacks,
        TypeProductSpineFold
        | TypeSumSpineFold
        | TypeArgsFold
        | TypeArityFold
        | TypeNameParamAritiesFold
        | TypeForallPrefixFold => Work::FixedFold,
        StructuralRecur => Work::Descent,
    }
}
