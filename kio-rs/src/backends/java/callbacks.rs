//! One Java interface per normalized first-class type stage. A public occurrence
//! supplies a naming context, while the actual carrier remains shared by all uses.
use crate::backends::boundary_facade::{
    BoundaryCallableHeadStage, BoundaryCallablePlan, BoundaryFacadeSiteId,
    BoundaryFacadeSiteOwner as Owner, BoundaryNominalDeclaration, BoundaryNominalDependencies,
    CallableExecutionStage, CallablePresentationLayout, QualifiedTypeName,
};
use crate::backends::public_names::{PublicNameClaim, allocate_public_name_epoch, host_name_core};
use crate::backends::value_plan::{ValuePlan, ValueUse, ValueUseId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Inventory {
    contexts: BTreeMap<String, BTreeSet<(String, String, &'static str)>>,
}

fn title(source: &str) -> String {
    let mut text = host_name_core(source);
    if let Some(i) = text.find(|c: char| c.is_ascii_alphabetic()) {
        text[i..i + 1].make_ascii_uppercase();
    }
    text
}

impl Inventory {
    #[cfg(feature = "cli")]
    pub(super) fn identities(&self) -> impl Iterator<Item = &String> {
        self.contexts.keys()
    }

    #[cfg(feature = "cli")]
    pub(super) fn extend(&mut self, other: Self) {
        for (id, contexts) in other.contexts {
            self.contexts.entry(id).or_default().extend(contexts);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.contexts.is_empty()
    }

    pub(super) fn site(
        &mut self,
        site: &BoundaryFacadeSiteId,
        plan: &BoundaryCallablePlan,
        presentation: &CallablePresentationLayout,
        nominals: &BoundaryNominalDependencies,
    ) -> Result<(), String> {
        let values = plan.value_plan();
        if !values
            .uses()
            .iter()
            .any(|node| matches!(node, ValueUse::Forall { .. }))
        {
            return Ok(());
        }
        let module = site.module_segments().join("/");
        match site.owner() {
            Owner::NewtypeConstructor { newtype, .. } | Owner::NewtypeProjector { newtype, .. } => {
                let (argument, result) = super::emit::nominal_member_value_stage(values);
                let projector = matches!(site.owner(), Owner::NewtypeProjector { .. });
                let q = QualifiedTypeName::new(site.module_segments().to_vec(), newtype)
                    .expect("public nominal");
                let packed = matches!(nominals.declaration(&q), Some(BoundaryNominalDeclaration::Newtype {existential_params,..}) if !existential_params.is_empty());
                let role = if projector && packed {
                    "Opening"
                } else {
                    "Payload"
                };
                self.walk(
                    &module,
                    newtype,
                    (
                        role,
                        if projector && packed {
                            "Callback"
                        } else {
                            "Payload"
                        },
                    ),
                    values,
                    if projector { result } else { argument },
                    nominals,
                )
            }
            Owner::HostFunction { name } | Owner::ExportedFunction { name } => {
                let entry = plan.entry();
                let mut labels = presentation.parameter_labels();
                let mut index = 0;
                for (stage, layout) in entry.head_stages.iter().zip(presentation.head_stages()) {
                    if let (
                        BoundaryCallableHeadStage::Value { slots },
                        CallableExecutionStage::Value(layout),
                    ) = (stage, layout)
                    {
                        for param in layout.public_params() {
                            let role = match labels
                                .next()
                                .expect("label slot for each public parameter")
                            {
                                Some(s) => title(s),
                                _ if index == 0 => "Input".to_owned(),
                                _ => format!("Input{}", index + 1),
                            };
                            index += 1;
                            let slots = &slots[param.facade_slots()];
                            for (i, slot) in slots.iter().enumerate() {
                                let role = if slots.len() == 1 {
                                    role.clone()
                                } else {
                                    format!("{role}Field{}", i + 1)
                                };
                                self.walk(
                                    &module,
                                    name,
                                    (&role, "Callback"),
                                    values,
                                    values.source(*slot),
                                    nominals,
                                )?;
                            }
                        }
                    }
                }
                assert!(labels.next().is_none());
                self.walk(
                    &module,
                    name,
                    ("Result", "Result"),
                    values,
                    values.source(entry.returned),
                    nominals,
                )
            }
        }
    }

    pub(super) fn row(
        &mut self,
        name: &QualifiedTypeName,
        values: &ValuePlan,
        nominals: &BoundaryNominalDependencies,
    ) -> Result<(), String> {
        self.walk(
            &name.module_segments().join("/"),
            name.name(),
            ("", "Callback"),
            values,
            values.root(),
            nominals,
        )
    }

    pub(super) fn payload(
        &mut self,
        name: &QualifiedTypeName,
        values: &ValuePlan,
        root: ValueUseId,
        nominals: &BoundaryNominalDependencies,
    ) -> Result<(), String> {
        self.walk(
            &name.module_segments().join("/"),
            name.name(),
            ("Payload", "Payload"),
            values,
            root,
            nominals,
        )
    }

    fn walk(
        &mut self,
        module: &str,
        source: &str,
        role: (&str, &'static str),
        values: &ValuePlan,
        root: ValueUseId,
        nominals: &BoundaryNominalDependencies,
    ) -> Result<(), String> {
        let mut pending = vec![(root, role.0.to_owned(), 1usize, role.1)];
        while let Some((id, role, stage, neutral)) = pending.pop() {
            match values.use_at(id) {
                ValueUse::Forall { result, .. } => {
                    let shape = values.stage_shape(id, |q| {
                        nominals
                            .declaration(q)
                            .map(BoundaryNominalDeclaration::kind)
                            .ok_or_else(|| "a checked callback omitted a nominal kind".to_owned())
                    })?;
                    let identity = shape
                        .plan
                        .identity(shape.plan.root(), shape.plan.ambient_binders());
                    self.contexts.entry(identity).or_default().insert((
                        format!("{module}/{source}"),
                        format!("{}{role}", title(source)),
                        neutral,
                    ));
                    let nested_stage = matches!(values.use_at(*result), ValueUse::Forall { .. });
                    let role = if nested_stage {
                        let base = if stage > 1 {
                            role.strip_suffix(&format!("Stage{stage}")).unwrap_or(&role)
                        } else {
                            &role
                        };
                        format!("{base}Stage{}", stage + 1)
                    } else {
                        role
                    };
                    pending.push((
                        *result,
                        role,
                        stage + 1,
                        if nested_stage { "Callback" } else { neutral },
                    ));
                }
                ValueUse::Function { domain, result, .. } => {
                    pending.push((*domain, format!("{role}Input"), 1, "Callback"));
                    pending.push((*result, format!("{role}Result"), 1, "Result"));
                }
                ValueUse::Product { left, right } | ValueUse::Sum { left, right } => {
                    let field = if matches!(values.use_at(id), ValueUse::Product { .. }) {
                        "Field"
                    } else {
                        "Arm"
                    };
                    pending.push((*left, format!("{role}{field}1"), 1, "Callback"));
                    pending.push((*right, format!("{role}{field}2"), 1, "Callback"));
                }
                ValueUse::Apply { constructor, args } => {
                    pending.push((*constructor, format!("{role}Constructor"), 1, "Callback"));
                    for (i, arg) in args.iter().enumerate() {
                        pending.push((*arg, format!("{role}TypeArg{}", i + 1), 1, "Callback"));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn allocate(
        &self,
        previous: &BTreeMap<String, String>,
        holder: &str,
    ) -> BTreeMap<String, String> {
        let limit = 255 - "Shapes$$.class".len() - holder.len();
        let mut active = BTreeMap::new();
        for (id, contexts) in &self.contexts {
            let (_, first, role) = contexts
                .first()
                .expect("a public callback has a naming context");
            let preferred = if contexts.len() == 1 {
                first.as_str()
            } else if contexts.iter().all(|(_, _, other)| other == role) {
                *role
            } else {
                "Callback"
            };
            active.insert(
                id.clone(),
                PublicNameClaim {
                    id: id.clone(),
                    scope: "java-callbacks".into(),
                    preferred: preferred[..preferred.len().min(limit)].to_owned(),
                    is_source: false,
                    is_module: false,
                    forbidden_keys: Default::default(),
                },
            );
        }
        let mut assigned = previous
            .iter()
            .filter(|(id, _)| active.contains_key(*id))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let reserved = ["Shapes".to_ascii_lowercase(), holder.to_ascii_lowercase()]
            .into_iter()
            .collect();
        let exhausted = allocate_public_name_epoch(
            &active,
            &mut assigned,
            &reserved,
            &str::to_ascii_lowercase,
            |claim, i| super::naming::class_name_fallback(&claim.preferred, i, limit),
        );
        assert!(
            exhausted.is_empty(),
            "the root callback holder has room for Java identifiers"
        );
        assigned
    }
}
