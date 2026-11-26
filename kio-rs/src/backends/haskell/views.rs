//! Declaration-local presentation of prepared structural boundaries.
//!
//! The spelling is a projection of the resolved site and its semantic slots;
//! it never consults other declarations or changes the boundary type.

use std::collections::BTreeMap;

use crate::ast::{Routed, Type};
use crate::backends::boundary_facade::FacadeKind;

use super::facade::{HaskellCallableHeadStage, HaskellFacadeCatalog, HaskellFacadeSite};
use super::naming::{BoundaryId, BoundaryRoot, BoundaryStep, StructuralKey};

pub(super) struct ViewNames {
    roots: BTreeMap<BoundaryRoot, String>,
    head_domains: BTreeMap<BoundaryId, String>,
    callback_input: Option<(BoundaryRoot, usize)>,
    preferred_sum: Option<BoundaryId>,
}

impl ViewNames {
    pub(super) fn for_site(site: &HaskellFacadeSite, facade: &HaskellFacadeCatalog) -> Self {
        let entry = site.entry();
        let stages = entry
            .stages()
            .iter()
            .filter_map(|stage| match stage {
                HaskellCallableHeadStage::Value { slots, .. } => Some(slots),
                HaskellCallableHeadStage::Type(_) => None,
            })
            .collect::<Vec<_>>();
        let single = stages.len() == 1 && stages[0].len() == 1;
        let mut roots = BTreeMap::new();
        let mut head_domains = BTreeMap::new();
        let mut inputs = Vec::new();
        let mut callbacks = Vec::new();
        for (stage_index, slots) in stages.iter().enumerate() {
            for (slot_index, slot) in slots.iter().enumerate() {
                let boundary = slot.boundary();
                let name = if single {
                    "Input".to_owned()
                } else if stages.len() == 1 {
                    format!("Arg{}", slot_index + 1)
                } else {
                    format!("Stage{}Arg{}", stage_index + 1, slot_index + 1)
                };
                roots.insert(boundary.root.clone(), name);
                if facade
                    .structural_occurrence(boundary, FacadeKind::Sum)
                    .is_some()
                {
                    inputs.push(boundary.clone());
                }
                if let Some(arity) = callback_arity(slot.ty()) {
                    callbacks.push((boundary.root.clone(), arity));
                }
            }
        }
        let value_stages = entry
            .stages()
            .iter()
            .filter_map(|stage| match stage {
                HaskellCallableHeadStage::Value {
                    grouped_domains,
                    presentation,
                    ..
                } => Some((grouped_domains, presentation)),
                HaskellCallableHeadStage::Type(_) => None,
            })
            .collect::<Vec<_>>();
        let one_source = value_stages.len() == 1 && value_stages[0].1.source_params().len() == 1;
        for (stage_index, (groups, presentation)) in value_stages.iter().enumerate() {
            let mut grouped = groups.iter();
            for (param_index, source) in presentation.source_params().iter().enumerate() {
                if source.product_shell().is_none() {
                    continue;
                }
                let domain = grouped
                    .next()
                    .expect("a grouped parameter has a view boundary");
                let name = if one_source {
                    "Input".to_owned()
                } else if value_stages.len() == 1 {
                    format!("Arg{}", param_index + 1)
                } else {
                    format!("Stage{}Arg{}", stage_index + 1, param_index + 1)
                };
                head_domains.insert(domain.boundary().clone(), name);
            }
            assert!(
                grouped.next().is_none(),
                "every grouped boundary has a source parameter"
            );
        }
        roots.insert(BoundaryRoot::Ret, "Result".to_owned());
        let result = entry.returned().boundary();
        let preferred_sum = if facade
            .structural_occurrence(result, FacadeKind::Sum)
            .is_some()
        {
            Some(result.clone())
        } else if inputs.len() == 1 {
            inputs.pop()
        } else {
            None
        };
        let callback_input = match callbacks.as_slice() {
            [(root, arity)] => Some((root.clone(), *arity)),
            _ => None,
        };
        Self {
            roots,
            head_domains,
            callback_input,
            preferred_sum,
        }
    }

    pub(super) fn site(&self, boundary: &BoundaryId) -> String {
        let mut steps = boundary.tail.iter();
        let head = if matches!(boundary.tail.first(), Some(BoundaryStep::HeadDomain)) {
            let mut root = boundary.clone();
            root.tail.truncate(1);
            self.head_domains.get(&root)
        } else {
            None
        };
        let mut result = if let Some(name) = head {
            steps.next();
            name.clone()
        } else if self.callback_input.as_ref().is_some_and(|(root, arity)| {
            root == &boundary.root
                && ((*arity == 1
                    && matches!(boundary.tail.first(), Some(BoundaryStep::CallbackArg(0))))
                    || (*arity > 1
                        && matches!(boundary.tail.first(), Some(BoundaryStep::CallbackDomain))))
        }) {
            steps.next();
            "CallbackInput".to_owned()
        } else {
            self.roots
                .get(&boundary.root)
                .expect("prepared boundary has a declaration root")
                .clone()
        };
        for step in steps {
            let name = match step {
                BoundaryStep::App(index) => format!("TypeArg{}", index + 1),
                BoundaryStep::Slot(index) => format!("Field{}", index + 1),
                BoundaryStep::CallbackArg(index) => format!("CallbackArg{}", index + 1),
                BoundaryStep::CallbackDomain => "CallbackInput".to_owned(),
                BoundaryStep::HeadDomain => "Input".to_owned(),
                BoundaryStep::CallbackRet => "CallbackResult".to_owned(),
            };
            result.push('\'');
            result.push_str(&name);
        }
        result
    }

    pub(super) fn selector(&self, boundary: &BoundaryId, key: &StructuralKey) -> String {
        let mut base = self.site(boundary);
        base[0..1].make_ascii_lowercase();
        match key {
            StructuralKey::Positional(index) => base.push_str(&ordinal(*index)),
            StructuralKey::BareNewtype(name) => {
                base.push('\'');
                base.push_str(name);
            }
            StructuralKey::QualifiedNewtype { module, newtype } => {
                base.push_str("'At");
                for segment in module.segments() {
                    base.push('\'');
                    base.push_str(segment);
                }
                base.push('\'');
                base.push_str(newtype);
            }
        }
        base
    }

    pub(super) fn sum_pattern(&self, boundary: &BoundaryId, key: &StructuralKey) -> String {
        let arm = match key {
            StructuralKey::Positional(index) => ordinal(*index),
            StructuralKey::BareNewtype(name) => format!("Is{name}"),
            StructuralKey::QualifiedNewtype { module, newtype } => {
                format!("IsAt'{}'{newtype}", module.segments().join("'"))
            }
        };
        if self.preferred_sum.as_ref() == Some(boundary) {
            arm
        } else {
            format!("{}'{arm}", self.site(boundary))
        }
    }
}

fn callback_arity(ty: &Type<Routed>) -> Option<usize> {
    match ty {
        Type::Forall { body, .. } => callback_arity(body),
        Type::Function { abi_arity, .. } => Some(*abi_arity),
        _ => None,
    }
}

fn ordinal(index: u32) -> String {
    const WORDS: [&str; 10] = [
        "First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh", "Eighth", "Ninth",
        "Tenth",
    ];
    WORDS
        .get(index as usize)
        .map_or_else(|| format!("Item{}", index + 1), |word| (*word).to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::naming::ModuleId;
    use super::*;

    #[test]
    fn local_keys_and_nested_boundaries_remain_distinct() {
        let boundary = BoundaryId::env("api", "direct_sum", BoundaryRoot::Ret);
        let nested = boundary.nested(BoundaryStep::Slot(1));
        let names = ViewNames {
            roots: [(BoundaryRoot::Ret, "Result".to_owned())].into(),
            head_domains: BTreeMap::new(),
            callback_input: None,
            preferred_sum: Some(boundary.clone()),
        };
        assert_eq!(names.site(&nested), "Result'Field2");
        assert_eq!(
            names.selector(&nested, &StructuralKey::Positional(0)),
            "result'Field2First"
        );
        assert_eq!(
            names.selector(&nested, &StructuralKey::BareNewtype("Foo_bar".to_owned())),
            "result'Field2'Foo_bar"
        );
        let qualified = StructuralKey::QualifiedNewtype {
            module: ModuleId::from_path("api/left"),
            newtype: "Foo".to_owned(),
        };
        assert_eq!(
            names.selector(&nested, &qualified),
            "result'Field2'At'api'left'Foo"
        );
        assert_eq!(
            names.sum_pattern(&boundary, &StructuralKey::Positional(2)),
            "Third"
        );
        assert_eq!(
            names.sum_pattern(&nested, &qualified),
            "Result'Field2'IsAt'api'left'Foo"
        );
        assert_eq!(ordinal(10), "Item11");
    }
}
