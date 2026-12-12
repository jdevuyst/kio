use super::*;
use crate::pass::op_fold::{
    ResolvedBuiltinKind, ResolvedCallableTarget,
    completion::{self, OperandFold},
};

impl CompletionTypes<'_, '_> {
    pub(in super::super) fn operator_fold(&self, expr: &Expr) -> Option<OperandFold> {
        completion::fold_operands(self.module, expr, self.load)
    }

    pub(in super::super) fn operator_scheme(
        &self,
        target: &ResolvedCallableTarget,
        span: Span,
    ) -> Option<Type> {
        use crate::pass::typecheck_core::{
            comptime_scheme, intrinsic_scheme, newtype_member_scheme,
        };
        match target {
            ResolvedCallableTarget::Builtin { kind, name } => {
                let value = match kind {
                    ResolvedBuiltinKind::Intrinsic => intrinsic_scheme(name, span)?.ok()?,
                    ResolvedBuiltinKind::Comptime => comptime_scheme(
                        crate::comptime::ComptimeBuiltin::from_public_name(name)?,
                        span,
                    )
                    .ok()??,
                };
                Some(value.ty.as_type().clone())
            }
            ResolvedCallableTarget::Module { owner, member, .. } => {
                let path = owner.segments.join("/");
                let remote;
                let module = if self.owner == path {
                    self.module
                } else {
                    remote = (self.load)(&path)?;
                    &remote
                };
                match member.as_slice() {
                    [name] => ModuleTypes::new(module, module)
                        .declarations
                        .get(name)?
                        .as_ref()
                        .map(|(_, v)| v.ty.clone()),
                    [name, member] => {
                        let mut matches = documented_items_module(module)
                            .into_iter()
                            .filter(|e| e.name() == name);
                        let entry = matches.next()?;
                        if matches.next().is_some() {
                            return None;
                        }
                        let nominal;
                        let newtype = match entry {
                            DocEntry::Newtype(def, _) => def,
                            DocEntry::LabelNominal {
                                labels,
                                entry,
                                name,
                                ..
                            } => {
                                nominal =
                                    crate::pass::nominal_declarations::label_nominal_declaration(
                                        labels,
                                        entry,
                                        name,
                                        entry.payload.clone(),
                                    );
                                &nominal
                            }
                            _ => return None,
                        };
                        let ty = newtype_member_scheme(
                            newtype,
                            member,
                            &[crate::ast::PathSegment::new(
                                newtype.name.clone(),
                                newtype.name_span,
                            )],
                            span,
                        )
                        .ok()?
                        .ty;
                        Some(crate::pass::resolve::qualify_contract_type_in_module(
                            ty.as_type(),
                            module,
                            &HashMap::new(),
                        ))
                    }
                    _ => None,
                }
            }
        }
    }
}
