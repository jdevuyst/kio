//! Structural identities for a first-class type abstraction. Closing one binder
//! abstracts each independent residual subtree over its exact descriptor. A
//! concrete argument and a substituted argument consequently instantiate the
//! same family; the calling declaration supplies no type identity.

use super::*;
use crate::backends::value_plan::ValueUseId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Host,
    Kio(usize),
}

impl Kind {
    fn bound(self) -> String {
        match self {
            Self::Host => "crate::host::Host".into(),
            Self::Kio(0) => "crate::shapes::KioType".into(),
            Self::Kio(n) => format!("crate::shapes::KioTypeConstructor{n}"),
        }
    }
}

#[derive(Clone)]
enum Marker {
    Variable(FacadeBinderId, Kind),
    Host,
    Named(String, Vec<Marker>, Kind),
    Application(Box<Marker>, Box<Marker>),
}

impl Marker {
    fn named(name: impl Into<String>, args: Vec<Self>) -> Self {
        Self::Named(name.into(), args, Kind::Kio(0))
    }

    fn applied(mut constructor: Self, arguments: Vec<Self>) -> Self {
        for argument in arguments {
            let Kind::Kio(arity) = constructor.kind() else {
                unreachable!("only a Kio constructor takes type arguments")
            };
            constructor = match arity {
                0 => unreachable!("an application does not exceed its constructor kind"),
                1 => Self::Application(Box::new(constructor), Box::new(argument)),
                _ => Self::Named(
                    format!("crate::shapes::KioBind{arity}"),
                    vec![constructor, argument],
                    Kind::Kio(arity - 1),
                ),
            };
        }
        constructor
    }

    fn kind(&self) -> Kind {
        match self {
            Self::Variable(_, kind) | Self::Named(_, _, kind) => *kind,
            Self::Application(..) => Kind::Kio(0),
            Self::Host => Kind::Host,
        }
    }

    fn mentions(&self, binder: FacadeBinderId) -> bool {
        match self {
            Self::Variable(id, _) => *id == binder,
            Self::Host => false,
            Self::Named(_, args, _) => args.iter().any(|arg| arg.mentions(binder)),
            Self::Application(head, argument) => head.mentions(binder) || argument.mentions(binder),
        }
    }

    fn render(&self, root: &str, resolve: &mut impl FnMut(&Self) -> Option<String>) -> String {
        if let Some(code) = resolve(self) {
            return code;
        }
        match self {
            Self::Variable(..) | Self::Host => {
                unreachable!("a Rust scheme variable needs a binding")
            }
            Self::Named(path, args, _) => {
                let path = path.replacen("crate::", &format!("{root}::"), 1);
                if args.is_empty() {
                    return path;
                }
                let params = args
                    .iter()
                    .map(|arg| arg.render(root, resolve))
                    .collect::<Vec<_>>();
                format!("{path}<{}>", params.join(", "))
            }
            Self::Application(head, argument) => {
                let constructor = head.render(root, resolve);
                let argument = argument.render(root, resolve);
                format!("<{constructor} as {root}::shapes::KioTypeConstructor1>::Apply<{argument}>")
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Family {
    arity: usize,
    parameters: Vec<Kind>,
    result: String,
}

type Families = BTreeMap<String, Family>;

struct Builder<'a> {
    context: PreparedRustUseRenderContext<'a>,
    plan: &'a ValuePlan,
    families: Families,
}

impl Builder<'_> {
    fn marker(&mut self, id: ValueUseId) -> Marker {
        let plan = self.plan;
        match plan.use_at(id) {
            ValueUse::Unit => Marker::named("crate::shapes::KioUnit", vec![]),
            ValueUse::Bottom => Marker::named("crate::shapes::KioBottom", vec![]),
            ValueUse::Bound(binder) => {
                Marker::Variable(*binder, Kind::Kio(plan.binder(*binder).kind.arity()))
            }
            ValueUse::Nominal(name) => self.nominal(name, &[]),
            ValueUse::Apply { constructor, args } => match plan.use_at(*constructor) {
                ValueUse::Nominal(name) => self.nominal(name, args),
                ValueUse::Bound(_) => {
                    let head = self.marker(*constructor);
                    let arguments = args.iter().map(|arg| self.marker(*arg)).collect();
                    Marker::applied(head, arguments)
                }
                _ => unreachable!("a prepared application has a nominal or bound constructor"),
            },
            ValueUse::Product { left, right } => Marker::named(
                "crate::shapes::KioProduct",
                vec![self.marker(*left), self.marker(*right)],
            ),
            ValueUse::Sum { left, right } => Marker::named(
                "crate::shapes::KioSum",
                vec![self.marker(*left), self.marker(*right)],
            ),
            ValueUse::Function { domain, result, .. } => Marker::named(
                "crate::shapes::KioFn1",
                vec![self.marker(*domain), self.marker(*result)],
            ),
            ValueUse::Forall { binder, result } => {
                let result = self.marker(*result);
                let mut args = Vec::new();
                let residual = result.render("crate", &mut |node| {
                    if !node.mentions(*binder) {
                        let parameter = format!("KioCapture{}", args.len());
                        args.push(node.clone());
                        Some(parameter)
                    } else if matches!(node,Marker::Variable(id,_) if id==binder) {
                        Some("KioSelected".to_owned())
                    } else {
                        None
                    }
                });
                let arity = plan.binder(*binder).kind.arity();
                let family = Family {
                    arity,
                    parameters: args.iter().map(Marker::kind).collect(),
                    result: residual,
                };
                // The digest bounds identifier length for deeply nested schemes.
                // Equality of full keys is checked when the family is interned.
                let key = format!("{arity} {:?} {}", family.parameters, family.result);
                let name = format!("KioScheme_{}", blake3::hash(key.as_bytes()).to_hex());
                if let Some(old) = self.families.insert(name.clone(), family.clone()) {
                    assert_eq!(
                        old, family,
                        "different Rust schemes have the same public identity"
                    );
                }
                let scheme = Marker::named(format!("crate::shapes::{name}"), args);
                Marker::named(format!("crate::shapes::KioForall{arity}"), vec![scheme])
            }
        }
    }

    fn nominal(&mut self, name: &QualifiedTypeName, args: &[ValueUseId]) -> Marker {
        let decl = self
            .context
            .owner
            .nominals()
            .declaration(name)
            .expect("a prepared nominal has its declaration");
        let (host, params) = match decl {
            BoundaryNominalDeclaration::HostType { type_params, .. } => (true, type_params),
            BoundaryNominalDeclaration::Newtype { type_params, .. } => (false, type_params),
        };
        let values = args.iter().map(|&arg| self.marker(arg)).collect::<Vec<_>>();
        let leading = params
            .iter()
            .rposition(|p| p.kind().arity() > 0)
            .map_or(0, |i| i + 1);
        if args.len() < params.len() || leading < params.len() {
            let prefix = leading;
            assert!(
                prefix <= args.len(),
                "unsaturated nominal arguments have star kind"
            );
            let mut captured = vec![Marker::Host];
            captured.extend_from_slice(&values[..prefix]);
            let path = format!(
                "crate::shapes::{}",
                self.context.shapes.nominal_shape_path(name, Some(prefix))
            );
            let constructor = Marker::Named(path, captured, Kind::Kio(params.len() - prefix));
            if args.len() == prefix {
                return constructor;
            }
            return Marker::applied(constructor, values[prefix..].to_vec());
        }
        let path = if host {
            format!(
                "crate::shapes::{}",
                self.context.shapes.nominal_shape_path(name, None)
            )
        } else {
            prepared_newtype_rust_path(name, "crate")
        };
        let mut params = vec![Marker::Host];
        params.extend(values);
        Marker::named(path, params)
    }
}

fn prepare(
    context: PreparedRustUseRenderContext<'_>,
    id: FacadeUseId,
    nominal: Option<&QualifiedTypeName>,
) -> (Marker, Families) {
    let plan = context.owner.values(nominal);
    let mut builder = Builder {
        context,
        plan,
        families: BTreeMap::new(),
    };
    let marker = builder.marker(plan.source(id));
    (marker, builder.families)
}

pub(super) fn marker(
    context: PreparedRustUseRenderContext<'_>,
    id: FacadeUseId,
    nominal: Option<&QualifiedTypeName>,
) -> String {
    let (marker, _) = prepare(context, id, nominal);
    let root = context.shapes.crate_root();
    let mut resolve = |node: &Marker| match node {
        Marker::Host => Some(context.type_ctx.host_param().into()),
        Marker::Variable(id, kind) => {
            let local = context
                .scope
                .binders
                .get(id)
                .expect("a scheme capture has a binding");
            let native = matches!(context.owner, PreparedRustUseOwner::Standalone {native_binders, ..} if native_binders.contains(id));
            Some(if *kind == Kind::Kio(0) && native {
                format!("{root}::shapes::KioNative<{local}>")
            } else {
                local.clone()
            })
        }
        _ => None,
    };
    marker.render(root, &mut resolve)
}

#[derive(Default)]
pub(super) struct Declarations(BTreeMap<String, (Family, BoundaryFacadeSupportOrigin)>);

impl Declarations {
    pub(super) fn collect(
        &mut self,
        context: PreparedRustUseRenderContext<'_>,
        id: FacadeUseId,
        nominal: Option<&QualifiedTypeName>,
        origin: BoundaryFacadeSupportOrigin,
    ) {
        let (_, families) = prepare(context, id, nominal);
        for (name, family) in families {
            self.0
                .entry(name)
                .and_modify(|(existing, current)| {
                    assert_eq!(
                        *existing, family,
                        "different Rust schemes have the same public identity"
                    );
                    *current = current.join(origin);
                })
                .or_insert((family, origin));
        }
    }

    pub(super) fn render(self, shapes: PreparedRustRenderContext<'_>) -> String {
        let mut out = String::new();
        let mut kinds = BTreeMap::new();
        for (name, (family, origin)) in self.0 {
            insert_rust_support_origin(&mut kinds, family.arity, origin);
            let names = (0..family.parameters.len())
                .map(|i| format!("KioCapture{i}"))
                .collect::<Vec<_>>();
            let declarations = names
                .iter()
                .zip(&family.parameters)
                .map(|(name, kind)| format!("{name}: {}", kind.bound()))
                .collect::<Vec<_>>();
            let generics = |params: &[String]| {
                if params.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", params.join(", "))
                }
            };
            let decl = generics(&declarations);
            let args = generics(&names);
            let phantom = rust_invariant_phantom(&names);
            let kind = family.arity;
            let bound = Kind::Kio(kind).bound();
            let dependency = rust_retained_dependency_use(origin);
            let attr = rust_deprecation_attribute(origin)
                .map(|s| format!("{s}\n"))
                .unwrap_or_default();
            out.push_str(&format!(
                "#[allow(non_camel_case_types)]\n\
                 {dependency}{attr}pub struct {name}{decl}(::std::marker::PhantomData<{phantom}>);\n\
                 {dependency}impl{decl} __kio_forall_private::Sealed for {name}{args} {{}}\n\
                 {dependency}impl{decl} KioScheme{kind} for {name}{args} {{ type Result<KioSelected: {bound}> = {}; }}\n",
                family.result
            ));
        }
        if !kinds.is_empty() {
            out.push_str("mod __kio_forall_private { pub trait Sealed {} }\n");
        }
        for (kind, origin) in kinds {
            out.push_str(&support(kind, origin));
        }
        out.replace("crate::", &format!("{}::", shapes.crate_root()))
    }
}

fn support(k: usize, origin: BoundaryFacadeSupportOrigin) -> String {
    let bound = Kind::Kio(k).bound();
    let erased = erased_prepared_type_argument(k, "crate");
    let dependency = rust_retained_dependency_use(origin);
    let attr = rust_deprecation_attribute(origin)
        .map(|s| format!("{s}\n"))
        .unwrap_or_default();
    let method_attr = rust_deprecation_attribute(origin)
        .map(|attribute| format!("    {attribute}\n"))
        .unwrap_or_default();
    format!(
        r#"
{dependency}{attr}pub trait KioScheme{k}: __kio_forall_private::Sealed + 'static {{
    type Result<A: {bound}>: KioType;
}}
{dependency}{attr}pub trait KioSelection{k}: __kio_forall_private::Sealed {{
    type Scheme: KioScheme{k};
}}
{dependency}{attr}pub trait KioForallImpl{k}<V: KioSelection{k}>: 'static {{
{method_attr}    fn specialize<A: {bound}>(&self) -> <<V::Scheme as KioScheme{k}>::Result<A> as KioType>::Facade;
}}
{dependency}{attr}pub struct KioForall{k}<S: KioScheme{k}>(KioStoredValue, ::std::marker::PhantomData<fn(S) -> S>);
{dependency}impl<S: KioScheme{k}> Clone for KioForall{k}<S> {{
    fn clone(&self) -> Self {{ Self(self.0.clone(), ::std::marker::PhantomData) }}
}}
{dependency}impl<S: KioScheme{k}> __kio_forall_private::Sealed for KioForall{k}<S> {{}}
{dependency}impl<S: KioScheme{k}> KioSelection{k} for KioForall{k}<S> {{ type Scheme = S; }}
{dependency}impl<S: KioScheme{k}> __kio_type_private::Sealed for KioForall{k}<S> {{}}
{dependency}impl<S: KioScheme{k}> KioType for KioForall{k}<S> {{
    type Facade = Self;
    fn into_stored(value: Self) -> KioStoredValue {{ value.0 }}
    fn unpack_value(KioValue(value, _): KioValue<Self>) -> Self {{ Self(value, ::std::marker::PhantomData) }}
}}
{dependency}impl<S: KioScheme{k}> KioForall{k}<S> {{
{method_attr}    pub fn new(implementation: impl KioForallImpl{k}<Self> + 'static) -> Self {{
        let stage: ::std::rc::Rc<dyn Fn() -> ::std::rc::Rc<dyn ::std::any::Any>> = ::std::rc::Rc::new(move || {{
            S::Result::<{erased}>::into_stored(implementation.specialize::<{erased}>()).into_raw()
        }});
        Self(KioStoredValue::from_raw(crate::__kio_runtime::as_any(stage)), ::std::marker::PhantomData)
    }}
{method_attr}    pub fn specialize<A: {bound}>(&self) -> <S::Result<A> as KioType>::Facade {{
        let stage: ::std::rc::Rc<dyn Fn() -> ::std::rc::Rc<dyn ::std::any::Any>> = crate::__kio_runtime::from_any(self.0.raw());
        S::Result::<A>::unpack_value(KioStoredValue::from_raw(stage()).assume_type())
    }}
}}
{dependency}impl<S: KioScheme{k}> KioForallImpl{k}<Self> for KioForall{k}<S> {{
    fn specialize<A: {bound}>(&self) -> <S::Result<A> as KioType>::Facade {{ self.specialize::<A>() }}
}}
"#
    )
}
