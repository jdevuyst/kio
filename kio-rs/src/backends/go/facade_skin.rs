//! Statement-oriented Go conversion over prepared boundary facades.
//!
//! This module consumes only contextual [`super::facade`] cursors and opaque
//! live execution capabilities. Public type spellings, structural fields, sum
//! cases, constructors, and nominal carriers stay owned by the facade. A
//! declaration head's ABI partition remains inside its live capability, while
//! a nested function's partition comes from its effective live view.
//!
//! Callable declaration binders are consumed before a live cursor is minted.
//! A nested `Forall` view is itself proof of the paired invocation action, so
//! neither path accepts a detached action or reconstructs one from a type.
//!
//! Every conversion writes its work into the caller's statement block and
//! returns one fresh local. This keeps source evaluation single-shot and
//! preserves left-to-right conversion order without rebuilding expression
//! trees from immediately-invoked closures.

use std::fmt;

use crate::backends::boundary_facade::{CallableSourceParamAdapter, CallableValueStageLayout};
use crate::backends::skin::FfiDir;

use super::facade::{
    GoFacadeError, GoForallUse, GoFunctionUse, GoLiveFacadeUseRef, GoLiveFacadeUseView,
    GoLiveTypeHeadStage, GoLiveValueHeadStage, GoLiveValueSourceGroup, GoLiveValueSourceGroupView,
    GoProductUse, GoPublicParameter, GoRoleAdapter, GoSumUse,
};

const ERASED_TYPE: &str = "any";
const UNIT_TYPE: &str = "Unit";

/// Statement operations the facade converter needs from a Go function body.
///
/// Implementations retain indentation and lexical ownership. `line` must
/// indent every line in a multiline fragment, while `open` writes its header
/// plus the opening brace and enters the block.
pub(crate) trait GoStatementSink {
    fn line(&mut self, source: &str);
    fn open(&mut self, header: &str);
    fn indent(&mut self);
    fn dedent(&mut self);
    fn close(&mut self);
}

/// Capture-proof fresh Go value names for one generated function.
///
/// The implementation must return a distinct valid identifier on every call,
/// from the backend's generated-only class outside the image of legal Kio
/// binders. `class` is diagnostic grouping only and cannot be a semantic name.
pub(crate) trait GoFreshNames {
    fn fresh(&mut self, class: &'static str) -> String;
    fn host_expression(&self) -> &str;

    fn role_host_expression(&self, _adapter: &GoRoleAdapter, _direction: FfiDir) -> String {
        self.host_expression().to_owned()
    }

    fn child_conversion(
        &mut self,
        _cursor: &GoLiveFacadeUseRef<'_, '_>,
        _expression: &str,
        _direction: FfiDir,
    ) -> Option<String> {
        None
    }
}

/// Failure to render one prepared live boundary conversion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GoFacadeSkinError {
    message: String,
}

impl GoFacadeSkinError {
    fn invariant(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for GoFacadeSkinError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for GoFacadeSkinError {}

impl From<GoFacadeError> for GoFacadeSkinError {
    fn from(error: GoFacadeError) -> Self {
        Self::invariant(error.to_string())
    }
}

/// A value cursor or a source-grouped product already paired with its live
/// semantic slots. Both use the ordinary converter; the Value helpers add
/// storage, not another type interpretation.
pub(crate) enum GoValueView<'view, 'site, 'source> {
    Host(&'view super::facade::GoHostPreparation<'view>),
    Value(&'view GoLiveFacadeUseRef<'site, 'source>),
    Product(
        &'view GoProductUse<'site, 'source>,
        &'view [GoLiveFacadeUseRef<'site, 'source>],
    ),
}

pub(crate) struct GoValueViewChild<'site, 'source> {
    pub(crate) cursor: GoLiveFacadeUseRef<'site, 'source>,
    pub(crate) spelling: String,
    pub(crate) type_arguments: String,
}

impl GoValueView<'_, '_, '_> {
    pub(crate) fn index_parameters(&self) -> Result<Vec<(String, String)>, GoFacadeSkinError> {
        Ok(match self {
            Self::Host(host) => host.indices.clone(),
            Self::Value(value) => value.semantic().index_parameters()?,
            Self::Product(_, fields) => {
                let mut parameters = std::collections::BTreeMap::new();
                for field in *fields {
                    parameters.extend(field.semantic().index_parameters()?);
                }
                parameters.into_iter().collect()
            }
        })
    }
    fn index_type(&self) -> Result<Option<String>, GoFacadeSkinError> {
        Ok(match self {
            Self::Host(host) => Some(host.index_type.clone()),
            Self::Value(value) => value.semantic().index_type()?,
            Self::Product(product, _) => product.index_type()?,
        }
        .map(|index| index.to_string()))
    }
    fn boundary_type(&self) -> Result<String, GoFacadeSkinError> {
        Ok(match self {
            Self::Host(host) => host.boundary_type.to_string(),
            Self::Value(value) => value.boundary_type()?.to_string(),
            Self::Product(product, _) => product.boundary_type().to_string(),
        })
    }

    fn convert(
        &self,
        expression: &str,
        direction: FfiDir,
        statements: &mut GoSourceBlock,
        names: &mut ValueViewNames<'_, '_, '_>,
    ) -> Result<String, GoFacadeSkinError> {
        match self {
            Self::Host(host) => Ok(match (host.carrier, direction) {
                (Some(carrier), FfiDir::In) => carrier.render_in(expression),
                (Some(carrier), FfiDir::Out) => {
                    carrier.render_out(&host.boundary_type, expression, names.host_expression())
                }
                (None, _) => convert_exact_leaf(
                    host.boundary_type.as_str(),
                    host.role_adapter,
                    expression,
                    direction,
                    names,
                ),
            }),
            // Render this root itself; only its child conversions dispatch
            // to already-selected views, so no root can call itself.
            Self::Value(value) => {
                convert_unmaterialized(value, expression, direction, statements, names)
            }
            Self::Product(product, fields) => {
                convert_product(product, fields, expression, direction, statements, names)
            }
        }
    }
}

pub(crate) struct GoViewConverter {
    pub(crate) name: String,
    pub(crate) source: String,
    pub(crate) dependencies: std::collections::BTreeSet<String>,
}

/// Emit effect-free native preparation and a typed native view. The static
/// converter receives the consuming instance; it never captures the instance
/// used to prepare the stored value. Only role operations actually selected
/// by this cursor demand an adapter from that instance.
pub(crate) fn render_value_view(
    view: GoValueView<'_, '_, '_>,
    children: &[GoValueViewChild<'_, '_>],
    spelling: &str,
    selector: Option<(&str, &str, &str)>,
    type_declaration: &str,
    type_arguments: &str,
) -> Result<(String, [GoViewConverter; 2]), GoFacadeSkinError> {
    let ty = view.boundary_type()?;
    let converter = format!("kioValue{spelling}IntoBody");
    let from_body = format!("kioValue{spelling}FromBody");
    let mut names = ValueViewNames::new(children);
    let mut input = GoSourceBlock::with_indent(1);
    input.line(&format!("native := kioNative[{ty}](value)"));
    let value = view.convert("native", FfiDir::In, &mut input, &mut names)?;
    input.line(&format!("return {value}"));

    let into_body = GoViewConverter {
        name: converter.clone(),
        source: format!(
            "\nfunc {converter}{type_declaration}(host any, value any) any {{\n{}}}\n",
            input.finish()
        ),
        dependencies: names.dependencies,
    };
    let mut names = ValueViewNames::new(children);
    let mut output = GoSourceBlock::with_indent(1);
    let value = view.convert("value", FfiDir::Out, &mut output, &mut names)?;
    output.line(&format!("return {value}"));
    let out_of_body = GoViewConverter {
        name: from_body.clone(),
        source: format!(
            "\nfunc {from_body}{type_declaration}(host any, value any) {ty} {{\n{}}}\n",
            output.finish()
        ),
        dependencies: names.dependencies,
    };
    let mut result = String::new();
    if let Some((method, receiver, method_parameters)) = selector {
        use std::fmt::Write as _;
        let index = view
            .index_type()?
            .expect("a selected Go View has an exact index");
        writeln!(
            result,
            "\nfunc (ns {receiver}) {method}{method_parameters}() View[{ty}, {index}] {{\n\treturn View[{ty}, {index}]{{host: ns.pkg.host, intoBody: {converter}{type_arguments}, fromBody: {from_body}{type_arguments}}}\n}}"
        )
        .expect("writing to String cannot fail");
    }
    Ok((result, [into_body, out_of_body]))
}

fn convert_exact_leaf(
    boundary_type: &str,
    role_adapter: Option<&GoRoleAdapter>,
    expression: &str,
    direction: FfiDir,
    names: &impl GoFreshNames,
) -> String {
    match (direction, role_adapter) {
        (FfiDir::In, Some(adapter)) => format!(
            "{}.{}({expression})",
            names.role_host_expression(adapter, direction),
            adapter.convert_in()
        ),
        (FfiDir::Out, Some(adapter)) => format!(
            "{}.{}(kioDeferredBodyValue({}, {expression}).({}))",
            names.role_host_expression(adapter, direction),
            adapter.convert_out(),
            names.host_expression(),
            adapter.internal_type()
        ),
        (FfiDir::In, None) => expression.to_owned(),
        (FfiDir::Out, None) => format!(
            "kioNative[{boundary_type}](kioDeferredBodyValue({}, {expression}))",
            names.host_expression()
        ),
    }
}

struct ValueViewNames<'children, 'site, 'source> {
    next: usize,
    children: &'children [GoValueViewChild<'site, 'source>],
    dependencies: std::collections::BTreeSet<String>,
}

impl<'children, 'site, 'source> ValueViewNames<'children, 'site, 'source> {
    fn new(children: &'children [GoValueViewChild<'site, 'source>]) -> Self {
        Self {
            next: 0,
            children,
            dependencies: Default::default(),
        }
    }
}

impl GoFreshNames for ValueViewNames<'_, '_, '_> {
    fn fresh(&mut self, class: &'static str) -> String {
        let name = format!("__kio_{class}{}", self.next);
        self.next += 1;
        name
    }

    fn host_expression(&self) -> &str {
        "host"
    }

    fn role_host_expression(&self, adapter: &GoRoleAdapter, direction: FfiDir) -> String {
        let (method, argument, result) = match direction {
            FfiDir::In => (
                adapter.convert_in(),
                adapter.boundary_type(),
                adapter.internal_type(),
            ),
            FfiDir::Out => (
                adapter.convert_out(),
                adapter.internal_type(),
                adapter.boundary_type(),
            ),
        };
        format!(
            "({}).(interface {{ {method}({argument}) {result} }})",
            self.host_expression()
        )
    }

    fn child_conversion(
        &mut self,
        cursor: &GoLiveFacadeUseRef<'_, '_>,
        expression: &str,
        direction: FfiDir,
    ) -> Option<String> {
        let child = self.children.iter().find(|child| {
            child
                .cursor
                .semantic()
                .same_conversion_use(cursor.semantic())
        })?;
        let suffix = match direction {
            FfiDir::In => "IntoBody",
            FfiDir::Out => "FromBody",
        };
        let name = format!("kioValue{}{suffix}", child.spelling);
        self.dependencies.insert(name.clone());
        Some(format!(
            "{name}{}(host, {expression})",
            child.type_arguments
        ))
    }
}

/// Convert one live contextual value between the typed facade and erased body.
///
/// `In` maps a typed host value to `any`; `Out` maps an erased body value to
/// the cursor's exact boundary type. The returned identifier owns the result,
/// and `expression` is evaluated exactly once by the emitted statements.
pub(crate) fn convert<S, N>(
    cursor: &GoLiveFacadeUseRef<'_, '_>,
    expression: &str,
    direction: FfiDir,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let boundary_type = cursor.boundary_type()?;
    let target_type = match direction {
        FfiDir::In => ERASED_TYPE,
        FfiDir::Out => boundary_type.as_str(),
    };
    let converted = if let Some(converted) = names.child_conversion(cursor, expression, direction) {
        converted
    } else {
        convert_unmaterialized(cursor, expression, direction, statements, names)?
    };
    Ok(materialize(
        statements,
        names,
        "facade_value",
        target_type,
        &converted,
    ))
}

/// Invoke one erased declaration-owned type stage.
///
/// A method value and a later erased closure use the same route: first capture
/// the callee as `any`, then assert and invoke exactly one nullary stage.
pub(crate) fn invoke_type_stage<S, N>(
    stage: &GoLiveTypeHeadStage<'_>,
    expression: &str,
    statements: &mut S,
    names: &mut N,
) -> String
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    stage.require_invoke_nullary();
    let callee = materialize(statements, names, "type_callee", ERASED_TYPE, expression);
    materialize(
        statements,
        names,
        "type_result",
        ERASED_TYPE,
        &format!(
            "kioDeferredBodyValue({}, {callee}).(func() any)()",
            names.host_expression()
        ),
    )
}

/// Apply one declaration-owned value stage to typed host arguments.
///
/// The callee and arguments are evaluated once in call order. Conversion then
/// proceeds `In` from left to right, and the capability's bound source groups map those
/// facade slots to the erased body's exact source-parameter ABI.
pub(crate) fn invoke_value_stage<S, N>(
    stage: &GoLiveValueHeadStage<'_, '_>,
    expression: &str,
    arguments: &[String],
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let parameters = stage.public_parameters()?;
    if parameters.len() != arguments.len() {
        return Err(GoFacadeSkinError::invariant(
            "Go public parameter count drift",
        ));
    }
    let callee = materialize(statements, names, "value_callee", ERASED_TYPE, expression);
    let arguments = parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| {
            Ok(materialize(
                statements,
                names,
                "value_argument",
                parameter.boundary_type()?.as_str(),
                argument,
            ))
        })
        .collect::<Result<Vec<_>, GoFacadeSkinError>>()?;
    let arguments = flatten_public_arguments(&parameters, &arguments)?;
    if arguments.len() != stage.slots().len() {
        return Err(GoFacadeSkinError::invariant(
            "Go facade value stage argument count disagrees with its paired slots",
        ));
    }
    let source_groups = stage.source_groups()?;
    let body_arguments =
        convert_live_value_arguments(&source_groups, &arguments, statements, names)?;
    let body_type = erased_function_type(source_groups.len());
    Ok(materialize(
        statements,
        names,
        "value_result",
        ERASED_TYPE,
        &format!(
            "kioDeferredBodyValue({}, {callee}).({body_type})({})",
            names.host_expression(),
            body_arguments.join(", ")
        ),
    ))
}

/// Project already-bound native parameters into the prepared semantic slots.
pub(crate) fn flatten_public_arguments(
    parameters: &[GoPublicParameter<'_, '_>],
    arguments: &[String],
) -> Result<Vec<String>, GoFacadeSkinError> {
    project_public_arguments(parameters, arguments, |argument, _, field| {
        format!("({argument}).{field}")
    })
}

fn project_public_arguments(
    parameters: &[GoPublicParameter<'_, '_>],
    arguments: &[String],
    field_expression: impl Fn(&str, usize, &str) -> String,
) -> Result<Vec<String>, GoFacadeSkinError> {
    if parameters.len() != arguments.len() {
        return Err(GoFacadeSkinError::invariant(
            "Go public parameter count drift",
        ));
    }
    let mut slots = Vec::new();
    for (parameter, argument) in parameters.iter().zip(arguments) {
        match parameter {
            GoPublicParameter::Value(_) => slots.push(argument.clone()),
            GoPublicParameter::Product(product) => {
                slots.extend(product.fields().iter().enumerate().map(|(index, field)| {
                    field_expression(argument, index, field.name().as_str())
                }));
            }
        }
    }
    Ok(slots)
}

/// Reuse the checked native parameters and body grouping for an opaque
/// callback whose public slots still carry abstract binders.
pub(crate) fn deferred_bound_arrow(
    function: &GoFunctionUse<'_, '_>,
    slots: &[GoLiveFacadeUseRef<'_, '_>],
    result: &GoLiveFacadeUseRef<'_, '_>,
    layout: &CallableValueStageLayout,
    expression: &str,
) -> Result<Option<String>, GoFacadeSkinError> {
    if result.bound_binder().is_none() || slots.iter().any(|slot| slot.bound_binder().is_none()) {
        return Ok(None);
    }
    validate_layout(layout, slots.len())?;
    let parameters = function.public_parameters()?;
    let args = (0..parameters.len())
        .map(|index| format!("args[{index}]"))
        .collect::<Vec<_>>();
    let slots = project_public_arguments(&parameters, &args, |argument, index, _| {
        format!("{argument}.Field({index})")
    })?;
    let slots = slots
        .iter()
        .map(|slot| defer_native_argument(&format!("{slot}.Interface()")))
        .collect::<Vec<_>>();
    let arguments = group_facade_slots(layout, &slots)?;
    let body_type = erased_function_type(layout.body_abi_arity());
    Ok(Some(format!(
        "kioMarkArrow(({expression}).({body_type}), func(inner any, args kioArrowArguments) any {{ return inner.({body_type})({}) }})",
        arguments.join(", ")
    )))
}

fn defer_native_argument(expression: &str) -> String {
    format!("kioDeferredNative({expression}, nil)")
}

/// Rebuild native product parameters from individually converted slot locals.
pub(crate) fn group_public_arguments(
    parameters: &[GoPublicParameter<'_, '_>],
    slots: &[String],
) -> Result<Vec<String>, GoFacadeSkinError> {
    let mut values = slots.iter();
    let mut arguments = Vec::with_capacity(parameters.len());
    for parameter in parameters {
        let argument = match parameter {
            GoPublicParameter::Value(_) => values
                .next()
                .cloned()
                .ok_or_else(|| GoFacadeSkinError::invariant("missing Go public slot"))?,
            GoPublicParameter::Product(product) => {
                let mut fields = Vec::with_capacity(product.fields().len());
                for field in product.fields() {
                    let value = values
                        .next()
                        .ok_or_else(|| GoFacadeSkinError::invariant("missing Go product slot"))?;
                    fields.push(format!("{}: {value}", field.name()));
                }
                format!("{}{{{}}}", product.boundary_type(), fields.join(", "))
            }
        };
        arguments.push(argument);
    }
    if values.next().is_some() {
        return Err(GoFacadeSkinError::invariant("unused Go public slot"));
    }
    Ok(arguments)
}

fn convert_live_value_arguments<S, N>(
    source_groups: &[GoLiveValueSourceGroup<'_, '_, '_>],
    arguments: &[String],
    statements: &mut S,
    names: &mut N,
) -> Result<Vec<String>, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let mut arguments = arguments.iter();
    let mut body_arguments = Vec::with_capacity(source_groups.len());
    for source_group in source_groups {
        let body_argument = match source_group.view() {
            GoLiveValueSourceGroupView::UnitValue => format!("{UNIT_TYPE}{{}}"),
            GoLiveValueSourceGroupView::Identity(slot) => {
                let argument = arguments.next().ok_or_else(|| {
                    GoFacadeSkinError::invariant(
                        "Go facade value stage exhausted its paired arguments",
                    )
                })?;
                convert(slot, argument, FfiDir::In, statements, names)?
            }
            GoLiveValueSourceGroupView::RightNest(slots) => {
                let mut converted = Vec::with_capacity(slots.len());
                for slot in slots {
                    let argument = arguments.next().ok_or_else(|| {
                        GoFacadeSkinError::invariant(
                            "Go facade value stage exhausted its paired arguments",
                        )
                    })?;
                    converted.push(convert(slot, argument, FfiDir::In, statements, names)?);
                }
                right_nest(&converted)?
            }
        };
        body_arguments.push(body_argument);
    }
    if arguments.next().is_some() {
        return Err(GoFacadeSkinError::invariant(
            "Go facade value stage left a paired argument unconsumed",
        ));
    }
    Ok(body_arguments)
}

fn convert_nested_function_arguments<S, N>(
    slots: &[GoLiveFacadeUseRef<'_, '_>],
    layout: &CallableValueStageLayout,
    arguments: &[String],
    statements: &mut S,
    names: &mut N,
) -> Result<Vec<String>, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    validate_layout(layout, slots.len())?;
    if arguments.len() != slots.len() {
        return Err(GoFacadeSkinError::invariant(
            "Go facade value stage argument count disagrees with its prepared slots",
        ));
    }

    let mut converted_slots = Vec::with_capacity(slots.len());
    for (slot, argument) in slots.iter().zip(arguments) {
        converted_slots.push(convert(slot, argument, FfiDir::In, statements, names)?);
    }
    group_facade_slots(layout, &converted_slots)
}

fn convert_unmaterialized<S, N>(
    cursor: &GoLiveFacadeUseRef<'_, '_>,
    expression: &str,
    direction: FfiDir,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    match cursor.view()? {
        GoLiveFacadeUseView::Unit => Ok(convert_exact_leaf(
            UNIT_TYPE, None, expression, direction, names,
        )),
        GoLiveFacadeUseView::Prepared { boundary_type } => Ok(match direction {
            FfiDir::In => format!(
                "({expression}).value.kioIntoBody({})",
                names.host_expression()
            ),
            FfiDir::Out => format!("{boundary_type}{{value: Value{{value: {expression}}}}}"),
        }),
        GoLiveFacadeUseView::Native { boundary_type } => Ok(match direction {
            FfiDir::In => defer_native_argument(expression),
            FfiDir::Out => format!(
                "kioDeferredNativeValue[{boundary_type}]({}, {expression})",
                names.host_expression()
            ),
        }),
        GoLiveFacadeUseView::Bottom | GoLiveFacadeUseView::Erased { .. } => Ok(match direction {
            FfiDir::In => format!("({expression}).kioIntoBody({})", names.host_expression()),
            FfiDir::Out => format!("Value{{value: {expression}}}"),
        }),
        GoLiveFacadeUseView::ExactHost {
            boundary_type,
            role_adapter,
        } => Ok(convert_exact_leaf(
            boundary_type.as_str(),
            role_adapter.as_ref(),
            expression,
            direction,
            names,
        )),
        GoLiveFacadeUseView::HostCarrier {
            boundary_type,
            carrier,
            ..
        } => Ok(match direction {
            FfiDir::In => carrier.render_in(expression),
            FfiDir::Out => carrier.render_out(&boundary_type, expression, names.host_expression()),
        }),
        GoLiveFacadeUseView::Carrier {
            boundary_type,
            carrier,
            ..
        } => Ok(match direction {
            FfiDir::In => carrier.render_in(expression),
            FfiDir::Out => carrier.render_out(&boundary_type, expression, names.host_expression()),
        }),
        GoLiveFacadeUseView::Transparent { payload, .. } => {
            convert(&payload, expression, direction, statements, names)
        }
        GoLiveFacadeUseView::Product { semantic, fields } => {
            convert_product(&semantic, &fields, expression, direction, statements, names)
        }
        GoLiveFacadeUseView::Sum { semantic, arms } => {
            convert_sum(&semantic, &arms, expression, direction, statements, names)
        }
        GoLiveFacadeUseView::Function {
            semantic,
            layout,
            slots,
            result,
        } => convert_function(
            &semantic, &slots, &result, layout, expression, direction, statements, names,
        ),
        GoLiveFacadeUseView::Forall { semantic, result } => {
            if semantic.selection().is_some() {
                convert_type_stage(&semantic, &result, expression, direction, names)
            } else {
                convert_forall(&result, expression, direction, statements, names)
            }
        }
    }
}

fn convert_product<S, N>(
    product: &GoProductUse<'_, '_>,
    fields: &[GoLiveFacadeUseRef<'_, '_>],
    expression: &str,
    direction: FfiDir,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    if product.fields().len() != fields.len() || fields.len() < 2 {
        return Err(GoFacadeSkinError::invariant(
            "Go facade product metadata has an invalid field inventory",
        ));
    }
    let source_type = match direction {
        FfiDir::In => product.boundary_type().as_str(),
        FfiDir::Out => ERASED_TYPE,
    };
    let source = materialize(statements, names, "product_source", source_type, expression);

    match direction {
        FfiDir::Out => {
            let slots = materialize(
                statements,
                names,
                "product_slots",
                "[]any",
                &format!(
                    "kioProductSlots({}, {source}, {})",
                    names.host_expression(),
                    fields.len()
                ),
            );
            let mut assignments = Vec::with_capacity(fields.len());
            for (index, (field, payload)) in product.fields().iter().zip(fields).enumerate() {
                let value = convert(
                    payload,
                    &format!("{slots}[{index}]"),
                    direction,
                    statements,
                    names,
                )?;
                assignments.push(format!("{}: {value}", field.name()));
            }
            Ok(format!(
                "{}{{{}}}",
                product.boundary_type(),
                assignments.join(", ")
            ))
        }
        FfiDir::In => {
            let mut values = Vec::with_capacity(fields.len());
            for (field, payload) in product.fields().iter().zip(fields) {
                values.push(convert(
                    payload,
                    &format!("{source}.{}", field.name()),
                    direction,
                    statements,
                    names,
                )?);
            }
            right_nest(&values)
        }
    }
}

fn convert_sum<S, N>(
    sum: &GoSumUse<'_, '_>,
    arms: &[GoLiveFacadeUseRef<'_, '_>],
    expression: &str,
    direction: FfiDir,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    if sum.arms().len() != arms.len() || arms.len() < 2 {
        return Err(GoFacadeSkinError::invariant(
            "Go facade sum metadata has an invalid arm inventory",
        ));
    }
    let row_alias = if sum.needs_local_row_alias() {
        let name = names.fresh("sum_row");
        statements.line(&format!("type {name} = {}", sum.row_alias()));
        super::facade::GoType::new(name)
    } else {
        sum.row_alias().clone()
    };
    let source_type = match direction {
        FfiDir::In => sum.boundary_type().as_str(),
        FfiDir::Out => ERASED_TYPE,
    };
    let source = materialize(statements, names, "sum_source", source_type, expression);
    let result_type = match direction {
        FfiDir::In => ERASED_TYPE,
        FfiDir::Out => sum.boundary_type().as_str(),
    };
    let result = declare(statements, names, "sum_result", result_type);

    match direction {
        FfiDir::Out => {
            let variant = names.fresh("sum_variant");
            let payload = names.fresh("sum_payload");
            statements.line(&format!(
                "{variant}, {payload} := kioSumPayload({}, {source}, {})",
                names.host_expression(),
                arms.len()
            ));
            statements.open(&format!("switch {variant}"));
            for (index, (arm, payload_cursor)) in sum.arms().iter().zip(arms).enumerate() {
                statements.line(&format!("case {index}:"));
                statements.indent();
                let converted = convert(payload_cursor, &payload, direction, statements, names)?;
                statements.line(&format!(
                    "{result} = {}",
                    arm.render_constructor(&row_alias, &converted)
                ));
                statements.dedent();
            }
            statements.line("default:");
            statements.indent();
            statements.line("panic(\"kio internal: invalid facade sum variant\")");
            statements.dedent();
            statements.close();
        }
        FfiDir::In => {
            let case_value = materialize(
                statements,
                names,
                "sum_case",
                "kioCaseMarker",
                &format!("{source}.Case()"),
            );
            let selected = names.fresh("sum_selected");
            statements.open(&format!("switch {selected} := {case_value}.(type)"));
            for (index, (arm, payload_cursor)) in sum.arms().iter().zip(arms).enumerate() {
                statements.line(&format!("case {}:", arm.case_type(&row_alias)));
                statements.indent();
                let selected_payload = materialize(
                    statements,
                    names,
                    "sum_selected_payload",
                    arm.payload_type().as_str(),
                    &format!("{selected}.{}()", arm.value_accessor()),
                );
                let converted = convert(
                    payload_cursor,
                    &selected_payload,
                    direction,
                    statements,
                    names,
                )?;
                statements.line(&format!(
                    "{result} = kioSumInject({converted}, {index}, {})",
                    arms.len()
                ));
                statements.dedent();
            }
            statements.line("default:");
            statements.indent();
            statements.line("panic(\"kio internal: foreign facade sum case\")");
            statements.dedent();
            statements.close();
        }
    }

    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn convert_function<S, N>(
    function: &GoFunctionUse<'_, '_>,
    slots: &[GoLiveFacadeUseRef<'_, '_>],
    result: &GoLiveFacadeUseRef<'_, '_>,
    layout: &CallableValueStageLayout,
    expression: &str,
    direction: FfiDir,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    if function.slots().len() != slots.len() {
        return Err(GoFacadeSkinError::invariant(
            "Go facade function metadata has misaligned semantic and live slots",
        ));
    }
    validate_layout(layout, slots.len())?;
    match direction {
        FfiDir::Out => function_out(
            function, slots, result, layout, expression, statements, names,
        ),
        FfiDir::In => function_in(
            function, slots, result, layout, expression, statements, names,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn function_out<S, N>(
    function: &GoFunctionUse<'_, '_>,
    slots: &[GoLiveFacadeUseRef<'_, '_>],
    result: &GoLiveFacadeUseRef<'_, '_>,
    layout: &CallableValueStageLayout,
    expression: &str,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let body_type = erased_function_type(layout.body_abi_arity());
    let inner = materialize(
        statements,
        names,
        "function_inner",
        &body_type,
        &format!(
            "kioDeferredBodyValue({}, {expression}).({body_type})",
            names.host_expression()
        ),
    );

    let public = function.public_parameters()?;
    let mut parameters = Vec::with_capacity(public.len());
    let mut arguments = Vec::with_capacity(public.len());
    for parameter in &public {
        let name = names.fresh("function_param");
        parameters.push(format!("{name} {}", parameter.boundary_type()?));
        arguments.push(name);
    }
    let arguments = flatten_public_arguments(&public, &arguments)?;
    let return_type = result.boundary_type()?;
    let mut body = GoSourceBlock::with_indent(1);
    let body_arguments =
        convert_nested_function_arguments(slots, layout, &arguments, &mut body, names)?;
    let call = materialize(
        &mut body,
        names,
        "function_call",
        ERASED_TYPE,
        &format!("{inner}({})", body_arguments.join(", ")),
    );
    let returned = convert(result, &call, FfiDir::Out, &mut body, names)?;
    body.line(&format!("return {returned}"));
    Ok(render_function_literal(
        &parameters,
        return_type.as_str(),
        body.finish(),
    ))
}

fn function_in<S, N>(
    function: &GoFunctionUse<'_, '_>,
    slots: &[GoLiveFacadeUseRef<'_, '_>],
    result: &GoLiveFacadeUseRef<'_, '_>,
    layout: &CallableValueStageLayout,
    expression: &str,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let inner = materialize(
        statements,
        names,
        "function_inner",
        function.boundary_type().as_str(),
        expression,
    );
    let parameters = (0..layout.body_abi_arity())
        .map(|_| names.fresh("function_param"))
        .collect::<Vec<_>>();
    let declarations = parameters
        .iter()
        .map(|name| format!("{name} any"))
        .collect::<Vec<_>>();
    let mut body = GoSourceBlock::with_indent(1);
    let facade_arguments = expand_body_arguments(layout, slots, &parameters, &mut body, names)?;
    let facade_arguments =
        group_public_arguments(&function.public_parameters()?, &facade_arguments)?;
    let call = materialize(
        &mut body,
        names,
        "function_call",
        result.boundary_type()?.as_str(),
        &format!("{inner}({})", facade_arguments.join(", ")),
    );
    let returned = convert(result, &call, FfiDir::In, &mut body, names)?;
    body.line(&format!("return {returned}"));
    let wrapper = render_function_literal(&declarations, ERASED_TYPE, body.finish());
    Ok(format!(
        "kioDeferredNative({inner}, func(_, _ any) any {{ return {wrapper} }})"
    ))
}

fn convert_forall<S, N>(
    result: &GoLiveFacadeUseRef<'_, '_>,
    expression: &str,
    direction: FfiDir,
    statements: &mut S,
    names: &mut N,
) -> Result<String, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let result_type = result.boundary_type()?;
    let facade_type = format!("func() {result_type}");
    let (source_type, applied_type, returned_type) = match direction {
        FfiDir::Out => (ERASED_TYPE, ERASED_TYPE, result_type.as_str()),
        FfiDir::In => (facade_type.as_str(), result_type.as_str(), ERASED_TYPE),
    };
    let callee = materialize(statements, names, "forall_callee", source_type, expression);
    let mut body = GoSourceBlock::with_indent(1);
    let call = match direction {
        FfiDir::Out => format!(
            "kioDeferredBodyValue({}, {callee}).(func() any)()",
            names.host_expression()
        ),
        FfiDir::In => format!("{callee}()"),
    };
    let applied = materialize(&mut body, names, "forall_result", applied_type, &call);
    let returned = convert(result, &applied, direction, &mut body, names)?;
    body.line(&format!("return {returned}"));
    Ok(render_function_literal(&[], returned_type, body.finish()))
}

fn convert_type_stage(
    semantic: &GoForallUse<'_, '_>,
    result: &GoLiveFacadeUseRef<'_, '_>,
    expression: &str,
    direction: FfiDir,
    names: &impl GoFreshNames,
) -> Result<String, GoFacadeSkinError> {
    if direction == FfiDir::In {
        return Ok(format!(
            "({expression}).value.kioIntoBody({})",
            names.host_expression()
        ));
    }
    let mut body = GoSourceBlock::with_indent(1);
    let mut result_names = ValueViewNames::new(&[]);
    let returned = convert(result, "value", FfiDir::Out, &mut body, &mut result_names)?;
    body.line(&format!("return {returned}"));
    let converter = render_function_literal(
        &["host any".to_owned(), "value any".to_owned()],
        result.boundary_type()?.as_str(),
        body.finish(),
    );
    Ok(format!(
        "{}{{value: Value{{value: {expression}}}, host: {}, result: {converter}}}",
        semantic.boundary_type(),
        names.host_expression()
    ))
}

/// Both public selection paths invoke the same canonical stage. Static
/// selection retains the stage's native host context instead of rebinding it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_type_stage_helpers(
    stage: &GoLiveFacadeUseRef<'_, '_>,
    selected: &GoLiveFacadeUseRef<'_, '_>,
    spelling: &str,
    maker_name: &str,
    selector_name: &str,
    host_type: &str,
    type_declaration: &str,
    selected_declaration: &str,
    selected_arguments: Option<&str>,
) -> Result<String, GoFacadeSkinError> {
    let GoLiveFacadeUseView::Forall { semantic, result } = stage.view()? else {
        return Err(GoFacadeSkinError::invariant(
            "type-stage helpers require a paired Forall",
        ));
    };
    let mut names = ValueViewNames::new(&[]);
    let mut body = GoSourceBlock::with_indent(1);
    let canonical = convert_forall(&result, "native", FfiDir::In, &mut body, &mut names)?;
    body.line(&format!("return {canonical}"));
    let into_body = render_function_literal(
        &["host any".to_owned(), "value any".to_owned()],
        "any",
        format!(
            "\tnative := value.(func() {})\n{}",
            result.boundary_type()?,
            body.finish()
        ),
    );
    let names = ValueViewNames::new(&[]);
    let mut body = GoSourceBlock::with_indent(1);
    let wrapped = convert_type_stage(&semantic, &result, "nil", FfiDir::Out, &names)?;
    body.line(&format!("stage := {wrapped}"));
    body.line(&format!(
        "stage.value = Value{{value: native, intoBody: {into_body}}}"
    ));
    body.line("return stage");
    let maker = body.finish();
    // The selected result's ordinary view owns all recursive conversion work.
    let selected_type = selected.boundary_type()?;
    let mut selection = GoSourceBlock::with_indent(1);
    selection.line("host := stage.host");
    selection
        .line("value := kioDeferredBodyValue(host, stage.value.kioIntoBody(host)).(func() any)()");
    let converted = match selected_arguments {
        Some(arguments) => format!("kioValue{spelling}_selectedFromBody{arguments}(host, value)"),
        None => {
            let mut names = ValueViewNames::new(&[]);
            convert(selected, "value", FfiDir::Out, &mut selection, &mut names)?
        }
    };
    selection.line(&format!("return {converted}"));
    let selection = selection.finish();
    Ok(format!(
        "\nfunc {maker_name}{type_declaration}(host {host_type}, native func() {}) {} {{\n{maker}}}\n\nfunc {selector_name}{selected_declaration}(stage {}) {selected_type} {{\n{selection}}}\n",
        result.boundary_type()?,
        semantic.boundary_type(),
        semantic.boundary_type(),
    ))
}

fn validate_layout(
    layout: &CallableValueStageLayout,
    facade_slot_count: usize,
) -> Result<(), GoFacadeSkinError> {
    if layout.facade_slot_count() != facade_slot_count
        || layout.source_param_count() != layout.body_abi_arity()
        || layout.source_params().len() != layout.body_abi_arity()
    {
        return Err(GoFacadeSkinError::invariant(
            "Go facade function layout disagrees with its prepared slot inventory",
        ));
    }
    Ok(())
}

fn group_facade_slots(
    layout: &CallableValueStageLayout,
    slots: &[String],
) -> Result<Vec<String>, GoFacadeSkinError> {
    let mut grouped = Vec::with_capacity(layout.body_abi_arity());
    for source in layout.source_params() {
        let range = source.facade_slots();
        let values = slots.get(range.clone()).ok_or_else(|| {
            GoFacadeSkinError::invariant(
                "Go facade source parameter range is outside its prepared slot inventory",
            )
        })?;
        let value = match source.adapter() {
            CallableSourceParamAdapter::UnitValue if values.is_empty() => {
                format!("{UNIT_TYPE}{{}}")
            }
            CallableSourceParamAdapter::Identity if values.len() == 1 => values[0].clone(),
            CallableSourceParamAdapter::RightNest if values.len() > 1 => right_nest(values)?,
            _ => {
                return Err(GoFacadeSkinError::invariant(
                    "Go facade source adapter disagrees with its prepared slot range",
                ));
            }
        };
        grouped.push(value);
    }
    Ok(grouped)
}

fn expand_body_arguments<S, N>(
    layout: &CallableValueStageLayout,
    slots: &[GoLiveFacadeUseRef<'_, '_>],
    body_arguments: &[String],
    statements: &mut S,
    names: &mut N,
) -> Result<Vec<String>, GoFacadeSkinError>
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    if body_arguments.len() != layout.body_abi_arity() {
        return Err(GoFacadeSkinError::invariant(
            "Go erased function parameter count disagrees with its prepared ABI",
        ));
    }
    let mut facade_arguments = vec![None; slots.len()];
    for ((source, argument), source_index) in layout
        .source_params()
        .iter()
        .zip(body_arguments)
        .zip(0usize..)
    {
        let range = source.facade_slots();
        let range_slots = slots.get(range.clone()).ok_or_else(|| {
            GoFacadeSkinError::invariant(
                "Go facade source parameter range is outside its prepared slot inventory",
            )
        })?;
        match source.adapter() {
            CallableSourceParamAdapter::UnitValue if range_slots.is_empty() => {}
            CallableSourceParamAdapter::Identity if range_slots.len() == 1 => {
                facade_arguments[range.start] = Some(convert(
                    &range_slots[0],
                    argument,
                    FfiDir::Out,
                    statements,
                    names,
                )?);
            }
            CallableSourceParamAdapter::RightNest if range_slots.len() > 1 => {
                let expanded = materialize(
                    statements,
                    names,
                    "function_slots",
                    "[]any",
                    &format!(
                        "kioProductSlots({}, {argument}, {})",
                        names.host_expression(),
                        range_slots.len()
                    ),
                );
                for (offset, slot) in range_slots.iter().enumerate() {
                    facade_arguments[range.start + offset] = Some(convert(
                        slot,
                        &format!("{expanded}[{offset}]"),
                        FfiDir::Out,
                        statements,
                        names,
                    )?);
                }
            }
            _ => {
                return Err(GoFacadeSkinError::invariant(format!(
                    "Go facade source adapter {source_index} disagrees with its prepared slot range"
                )));
            }
        }
    }
    facade_arguments
        .into_iter()
        .map(|argument| {
            argument.ok_or_else(|| {
                GoFacadeSkinError::invariant(
                    "Go facade function layout left one public slot unassigned",
                )
            })
        })
        .collect()
}

fn right_nest(values: &[String]) -> Result<String, GoFacadeSkinError> {
    let Some((last, prefix)) = values.split_last() else {
        return Err(GoFacadeSkinError::invariant(
            "an empty facade slot range cannot form an erased product",
        ));
    };
    let mut nested = last.clone();
    for value in prefix.iter().rev() {
        nested = format!("[]any{{{value}, {nested}}}");
    }
    Ok(nested)
}

fn erased_function_type(arity: usize) -> String {
    format!("func({}) any", vec![ERASED_TYPE; arity].join(", "))
}

fn materialize<S, N>(
    statements: &mut S,
    names: &mut N,
    class: &'static str,
    ty: &str,
    expression: &str,
) -> String
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let name = names.fresh(class);
    statements.line(&format!("var {name} {ty}"));
    statements.line(&format!("{name} = {expression}"));
    name
}

fn declare<S, N>(statements: &mut S, names: &mut N, class: &'static str, ty: &str) -> String
where
    S: GoStatementSink,
    N: GoFreshNames,
{
    let name = names.fresh(class);
    statements.line(&format!("var {name} {ty}"));
    name
}

fn render_function_literal(parameters: &[String], ret: &str, body: String) -> String {
    format!("func({}) {ret} {{\n{body}}}", parameters.join(", "))
}

#[derive(Default)]
struct GoSourceBlock {
    source: String,
    indent: usize,
}

impl GoSourceBlock {
    fn with_indent(indent: usize) -> Self {
        Self {
            source: String::new(),
            indent,
        }
    }

    fn finish(self) -> String {
        self.source
    }
}

impl GoStatementSink for GoSourceBlock {
    fn line(&mut self, source: &str) {
        for line in source.lines() {
            self.source.push_str(&"\t".repeat(self.indent));
            self.source.push_str(line);
            self.source.push('\n');
        }
    }

    fn open(&mut self, header: &str) {
        self.line(&format!("{header} {{"));
        self.indent += 1;
    }

    fn indent(&mut self) {
        self.indent += 1;
    }

    fn dedent(&mut self) {
        self.indent = self
            .indent
            .checked_sub(1)
            .expect("Go facade block indentation underflow");
    }

    fn close(&mut self) {
        self.dedent();
        self.line("}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_nesting_preserves_slot_order() {
        assert_eq!(right_nest(&["a".to_owned()]).unwrap(), "a");
        assert_eq!(
            right_nest(&["a".to_owned(), "b".to_owned(), "c".to_owned()]).unwrap(),
            "[]any{a, []any{b, c}}"
        );
    }

    #[test]
    fn erased_function_type_distinguishes_zero_from_one_parameter() {
        assert_eq!(erased_function_type(0), "func() any");
        assert_eq!(erased_function_type(1), "func(any) any");
    }

    #[test]
    fn source_block_nests_switch_cases_without_iifes() {
        let mut block = GoSourceBlock::with_indent(1);
        block.open("switch tag");
        block.line("case 0:");
        block.indent();
        block.line("return value");
        block.dedent();
        block.close();
        assert_eq!(
            block.finish(),
            "\tswitch tag {\n\t\tcase 0:\n\t\t\treturn value\n\t}\n"
        );
    }
}

/// Causal converter tests prepare real surface packages so every cursor and
/// live stage capability comes from the production facade transaction. The
/// production converter above never receives a package or an unpaired plan.
#[cfg(all(test, feature = "surface"))]
mod prepared_tests {
    use super::super::facade::{GoFacadeCatalog, GoLiveCallableEntry};
    use super::*;
    use crate::ast::Routed;
    use crate::backends::boundary_facade::{
        BoundaryFacadeSiteId, BoundaryFacadeSiteOwner, PreparedBoundaryCallableSites,
    };
    use crate::pass::full::FullPipeline;
    use crate::pass::parser::{parse, parse_package_file, parse_signature_file};
    use crate::pass::resolve::{Package, PackageFileEntry};
    use crate::pass::structural_recovery;
    use crate::pass::typecheck_full::check_package;
    use crate::pipeline::Pipeline;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    const TEXT_HOST: &str = "Text";

    const LIVE_SOURCE: &str = "mod api; host type I32 role(i32); host type Str role(str); pub type { Id[A]: A { pub mk; pub get; }; }; host fn abi0() -> I32; host fn unitful(value: .) -> I32; host fn regroup(first: I32, rest: Str & I32) -> I32; host fn product() -> (I32 & Str & I32); host fn sum() -> (I32 | Str); host fn nested_function() -> Id[(I32 & Str & I32) -> I32]; host fn nested_forall() -> Id[[A] A -> A]; host fn staged[A](value: I32) -> I32;";

    #[derive(Default)]
    struct TestNames {
        next: usize,
    }

    impl GoFreshNames for TestNames {
        fn fresh(&mut self, class: &'static str) -> String {
            let next = self.next;
            self.next += 1;
            format!("kioFacadeTest_{class}_{next}")
        }

        fn host_expression(&self) -> &str {
            "host"
        }
    }

    fn package(source: &str) -> Package<Routed> {
        let parsed = vec![(
            PathBuf::from("api.kio"),
            parse(source).expect("parse facade-skin test module"),
        )];
        let package_file = parse_package_file(
            "pkg pkg; build { target go { out \"out/go/\"; } } bridge { api; }",
            None,
        )
        .expect("parse facade-skin test package file");
        let (modules, package_file) = FullPipeline::lower_package(parsed, Some(package_file))
            .expect("lower facade-skin test package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file)
            .expect("build facade-skin test package");
        package
            .resolve_imports()
            .expect("resolve facade-skin test uses");
        package
            .check_in_body_resolution()
            .expect("check facade-skin test body resolution");
        let prime = check_package(&package).expect("typecheck facade-skin test package");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    fn host_site(name: &str) -> BoundaryFacadeSiteId {
        BoundaryFacadeSiteId::new(
            vec!["api".to_owned()],
            BoundaryFacadeSiteOwner::HostFunction {
                name: name.to_owned(),
            },
        )
        .expect("valid facade-skin host site")
    }

    fn live_entry<'site, 'source>(
        catalog: &'site GoFacadeCatalog<'source>,
        name: &str,
    ) -> GoLiveCallableEntry<'site, 'source> {
        catalog
            .site(&host_site(name))
            .expect("prepared Go facade-skin host site")
            .live()
            .expect("live Go facade-skin host site")
            .callable_entry()
            .expect("paired Go facade-skin callable entry")
    }

    fn only_value_head<'entry, 'site, 'source>(
        entry: &'entry GoLiveCallableEntry<'site, 'source>,
    ) -> &'entry GoLiveValueHeadStage<'site, 'source> {
        assert_eq!(entry.stages().len(), 1);
        entry.stages()[0]
            .value_stage()
            .expect("one live value head")
    }

    fn render_conversion(
        cursor: &GoLiveFacadeUseRef<'_, '_>,
        expression: &str,
        direction: FfiDir,
    ) -> String {
        let mut statements = GoSourceBlock::default();
        let mut names = TestNames::default();
        let value = convert(cursor, expression, direction, &mut statements, &mut names)
            .expect("render prepared facade conversion");
        statements.line(&format!("_ = {value}"));
        statements.finish()
    }

    fn render_value_invocation(
        stage: &GoLiveValueHeadStage<'_, '_>,
        expression: &str,
        arguments: &[String],
    ) -> String {
        let mut statements = GoSourceBlock::default();
        let mut names = TestNames::default();
        let value = invoke_value_stage(stage, expression, arguments, &mut statements, &mut names)
            .expect("render prepared value-head invocation");
        statements.line(&format!("_ = {value}"));
        statements.finish()
    }

    fn assert_once(source: &str, needle: &str) {
        assert_eq!(
            source.matches(needle).count(),
            1,
            "expected one `{needle}` in:\n{source}",
        );
    }

    fn assert_in_order(source: &str, needles: &[String]) {
        let mut rest = source;
        for needle in needles {
            let offset = rest
                .find(needle)
                .unwrap_or_else(|| panic!("missing ordered `{needle}` in:\n{source}"));
            rest = &rest[offset + needle.len()..];
        }
    }

    #[test]
    fn declaration_value_heads_keep_canonical_unit_nullary() {
        let package = package(LIVE_SOURCE);
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare facade-skin declaration stages");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize facade-skin declaration stages");

        let abi0_entry = live_entry(&catalog, "abi0");
        let abi0 = only_value_head(&abi0_entry);
        assert!(abi0.slots().is_empty());
        let abi0_source = render_value_invocation(abi0, "nextAbi0()", &[]);
        assert_once(&abi0_source, "nextAbi0()");
        assert!(abi0_source.contains(".(func() any)()"));

        let unit_entry = live_entry(&catalog, "unitful");
        let unit = only_value_head(&unit_entry);
        assert!(unit.slots().is_empty());
        let unit_source = render_value_invocation(unit, "nextUnit()", &[]);
        assert_once(&unit_source, "nextUnit()");
        assert!(unit_source.contains(".(func() any)()"));

        let regroup_entry = live_entry(&catalog, "regroup");
        let regroup = only_value_head(&regroup_entry);
        let arguments = ["nextLeft()".to_owned(), "nextPair()".to_owned()];
        let regroup_source = render_value_invocation(regroup, "nextCallee()", &arguments);
        assert_in_order(
            &regroup_source,
            &[
                "nextCallee()".to_owned(),
                "nextLeft()".to_owned(),
                "nextPair()".to_owned(),
            ],
        );
        for expression in ["nextCallee()", "nextLeft()", "nextPair()"] {
            assert_once(&regroup_source, expression);
        }
        assert_in_order(&regroup_source, &[".F0".to_owned(), ".F1".to_owned()]);
        assert_eq!(regroup_source.matches("[]any{").count(), 1);
        assert!(regroup_source.contains(".(func(any, any) any)("));
    }

    #[test]
    fn substituted_unit_function_keeps_one_public_slot() {
        let package = package(
            "mod api; host type Text role(str); pub type Callback[A] = A -> Text; host fn substituted() -> Callback[.]; host fn direct() -> . -> Text;",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare substituted Unit callback sites");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize substituted Unit callback facades");

        let substituted = live_entry(&catalog, "substituted");
        let (substituted_slots, substituted_layout) = match substituted
            .returned()
            .view()
            .expect("classify substituted Unit callback")
        {
            GoLiveFacadeUseView::Function { slots, layout, .. } => (slots, layout),
            _ => panic!("substituted callback must remain a Function"),
        };
        assert_eq!(substituted_slots.len(), 1);
        assert_eq!(
            substituted_slots[0]
                .boundary_type()
                .expect("substituted Unit slot type")
                .as_str(),
            "Unit"
        );
        assert_eq!(substituted_layout.body_abi_arity(), 1);
        let [source] = substituted_layout.source_params() else {
            panic!("substituted callback must retain one source parameter")
        };
        assert_eq!(source.facade_slots(), 0..1);
        assert_eq!(source.adapter(), CallableSourceParamAdapter::Identity);
        assert_eq!(
            substituted
                .returned()
                .boundary_type()
                .expect("substituted callback boundary type")
                .as_str(),
            format!("func(Unit) {TEXT_HOST}")
        );
        let substituted_out =
            render_conversion(substituted.returned(), "nextSubstituted()", FfiDir::Out);
        assert!(substituted_out.contains(&format!(" Unit) {TEXT_HOST}")));

        let direct = live_entry(&catalog, "direct");
        let (direct_slots, direct_layout) = match direct
            .returned()
            .view()
            .expect("classify direct Unit callback")
        {
            GoLiveFacadeUseView::Function { slots, layout, .. } => (slots, layout),
            _ => panic!("direct callback must remain a Function"),
        };
        assert!(direct_slots.is_empty());
        assert_eq!(direct_layout.body_abi_arity(), 0);
        assert!(direct_layout.source_params().is_empty());
        assert_eq!(
            direct
                .returned()
                .boundary_type()
                .expect("direct callback boundary type")
                .as_str(),
            format!("func() {TEXT_HOST}")
        );
        let direct_out = render_conversion(direct.returned(), "nextDirect()", FfiDir::Out);
        assert!(direct_out.contains(&format!("func() {TEXT_HOST}")));
    }

    #[test]
    fn product_and_sum_convert_once_in_public_order() {
        let package = package(LIVE_SOURCE);
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare facade-skin structures");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize facade-skin structures");

        let product_entry = live_entry(&catalog, "product");
        let product = match product_entry.returned().view().unwrap() {
            GoLiveFacadeUseView::Product { semantic, .. } => semantic,
            _ => panic!("product return must retain its live Product view"),
        };
        let product_out =
            render_conversion(product_entry.returned(), "nextProductOut()", FfiDir::Out);
        assert_once(&product_out, "nextProductOut()");
        assert!(product_out.contains("kioProductSlots("));
        assert_in_order(
            &product_out,
            &["[0]".to_owned(), "[1]".to_owned(), "[2]".to_owned()],
        );
        let product_in = render_conversion(product_entry.returned(), "nextProductIn()", FfiDir::In);
        assert_once(&product_in, "nextProductIn()");
        assert_eq!(product_in.matches("[]any{").count(), 2);
        let field_accesses = product
            .fields()
            .iter()
            .map(|field| format!(".{}", field.name()))
            .collect::<Vec<_>>();
        assert_in_order(&product_in, &field_accesses);

        let sum_entry = live_entry(&catalog, "sum");
        let sum = match sum_entry.returned().view().unwrap() {
            GoLiveFacadeUseView::Sum { semantic, .. } => semantic,
            _ => panic!("sum return must retain its live Sum view"),
        };
        let sum_out = render_conversion(sum_entry.returned(), "nextSumOut()", FfiDir::Out);
        assert_once(&sum_out, "nextSumOut()");
        assert!(sum_out.contains("kioSumPayload("));
        let constructors = sum
            .arms()
            .iter()
            .map(|arm| arm.constructor().as_str().to_owned())
            .collect::<Vec<_>>();
        assert_in_order(&sum_out, &constructors);

        let sum_in = render_conversion(sum_entry.returned(), "nextSumIn()", FfiDir::In);
        assert_once(&sum_in, "nextSumIn()");
        assert_once(&sum_in, ".Case()");
        assert_eq!(sum_in.matches("kioSumInject(").count(), sum.arms().len());
        let case_types = sum
            .arms()
            .iter()
            .map(|arm| arm.case_type(sum.row_alias()).into_string())
            .collect::<Vec<_>>();
        assert_in_order(&sum_in, &case_types);
        let mut value_calls = BTreeMap::new();
        for arm in sum.arms() {
            *value_calls
                .entry(format!(".{}()", arm.value_accessor()))
                .or_insert(0usize) += 1;
        }
        for (value_call, expected) in value_calls {
            assert_eq!(sum_in.matches(&value_call).count(), expected);
        }
    }

    #[test]
    fn substituted_function_and_forall_keep_live_execution_and_timing() {
        let package = package(LIVE_SOURCE);
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare substituted facade-skin values");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize substituted facade-skin values");

        let function_entry = live_entry(&catalog, "nested_function");
        let function_out =
            render_conversion(function_entry.returned(), "nextFunctionOut()", FfiDir::Out);
        assert_once(&function_out, "nextFunctionOut()");
        assert_eq!(function_out.matches(".(func(any) any)").count(), 1);
        assert_eq!(function_out.matches("[]any{").count(), 2);
        let function_in =
            render_conversion(function_entry.returned(), "nextFunctionIn()", FfiDir::In);
        assert_once(&function_in, "nextFunctionIn()");
        assert_eq!(function_in.matches("kioProductSlots(").count(), 1);
        assert_in_order(
            &function_in,
            &["[0]".to_owned(), "[1]".to_owned(), "[2]".to_owned()],
        );
        assert!(function_in.contains("func("));

        let forall_entry = live_entry(&catalog, "nested_forall");
        let forall_out = render_conversion(forall_entry.returned(), "nextForallOut()", FfiDir::Out);
        assert_once(&forall_out, "nextForallOut()");
        assert!(forall_out.contains("TypeStage["));
        assert!(!forall_out.contains(".(func() any)()"));
        let forall_in = render_conversion(forall_entry.returned(), "nextForallIn()", FfiDir::In);
        assert_once(&forall_in, "nextForallIn()");
        assert!(forall_in.contains(".value.kioIntoBody("));
        assert_in_order(
            &forall_in,
            &[
                "nextForallIn()".to_owned(),
                ".value.kioIntoBody(".to_owned(),
            ],
        );

        let staged_entry = live_entry(&catalog, "staged");
        let type_head = staged_entry.stages()[0]
            .type_stage()
            .expect("staged callable starts with a live type head");
        let mut statements = GoSourceBlock::default();
        let mut names = TestNames::default();
        let value = invoke_type_stage(type_head, "nextTypeStage()", &mut statements, &mut names);
        statements.line(&format!("_ = {value}"));
        let type_source = statements.finish();
        assert_once(&type_source, "nextTypeStage()");
        assert!(type_source.contains(".(func() any)()"));
    }

    #[test]
    fn retained_sites_cannot_supply_live_converter_capabilities() {
        let package = package("mod api;");
        let signature = parse_signature_file(
            r#"sig pkg v(2);
v(1) {
  nonbreaking {
    add {
      mod api {
        host fn old(value: .) -> .;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.old;

    }
  }
}
"#,
            None,
        )
        .expect("parse retained facade-skin signature");
        let replayed =
            crate::sig::replay(&signature).expect("replay retained facade-skin signature");
        let prepared = PreparedBoundaryCallableSites::collect(&package, Some(&replayed))
            .expect("prepare retained facade-skin site");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize retained facade-skin site");

        assert_eq!(catalog.live_sites().count(), 0);
        let retained = catalog
            .site(&host_site("old"))
            .expect("retained Go facade-skin host site");
        assert!(retained.semantic_root().is_ok());
        assert!(retained.live().is_none());
    }
}
