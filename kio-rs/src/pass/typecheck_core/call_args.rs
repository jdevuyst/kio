//! Replay of checked canonical argument slots. The phase owners materialize
//! types and values; slot replay decides which written argument each slot
//! consumes. It neither resolves a callee nor infers a call plan.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WrittenCallArg {
    Type,
    #[cfg(any(feature = "surface", test))]
    Infer,
    Value,
}

/// Facts recorded by the typechecker for one canonical slot. An unrecorded
/// slot consumes the next written argument, if any.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RecordedCallSlot<T> {
    ImplicitUnit,
    Type(T),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CanonicalCallSlot<A, T> {
    ImplicitUnit,
    Written(A),
    ResolvedType(T),
}

pub(crate) fn next_canonical_call_slot<I: Iterator, T>(
    args: &mut std::iter::Peekable<I>,
    recorded: Option<RecordedCallSlot<T>>,
    kind: impl FnOnce(&I::Item) -> WrittenCallArg,
) -> Option<CanonicalCallSlot<I::Item, T>> {
    match recorded {
        Some(RecordedCallSlot::ImplicitUnit) => Some(CanonicalCallSlot::ImplicitUnit),
        Some(RecordedCallSlot::Type(ty)) => match args.peek().map(kind) {
            Some(WrittenCallArg::Type) => args.next().map(CanonicalCallSlot::Written),
            #[cfg(any(feature = "surface", test))]
            Some(WrittenCallArg::Infer) => {
                args.next();
                Some(CanonicalCallSlot::ResolvedType(ty))
            }
            Some(WrittenCallArg::Value) | None => Some(CanonicalCallSlot::ResolvedType(ty)),
        },
        None => args.next().map(CanonicalCallSlot::Written),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_call_cursor_preserves_all_slot_transitions() {
        use CanonicalCallSlot::{ImplicitUnit, ResolvedType, Written};
        use WrittenCallArg::{Infer, Type, Value};

        for arg in [None, Some(Type), Some(Infer), Some(Value)] {
            for recorded in [
                None,
                Some(RecordedCallSlot::ImplicitUnit),
                Some(RecordedCallSlot::Type("T")),
            ] {
                let mut args = arg.into_iter().peekable();
                let result = next_canonical_call_slot(&mut args, recorded, |arg| *arg);
                let (expected, remaining) = match (recorded, arg) {
                    (Some(RecordedCallSlot::ImplicitUnit), _) => (Some(ImplicitUnit), arg),
                    (Some(RecordedCallSlot::Type(_)), Some(Infer)) => {
                        (Some(ResolvedType("T")), None)
                    }
                    (Some(RecordedCallSlot::Type(_)), None | Some(Value)) => {
                        (Some(ResolvedType("T")), arg)
                    }
                    _ => (arg.map(Written), None),
                };
                assert_eq!(result, expected);
                assert_eq!(args.next(), remaining);
            }
        }
    }
}
