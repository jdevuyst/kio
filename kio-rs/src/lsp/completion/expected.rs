//! The expected type belongs to the enclosing checking position. A name at
//! that position can be replaced even if it is unresolved or has the wrong type.

use crate::ast::{
    BlockExposure, CallArg, CallStage, Expr, Item, Meta, Module, NeutralBlock, NeutralItem, NodeId,
    OpChainKind, ParamPattern, PathSegment, SignatureGroupRef, Type, UfcsFlavor,
};
use crate::pass::parser::{self, CursorSlot, ToolingProbe};
use crate::scope_walk::{Candidate, CandidateOrigin};
use crate::span::Span;

use super::eligibility::{CompletionTypes, TypeEvidence as Ty};

mod operator;

pub(super) struct ExpectedValue {
    result: Ty,
    written_blocks: Option<Vec<Option<String>>>,
    // The outermost written application is encountered first in the syntax tree.
    stages: Vec<Stage>,
    numbered: Vec<NumberedInput>,
}

struct NumberedInput {
    stem: PathSegment,
    slot_count: usize,
    retained_max: usize,
    input: Ty,
}

enum Stage {
    Types(Vec<Type>),
    Value(Ty),
}

impl Stage {
    fn with_result(&self, result: Ty) -> Ty {
        match self {
            Stage::Types(types) => types.iter().fold(result, |ty, _| Ty::Forall(Box::new(ty))),
            Stage::Value(packet) => Ty::Function(Box::new(packet.clone()), Box::new(result)),
        }
    }
}

impl ExpectedValue {
    fn value(result: Ty) -> Self {
        Self {
            result,
            written_blocks: None,
            stages: Vec::new(),
            numbered: Vec::new(),
        }
    }

    pub(super) fn has_application(&self) -> bool {
        !self.stages.is_empty()
    }

    pub(super) fn written_block_labels(&self) -> Option<&[Option<String>]> {
        self.written_blocks.as_deref()
    }

    pub(super) fn accepts_block_snippet(&self, mut candidate: &Ty) -> bool {
        // The scaffold supplies one value stage. Its editable prefix can
        // supply earlier stages; a macro may return another callable.
        loop {
            match candidate {
                Ty::Forall(body) => candidate = body,
                Ty::Function(_, ret) if ret.may_match(&self.result) => return true,
                Ty::Function(_, ret) => candidate = ret,
                Ty::Unknown => return true,
                _ => return false,
            }
        }
    }

    pub(super) fn numbered_type(&self, candidate: &Candidate) -> Option<&Ty> {
        let (CandidateOrigin::NumberedBinding(span) | CandidateOrigin::Placeholder(span)) =
            candidate.origin
        else {
            return None;
        };
        let family = self.numbered.iter().find(|f| f.stem.span == span)?;
        let index = candidate
            .label
            .strip_prefix(&family.stem.name)?
            .parse::<usize>()
            .ok()?;
        if !(1..=family.slot_count).contains(&index) {
            return None;
        }
        let mut tail = &family.input;
        for _ in 1..index {
            let Ty::Product(_, right) = tail else {
                return None;
            };
            tail = right;
        }
        // The highest reference left after replacement owns the whole tail.
        if index < family.retained_max {
            let Ty::Product(left, _) = tail else {
                return None;
            };
            tail = left;
        }
        Some(tail)
    }

    pub(super) fn accepts(
        &self,
        types: &CompletionTypes<'_, '_>,
        candidate: Option<&Type>,
        slot: Option<&Ty>,
    ) -> bool {
        let raw = slot
            .cloned()
            .unwrap_or_else(|| types.applied(candidate, &[]));
        let mut current = &raw;
        let mut stages = self.stages.iter().rev().peekable();
        let mut explicit = Vec::new();
        while let Some(Stage::Types(types)) = stages.peek() {
            for ty in types {
                match current {
                    Ty::Forall(body) => current = body,
                    Ty::Unknown => return true,
                    _ => return false,
                }
                explicit.push(ty);
            }
            stages.next();
        }
        let specialized;
        if !explicit.is_empty() {
            specialized = types.applied(candidate, &explicit);
            current = &specialized;
        }
        if let Some(Stage::Value(packet)) = stages.peek()
            && matches!(current, Ty::Forall(_))
        {
            // Following written groups constrain the result of this application.
            let result = self.stages[..stages.len() - 1]
                .iter()
                .fold(self.result.clone(), |result, stage| {
                    stage.with_result(result)
                });
            if !types.allows_generic_call(candidate, &explicit, packet, &result) {
                return false;
            }
        }
        for stage in stages {
            match stage {
                Stage::Types(types) => {
                    for _ in types {
                        match current {
                            Ty::Forall(body) => current = body,
                            Ty::Unknown => return true,
                            _ => return false,
                        }
                    }
                }
                Stage::Value(packet) => {
                    while let Ty::Forall(body) = current {
                        current = body;
                    }
                    match current {
                        Ty::Function(domain, result) if packet.may_match(domain) => {
                            current = result
                        }
                        Ty::Unknown => return true,
                        _ => return false,
                    }
                }
            }
        }
        current.may_match(&self.result)
    }

    fn shape(self) -> Ty {
        self.stages
            .iter()
            .fold(self.result, |result, stage| stage.with_result(result))
    }
}

pub(super) fn at_cursor(
    probe: &ToolingProbe<'_>,
    module: &Module,
    types: &CompletionTypes<'_, '_>,
) -> Option<ExpectedValue> {
    let cursor = probe.facts.cursor.as_ref()?;
    if cursor.slot != CursorSlot::Value || probe.facts.suppression.is_some() {
        return None;
    }
    let atom = cursor.atom.replacement;
    let query = Query {
        atom,
        types,
        replaced: probe.source.get(atom.start as usize..atom.end as usize),
        unshifted: u32::MAX,
    };
    if let Some(goal) = query.module(module) {
        return Some(goal);
    }

    // A missing operand has no expression node. Reparse this one hole with an
    // ordinary name; lookup still uses the real overlay and its lexical scope.
    let mut source = probe.source.to_owned();
    let empty = atom.start == atom.end;
    if empty {
        source.insert(atom.start as usize, 'x');
    }
    let at_eof = probe.source.get(atom.end as usize..)?.trim().is_empty();
    if at_eof {
        use crate::pass::tree_skeleton::{GroupKind, SkeletonNode};
        let skeleton = parser::parse_tree_skeleton(&source).ok()?;
        let mut nodes = &skeleton.children;
        let mut closers = Vec::new();
        while let Some(SkeletonNode::Group {
            kind,
            children,
            close: None,
            ..
        }) = nodes.last()
        {
            closers.push(match kind {
                GroupKind::Paren => ')',
                GroupKind::Square => ']',
                GroupKind::Brace => '}',
            });
            nodes = children;
        }
        source.extend(closers.into_iter().rev());
    } else if !empty {
        return None;
    }
    let recovered = parser::parse(&source).ok()?;
    Query {
        atom: Span::new(atom.start, atom.end + u32::from(empty)),
        replaced: None,
        unshifted: if empty { atom.start } else { u32::MAX },
        types,
    }
    .module(&recovered)
}

struct Query<'a, 'b, 's> {
    atom: Span,
    replaced: Option<&'a str>,
    types: &'a CompletionTypes<'b, 's>,
    unshifted: u32,
}

impl Query<'_, '_, '_> {
    fn contains(&self, span: Span) -> bool {
        span.start <= self.atom.start && self.atom.end <= span.end
    }

    fn expression(&self, expr: &Expr) -> Ty {
        if expr.span().end <= self.unshifted {
            self.types.expression(expr)
        } else if self.unshifted < expr.span().start {
            self.types.expression_after_insert(expr)
        } else {
            Ty::Unknown
        }
    }

    // The candidate itself supplies no evidence about its replacement. A
    // written tuple can still contribute the shapes of its other components.
    fn masked_argument(&self, expr: &Expr) -> Ty {
        if !self.contains(expr.span()) {
            return self.expression(expr);
        }
        match expr {
            Expr::Tuple { items, .. } => {
                Ty::packet(items.iter().map(|item| self.masked_argument(item)))
            }
            _ => Ty::Unknown,
        }
    }

    fn module(&self, module: &Module) -> Option<ExpectedValue> {
        let item = module
            .items
            .iter()
            .find(|item| self.contains(item.span()))?;
        match item {
            Item::FnDef(f) => {
                self.walk(&f.body, ExpectedValue::value(self.types.annotation(&f.ret)))
            }
            Item::RecGroup(group, _) => group.members.iter().find_map(|f| {
                self.contains(f.body.span())
                    .then(|| self.types.annotation(&f.ret))
                    .and_then(|ty| self.walk(&f.body, ExpectedValue::value(ty)))
            }),
            Item::Equiv(e, _) => e.terms.iter().find_map(|term| self.unknown(&term.body)),
            _ => None,
        }
    }

    fn unknown(&self, expr: &Expr) -> Option<ExpectedValue> {
        self.walk(expr, ExpectedValue::value(Ty::Unknown))
    }

    fn binding(&self, ty: Option<&Type>, pattern: Option<&ParamPattern>) -> Ty {
        let outer = pattern.map(ParamPattern::outer_type);
        ty.or(outer.as_ref())
            .filter(|ty| !crate::pass::typecheck_core::type_contains_infer(ty))
            .map_or(Ty::Unknown, |ty| self.types.annotation(ty))
    }

    fn numbered_input(
        &self,
        stem: &PathSegment,
        slot_count: usize,
        body: &Expr,
        input: Ty,
    ) -> Option<NumberedInput> {
        // A recovered operand may have changed reference ownership.
        let replaced = self.replaced?;
        if slot_count == 0 || matches!(input, Ty::Unknown) {
            return None;
        }
        let retained_max = if replaced == format!("{}{slot_count}", stem.name) {
            // Only replacing the highest index can shrink the family. Ask
            // the source classifier which other unshadowed uses remain.
            let mut body = body.clone();
            let refs = crate::pass::placeholder::classify(&stem.name, &mut body, stem.span).ok()?;
            if refs.slot_count != slot_count {
                return None;
            }
            refs.occurrences
                .into_iter()
                .filter(|(path, _)| path.span != self.atom)
                .map(|(_, index)| index as usize)
                .max()
                .unwrap_or(0)
        } else {
            slot_count
        };
        Some(NumberedInput {
            stem: stem.clone(),
            slot_count,
            retained_max,
            input,
        })
    }

    fn walk(&self, expr: &Expr, goal: ExpectedValue) -> Option<ExpectedValue> {
        if !self.contains(expr.span()) {
            // A projected thunk let keeps the span of its written binding.
            // The continuation retains its own source span after the semicolon.
            return match expr {
                Expr::Let { body, .. } => self.walk(body, goal),
                _ => None,
            };
        }
        match expr {
            Expr::Path { segments, .. } => segments
                .last()
                .filter(|leaf| self.contains(leaf.span))
                .map(|_| goal),
            Expr::Let {
                value, ty, pattern, ..
            } if self.contains(value.span()) => self.walk(
                value,
                ExpectedValue::value(self.binding(ty.as_ref(), pattern.as_ref())),
            ),
            Expr::Seq { value, .. } if self.contains(value.span()) => {
                self.walk(value, ExpectedValue::value(Ty::Unit))
            }
            Expr::Let {
                body,
                pattern,
                value,
                ..
            } => {
                let mut leaf = self.walk(body, goal)?;
                if let Some(pattern) = pattern
                    && let Some(binding) = &pattern.numbered
                    && !binding.classified
                    && let Some(input) = self.numbered_input(
                        &binding.stem,
                        pattern.elems.len(),
                        body,
                        self.expression(value),
                    )
                {
                    leaf.numbered.push(input);
                }
                Some(leaf)
            }
            Expr::Seq { body, .. } => self.walk(body, goal),
            Expr::FnExpr {
                body, sig, ret_ty, ..
            } => {
                let ty = ret_ty
                    .as_ref()
                    .filter(|ty| !matches!(ty, Type::Infer { .. }))
                    .map_or_else(
                        || {
                            sig.canonical_group_refs()
                                .fold(goal.shape(), |ty, group| match group {
                                    SignatureGroupRef::Type(params) => {
                                        params.iter().fold(ty, |ty, _| match ty {
                                            Ty::Forall(body) => *body,
                                            _ => Ty::Unknown,
                                        })
                                    }
                                    SignatureGroupRef::Value(_) => ty.result(),
                                })
                        },
                        |ty| self.types.annotation(ty),
                    );
                self.walk(body, ExpectedValue::value(ty))
            }
            Expr::FnPlaceholder {
                body, stem, state, ..
            } => {
                let shape = goal.shape();
                let mut leaf = self.walk(body, ExpectedValue::value(shape.result()))?;
                if let crate::ast::PlaceholderState::Source { slot_count } = state
                    && let Some(input) =
                        self.numbered_input(stem, *slot_count, body, shape.domain())
                {
                    leaf.numbered.push(input);
                }
                Some(leaf)
            }
            Expr::Call { callee, args, .. } => self.call(callee, args, None, expr.span(), goal),
            Expr::Ufcs {
                receiver,
                callee,
                args,
                flavor,
                ..
            } => self.call(callee, args, Some((receiver, *flavor)), expr.span(), goal),
            Expr::Tuple { items, .. } => self.components(items.iter().collect(), goal.shape()),
            Expr::ComptimeLiteral { proof, .. } => self.unknown(proof),
            Expr::BlockCall {
                head,
                prefix,
                blocks,
                ..
            } if self.contains(head.span) => {
                // The final prefix packet, when present, shares its one
                // value stage with the projections of the trailing blocks.
                let mut goal = goal;
                let prefix_packet = |stage: &CallStage| {
                    Ty::packet(stage.args.iter().filter_map(|arg| match arg {
                        CallArg::Value(value) => Some(self.expression(value)),
                        CallArg::Type(_) => None,
                    }))
                };
                let projections = blocks.iter().map(|_| Ty::Unknown);
                if let Some((last, earlier)) = prefix.split_last() {
                    goal.stages.push(Stage::Value(Ty::packet(
                        std::iter::once(prefix_packet(last)).chain(projections),
                    )));
                    goal.stages.extend(
                        earlier
                            .iter()
                            .rev()
                            .map(|stage| Stage::Value(prefix_packet(stage))),
                    );
                } else {
                    goal.stages.push(Stage::Value(Ty::packet(projections)));
                }
                goal.written_blocks = Some(
                    blocks
                        .iter()
                        .map(|block| block.label.as_ref().map(|label| label.name.clone()))
                        .collect(),
                );
                Some(goal)
            }
            Expr::BlockCall {
                head,
                prefix,
                blocks,
                id,
                ..
            } => {
                if let Some((application, initializer)) =
                    self.project_block_call(head, prefix, blocks, *id, expr.span())
                {
                    if let Some(value) = initializer {
                        let required =
                            self.types
                                .sequence_source(&application, &goal.shape(), self.unshifted);
                        return self.walk(value, ExpectedValue::value(required));
                    }
                    return self.walk(&application, goal);
                }
                self.stages(prefix).or_else(|| {
                    blocks
                        .iter()
                        .flat_map(|block| &block.items)
                        .find_map(|item| {
                            let value = item.value();
                            if !self.contains(value.span()) {
                                return None;
                            }
                            let ty = match item {
                                NeutralItem::Binding {
                                    ty,
                                    pattern,
                                    bind: false,
                                    ..
                                } => self.binding(ty.as_ref(), pattern.as_ref()),
                                _ => Ty::Unknown,
                            };
                            self.walk(value, ExpectedValue::value(ty))
                        })
                })
            }
            Expr::RecCall { stages, .. } | Expr::UserMacro { stages, .. } => self.stages(stages),
            Expr::OpChain { kind, .. } => {
                if let Some(expected) = self.operator(expr, kind, goal.shape()) {
                    return Some(expected);
                }
                let values = match kind {
                    OpChainKind::Normal { slots, .. } => slots,
                    OpChainKind::Variadic { elements, .. } => elements,
                };
                values.iter().find_map(|expr| self.unknown(expr))
            }
            _ => None,
        }
    }

    fn project_block_call<'e>(
        &self,
        head: &PathSegment,
        prefix: &[CallStage],
        blocks: &'e [NeutralBlock],
        id: NodeId,
        span: Span,
    ) -> Option<(Expr, Option<&'e Expr>)> {
        use crate::pass::block_projection::{project_block, take_block_prefix};
        let offset = head.span.start - u32::from(self.unshifted < head.span.start);
        let header = self.types.block_header(head.as_str(), offset)?;
        if blocks.len() != header.blocks.len() {
            return None;
        }
        let mut stages = prefix.to_vec();
        // A UFCS receiver can lie outside its written parentheses. Give a
        // synthesized packet the span of the selected operand, so disjoint
        // prefix and block operands retain their own cursor positions.
        for stage in &mut stages {
            stage.meta.span = stage
                .args
                .iter()
                .find_map(|arg| match arg {
                    CallArg::Value(value) if self.contains(value.span()) => Some(value.span()),
                    _ => None,
                })
                .unwrap_or(head.span);
        }
        let (_, mut packet) = take_block_prefix(&mut stages, span);
        let mut initializer = None;
        for (index, (block, (exposure, label))) in blocks.iter().zip(&header.blocks).enumerate() {
            if block.label.as_ref().map(PathSegment::as_str) != label.as_deref() {
                return None;
            }
            let mut projected = block.clone();
            if *exposure == BlockExposure::Sequence
                && self.contains(Span::new(block.open.start, block.close.end))
            {
                let (item, source) =
                    block
                        .items
                        .iter()
                        .enumerate()
                        .find_map(|(i, item)| match item {
                            NeutralItem::Binding {
                                bind: true, value, ..
                            } if self.contains(value.span()) => Some((i, value)),
                            _ => None,
                        })?;
                let NeutralItem::Binding { value, .. } = &mut projected.items[item] else {
                    unreachable!("selected the binding from the same block")
                };
                *value = super::eligibility::sequence::source_hole(source.span());
                initializer = Some(source);
            }
            let value = project_block(projected, *exposure, id, index).ok()?;
            packet.args.push(CallArg::Value(value));
        }
        let mut callee = Expr::Path {
            occurrence: Default::default(),
            segments: vec![head.clone()],
            meta: Meta::new(head.span),
            ext: (),
        };
        for stage in stages {
            let span = if self.contains(callee.span()) {
                callee.span()
            } else {
                stage.meta.span
            };
            callee = Expr::synth_call(callee, stage.args, span);
        }
        Some((Expr::synth_call(callee, packet.args, span), initializer))
    }

    fn call(
        &self,
        callee: &Expr,
        args: &[CallArg],
        receiver: Option<(&Expr, UfcsFlavor)>,
        span: Span,
        mut goal: ExpectedValue,
    ) -> Option<ExpectedValue> {
        let mut values: Vec<_> = args
            .iter()
            .filter_map(|arg| match arg {
                CallArg::Value(value) => Some(value),
                CallArg::Type(_) => None,
            })
            .collect();
        if let Some((receiver, flavor)) = receiver {
            flavor.insert_receiver(&mut values, receiver);
        }
        if self.contains(callee.span()) {
            let stage = if values.is_empty() && !args.is_empty() {
                Stage::Types(
                    args.iter()
                        .filter_map(|arg| match arg {
                            CallArg::Type(ty) => Some(ty.clone()),
                            CallArg::Value(_) => None,
                        })
                        .collect(),
                )
            } else {
                Stage::Value(Ty::packet(
                    values.iter().map(|value| self.expression(value)),
                ))
            };
            goal.stages.push(stage);
            return self.walk(callee, goal);
        }
        let empty_slot = args.is_empty()
            && receiver.is_none()
            && self.atom.start == self.atom.end
            && callee.span().end < self.atom.start
            && self.atom.start < span.end;
        let callee_type = self.expression(callee);
        let domain = if matches!(callee_type, Ty::Forall(_)) {
            let arguments = if empty_slot {
                Ty::Unknown
            } else {
                Ty::packet(values.iter().map(|value| self.masked_argument(value)))
            };
            if self.unshifted < callee.span().start {
                self.types
                    .constrained_domain_after_insert(callee, &arguments, &goal.shape())
            } else {
                self.types
                    .constrained_domain(callee, &arguments, &goal.shape())
            }
        } else {
            callee_type.domain()
        };
        if empty_slot {
            return Some(ExpectedValue::value(domain));
        }
        self.components(values, domain)
    }

    fn components(&self, values: Vec<&Expr>, mut tail: Ty) -> Option<ExpectedValue> {
        let index = values
            .iter()
            .position(|value| self.contains(value.span()))?;
        for _ in 0..index {
            tail = match tail {
                Ty::Product(_, right) => *right,
                _ => Ty::Unknown,
            };
        }
        if index + 1 < values.len() {
            tail = match tail {
                Ty::Product(left, _) => *left,
                _ => Ty::Unknown,
            };
        }
        self.walk(values[index], ExpectedValue::value(tail))
    }

    fn stages(&self, stages: &[CallStage]) -> Option<ExpectedValue> {
        stages
            .iter()
            .flat_map(|stage| &stage.args)
            .find_map(|arg| match arg {
                CallArg::Value(value) => self.unknown(value),
                CallArg::Type(_) => None,
            })
    }
}
