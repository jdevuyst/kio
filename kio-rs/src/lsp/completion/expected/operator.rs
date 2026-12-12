use super::*;
use std::collections::HashMap;

type HandlerSchemes = HashMap<Vec<String>, Option<Type>>;

enum NodeKind<'a> {
    Source(&'a Expr),
    Delayed(Box<Node<'a>>),
    Call {
        scheme: Option<&'a Type>,
        args: Vec<Node<'a>>,
    },
}

struct Node<'a> {
    kind: NodeKind<'a>,
    shape: Ty,
    selected: bool,
    span: Span,
}

impl Query<'_, '_, '_> {
    pub(super) fn operator(
        &self,
        expr: &Expr,
        kind: &OpChainKind,
        result: Ty,
    ) -> Option<ExpectedValue> {
        let operands = match kind {
            OpChainKind::Normal { slots, .. } => slots,
            OpChainKind::Variadic { elements, .. } => elements,
        };
        let plan = self.types.operator_fold(expr)?;
        let by_span = operands.iter().map(|e| (e.span(), e)).collect();
        let schemes = plan
            .targets
            .into_iter()
            .map(|(path, target)| (path, self.types.operator_scheme(&target, expr.span())))
            .collect();
        let node = self.operator_node(&schemes, &plan.expr, &by_span)?;
        self.operand_goal(&node, result)
    }

    fn operator_node<'a>(
        &self,
        schemes: &'a HandlerSchemes,
        expr: &Expr,
        sources: &HashMap<Span, &'a Expr>,
    ) -> Option<Node<'a>> {
        let span = expr.span();
        let (kind, shape, selected) = match expr {
            Expr::Unit { .. } => {
                let source = *sources.get(&span)?;
                (
                    NodeKind::Source(source),
                    self.masked_argument(source),
                    self.contains(span),
                )
            }
            Expr::FnExpr { body, .. } => {
                let inner = self.operator_node(schemes, body, sources)?;
                let ty = Ty::Function(Box::new(Ty::Unit), Box::new(inner.shape.clone()));
                let selected = inner.selected;
                (NodeKind::Delayed(Box::new(inner)), ty, selected)
            }
            Expr::Call { callee, args, .. } => {
                let Expr::Path { segments, .. } = callee.as_ref() else {
                    return None;
                };
                return self.operator_call(
                    schemes,
                    segments.iter().map(|s| s.name.clone()).collect(),
                    args,
                    sources,
                    span,
                );
            }
            Expr::UserMacro { name, stages, .. } => {
                let [stage] = stages.as_slice() else {
                    return None;
                };
                return self.operator_call(schemes, vec![name.clone()], &stage.args, sources, span);
            }
            _ => return None,
        };
        Some(Node {
            kind,
            shape,
            selected,
            span,
        })
    }

    fn operator_call<'a>(
        &self,
        schemes: &'a HandlerSchemes,
        path: Vec<String>,
        arguments: &[CallArg],
        sources: &HashMap<Span, &'a Expr>,
        span: Span,
    ) -> Option<Node<'a>> {
        let scheme = schemes.get(&path)?.as_ref();
        let args = arguments
            .iter()
            .map(|arg| match arg {
                CallArg::Value(e) => self.operator_node(schemes, e, sources),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let selected = args.iter().any(|arg| arg.selected);
        let shape = self.types.operator_layer(
            scheme,
            Ty::packet(args.iter().map(|arg| arg.shape.clone())),
            &Ty::Unknown,
            span,
            false,
        );
        Some(Node {
            kind: NodeKind::Call { scheme, args },
            shape,
            selected,
            span,
        })
    }

    fn operand_goal(&self, node: &Node<'_>, goal: Ty) -> Option<ExpectedValue> {
        if !node.selected {
            return None;
        }
        match &node.kind {
            NodeKind::Source(value) => self.walk(value, ExpectedValue::value(goal)),
            NodeKind::Delayed(body) => self.operand_goal(body, goal.result()),
            NodeKind::Call { scheme, args } => {
                let mut domain = self.types.operator_layer(
                    *scheme,
                    Ty::packet(args.iter().map(|arg| arg.shape.clone())),
                    &goal,
                    node.span,
                    true,
                );
                for (i, arg) in args.iter().enumerate() {
                    if i + 1 == args.len() {
                        return self.operand_goal(arg, domain);
                    }
                    let (first, rest) = match domain {
                        Ty::Product(a, b) => (*a, *b),
                        _ => (Ty::Unknown, Ty::Unknown),
                    };
                    if arg.selected {
                        return self.operand_goal(arg, first);
                    }
                    domain = rest;
                }
                None
            }
        }
    }
}
