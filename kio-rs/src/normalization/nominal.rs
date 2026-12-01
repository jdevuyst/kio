//! Lowers the nominal-member reduction rules into the evaluator's staged calls.

use super::*;

pub(super) fn apply_member(member: Arc<ResolvedNewtypeMemberValue>, mut args: Vec<Value>) -> Value {
    let reduced = match member.kind {
        NewtypeMemberKind::Constructor { payload_abi_arity } => {
            take_payload(payload_abi_arity, &mut args)
                .map(|payload| newtype_data_value(&member, vec![payload]))
        }
        NewtypeMemberKind::Projector | NewtypeMemberKind::ExistentialProjector => {
            args.last().and_then(|value| project(&member, value))
        }
        NewtypeMemberKind::ExistentialConstructor { .. } => None,
    };
    reduced.unwrap_or_else(|| Value::Stuck(EvalRef::new(Value::NewtypeMember(member)), args.into()))
}

pub(super) fn apply_typed_constructor(callee: &Value, args: &mut Vec<Value>) -> Option<Value> {
    // The ordinary type-application chain keeps even a partially instantiated
    // constructor available as a first-class value.
    let mut head = callee;
    let mut applied = 0;
    while let Value::StuckType(inner, _) = head {
        applied += 1;
        head = inner;
    }
    let Value::NewtypeMember(member) = head else {
        return None;
    };
    let NewtypeMemberKind::ExistentialConstructor {
        payload_abi_arity,
        type_arity,
        witness_arity,
    } = member.kind
    else {
        return None;
    };
    if applied != type_arity {
        return None;
    }
    let payload = take_payload(payload_abi_arity, args)?;

    // The outermost applications are the existential arguments, in reverse
    // order. The nominal's universal arguments precede them.
    let mut witnesses = Vec::with_capacity(witness_arity);
    let mut stage = callee;
    for _ in 0..witness_arity {
        let Value::StuckType(inner, witness) = stage else {
            unreachable!("the constructor has all its type operands");
        };
        witnesses.push(witness.clone());
        stage = inner;
    }
    witnesses.reverse();
    Some(Value::Data(EvalRef::new(DataValue {
        ctor: member.display.clone(),
        identity: DataConstructorIdentity::ExistentialNewtype {
            member: member.clone(),
            witnesses: witnesses.into(),
        },
        args: vec![payload].into(),
    })))
}

fn take_payload(arity: usize, args: &mut Vec<Value>) -> Option<Value> {
    match args.as_slice() {
        [] if arity == 0 => Some(Value::Unit),
        [_] => args.pop(),
        _ if args.len() >= arity => {
            let slots = args.split_off(args.len() - arity);
            Some(right_fold_product_values(slots))
        }
        _ => None,
    }
}

pub(super) fn project_unary(member: &Arc<ResolvedNewtypeMemberValue>, value: Value) -> Value {
    project(member, &value).unwrap_or_else(|| {
        Value::Stuck(
            EvalRef::new(Value::NewtypeMember(member.clone())),
            vec![value].into(),
        )
    })
}

fn project(member: &ResolvedNewtypeMemberValue, value: &Value) -> Option<Value> {
    let Value::Data(data) = value else {
        return None;
    };
    if data.newtype_constructor() != Some(&member.constructor) {
        return None;
    }
    let payload = data.args().last()?.clone();
    Some(match member.kind {
        NewtypeMemberKind::Projector => payload,
        NewtypeMemberKind::ExistentialProjector => {
            existential_open(member, data.existential_witnesses(), payload)
        }
        _ => unreachable!("projection starts at a resolved projector"),
    })
}

fn existential_open(
    member: &ResolvedNewtypeMemberValue,
    witnesses: &[ReflectedType],
    payload: Value,
) -> Value {
    // Capture slot 0 holds the already evaluated payload. Slot 1 is the
    // result type and slot 2 is the caller's continuation. Using lexical slots
    // keeps the continuation binder independent of all names in the payload.
    let mut continuation = EvalRef::new(EvalExpr::Local(2));
    for witness in witnesses {
        continuation = EvalRef::new(EvalExpr::TypeApplication {
            callee: continuation,
            argument: EvalTypeTemplate::constant(witness.clone()),
        });
    }
    let body = EvalRef::new(EvalExpr::Call {
        callee: continuation,
        args: vec![EvalRef::new(EvalExpr::Local(0))],
    });
    let diagnostic_body = EvalRef::new(Expr::Call {
        occurrence: (),
        diagnostic: (),
        source_trivia: (),
        callee: Box::new(path_expr("continuation")),
        args: vec![CallArg::Value(path_expr("payload"))],
        meta: zero_meta(),
        ext: (),
    });
    Value::EvalClosure {
        function: EvalRef::new(EvalFunction {
            // Generated openings have neither a source function nor a memo key
            // shared between occurrences.
            cache_key: EvalFunctionCacheKey {
                source_generation: EvalSourceGeneration::fresh(),
                digest: [0; 32],
            },
            label: None,
            owner_module_path: member.constructor.module_path.clone().into(),
            source_origin: EvalFunctionOrigin::Named {
                item: format!("{}.{}", member.constructor.type_name, member.member_name).into(),
            },
            params: [
                EvalParam {
                    name: "R".into(),
                    abi_arity: 1,
                },
                EvalParam {
                    name: "continuation".into(),
                    abi_arity: 1,
                },
            ]
            .into(),
            value_groups: [
                EvalParamGroup {
                    type_arity: Some(0),
                    param_start: 0,
                    param_count: 1,
                    abi_arity: 0,
                },
                EvalParamGroup {
                    type_arity: None,
                    param_start: 1,
                    param_count: 1,
                    abi_arity: 1,
                },
            ]
            .into(),
            abi_arity: 1,
            body,
            diagnostic_body,
            simple_body: false,
            memo_candidate: false,
        }),
        captured: vec![payload].into(),
    }
}
